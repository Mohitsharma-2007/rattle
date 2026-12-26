// Copyright 2026 Open Rattle contributors. Apache-2.0.
// Reads who sponsors us on GitHub and makes the list the README and the web
// page show: sponsors.json for the page, sponsors.svg and sponsors-dark.svg
// for the README. Plain logic with the network passed in, so the tests run it
// in node against a made-up GitHub.
//
// Only sponsors who chose to be public are asked for, so a private one never
// reaches this code. A sponsor who stops, or turns private, is gone at the
// next run. The pictures are kept inside the files: a reader's browser asks
// nobody else for them, and the page's rules allow no other host.
//
// Any failure to read the list stops the run with nothing written, so the
// last good files stay. A picture that cannot be read is not a failure: the
// sponsor is shown with their last picture, or with a letter.
import { THEMES } from "./table.js";

export const ORG = "openrattleorg";
export const VERSION = 1;
export const LIMITS = {
  pages: 5, // pages of 100 sponsors read
  shown: 100, // sponsors shown; the rest are counted
  bytes: 40000, // the largest picture taken
  together: 10, // pictures asked for at once
};
const API = "https://api.github.com/graphql";
const LOGIN = /^[A-Za-z0-9](?:[A-Za-z0-9_-]{0,99})$/;
const AVATAR = /^https:\/\/avatars\.githubusercontent\.com\/[A-Za-z0-9/._?=&%-]{1,300}$/;
const DATA = /^data:image\/(?:png|jpeg);base64,[A-Za-z0-9+/]+={0,2}$/;
const QUERY = `query($org: String!, $after: String) {
  organization(login: $org) {
    sponsorshipsAsMaintainer(first: 100, after: $after, activeOnly: true, includePrivate: false, orderBy: {field: CREATED_AT, direction: ASC}) {
      totalCount
      pageInfo { hasNextPage endCursor }
      nodes { sponsorEntity { __typename ... on User { login name avatarUrl(size: 96) } ... on Organization { login name avatarUrl(size: 96) } } }
    }
  }
}`;

// The list could not be read: nothing is written.
export class Stop extends Error {}
const need = (ok, what) => {
  if (!ok) throw new Stop(`${what}: not the expected shape`);
};
const isObject = (v) => typeof v === "object" && v !== null && !Array.isArray(v);

const page = async (fetch, token, after) => {
  let body;
  try {
    const answer = await fetch(API, {
      method: "POST",
      headers: { Authorization: `Bearer ${token}`, "Content-Type": "application/json", "User-Agent": "openrattle-stats" },
      body: JSON.stringify({ query: QUERY, variables: { org: ORG, after } }),
      signal: AbortSignal.timeout(20000),
    });
    if (answer.status !== 200) throw new Stop(`GitHub answered ${answer.status}`);
    body = await answer.json();
  } catch (e) {
    throw e instanceof Stop ? e : new Stop("no answer from GitHub");
  }
  // GitHub says 200 and "errors" when it refuses a question
  need(isObject(body) && !body.errors && isObject(body.data) && isObject(body.data.organization), "the sponsors");
  const list = body.data.organization.sponsorshipsAsMaintainer;
  need(isObject(list) && Number.isSafeInteger(list.totalCount) && list.totalCount >= 0 && Array.isArray(list.nodes) && isObject(list.pageInfo), "the sponsors");
  return list;
};

// The picture as a data: address, or null.
const picture = async (fetch, url) => {
  if (typeof url !== "string" || !AVATAR.test(url)) return null;
  try {
    const answer = await fetch(url, { headers: { "User-Agent": "openrattle-stats" }, signal: AbortSignal.timeout(20000) });
    if (answer.status !== 200) return null;
    const bytes = Buffer.from(await answer.arrayBuffer());
    if (bytes.length > LIMITS.bytes) return null;
    // by its own first bytes, never by what the server calls it
    const kind = bytes.subarray(0, 8).equals(Buffer.from([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10])) ? "png"
      : bytes.length > 3 && bytes[0] === 0xff && bytes[1] === 0xd8 && bytes[2] === 0xff ? "jpeg" : null;
    return kind && `data:image/${kind};base64,${bytes.toString("base64")}`;
  } catch {
    return null;
  }
};

// {version, total, sponsors: [{login, name, kind, from, avatar}]}: organizations
// first, then people, each oldest first. `previous` is the last file: a picture
// whose address did not change is not asked for again.
export const list = async ({ fetch, token, previous }) => {
  const seen = new Map();
  let total = 0;
  let after = null;
  for (let i = 0; i < LIMITS.pages; i += 1) {
    const got = await page(fetch, token, after);
    total = got.totalCount;
    for (const node of got.nodes) {
      const who = isObject(node) ? node.sponsorEntity : null;
      if (who === null || who === undefined) continue; // an account that is gone
      need(isObject(who) && LOGIN.test(who.login) && ["User", "Organization"].includes(who.__typename), "a sponsor");
      seen.set(who.login, who);
    }
    if (got.pageInfo.hasNextPage !== true) break;
    after = got.pageInfo.endCursor;
    need(typeof after === "string" && after !== "", "the next page");
  }
  const old = new Map((isObject(previous) && Array.isArray(previous.sponsors) ? previous.sponsors : [])
    .filter((s) => isObject(s) && typeof s.avatar === "string" && DATA.test(s.avatar)).map((s) => [s.login, s]));
  const all = [...seen.values()];
  const shown = [...all.filter((w) => w.__typename === "Organization"), ...all.filter((w) => w.__typename === "User")].slice(0, LIMITS.shown);
  const one = async (who) => {
    const last = old.get(who.login);
    const same = last && last.from === who.avatarUrl;
    const fresh = same ? null : await picture(fetch, who.avatarUrl);
    return {
      login: who.login,
      // no control character and none that turns the writing direction
      name: String(who.name || who.login).replace(/\p{C}/gu, "").trim().slice(0, 80) || who.login,
      kind: who.__typename === "Organization" ? "organization" : "person",
      from: same || fresh ? who.avatarUrl : last ? last.from : null, // the address the picture kept here came from
      avatar: fresh || (last ? last.avatar : null),
    };
  };
  const sponsors = [];
  for (let i = 0; i < shown.length; i += LIMITS.together) {
    sponsors.push(...await Promise.all(shown.slice(i, i + LIMITS.together).map(one)));
  }
  return { version: VERSION, total: Math.max(total, seen.size), sponsors };
};

const WIDTH = 560;
// How each kind is drawn: how many in a row, the row's height, the picture's size, the text's size and longest length.
const SHAPES = {
  organization: { across: 4, height: 118, size: 72, text: 14, most: 17, round: 8 },
  person: { across: 7, height: 82, size: 48, text: 11, most: 12, round: 24 },
};
const esc = (text) => String(text).replace(/[^A-Za-z0-9 .,:\/_-]/gu, (c) => `&#${c.codePointAt(0)};`);
const clip = (text, most) => {
  const letters = [...text];
  return letters.length > most ? `${letters.slice(0, most - 1).join("")}…` : text;
};

// The list as an SVG that loads nothing and links nowhere.
export const drawing = (doc, theme) => {
  const c = THEMES[theme];
  const parts = [];
  let y = 0;
  for (const kind of ["organization", "person"]) {
    const s = SHAPES[kind];
    const own = doc.sponsors.filter((w) => w.kind === kind);
    const cell = WIDTH / s.across;
    own.forEach((who, i) => {
      const row = Math.floor(i / s.across);
      const inRow = Math.min(s.across, own.length - row * s.across); // a short row stands in the middle
      const middle = (WIDTH - inRow * cell) / 2 + cell * (i % s.across) + cell / 2;
      const top = y + row * s.height + 6;
      const at = `x="${middle - s.size / 2}" y="${top}" width="${s.size}" height="${s.size}"`;
      parts.push(who.avatar && DATA.test(who.avatar)
        ? `<image ${at} href="${who.avatar}" clip-path="url(#${kind})"/>`
        : `<rect ${at} rx="${s.round}" fill="${c.head}" stroke="${c.line}"/><text x="${middle}" y="${top + s.size / 2 + 8}" text-anchor="middle" font-size="22" fill="${c.soft}">${esc([...who.name][0].toUpperCase())}</text>`);
      parts.push(`<text x="${middle}" y="${top + s.size + s.text + 6}" text-anchor="middle" font-size="${s.text}">${esc(clip(kind === "person" ? who.login : who.name, s.most))}</text>`);
    });
    y += Math.ceil(own.length / s.across) * s.height;
  }
  const more = doc.total - doc.sponsors.length;
  const say = !doc.sponsors.length ? "No sponsors yet. Be the first." : more > 0 ? `and ${more} more` : "";
  if (say) {
    parts.push(`<text x="${WIDTH / 2}" y="${y + 30}" text-anchor="middle" font-size="16" fill="${c.soft}">${esc(say)}</text>`);
    y += 48;
  }
  const clipped = (kind) => {
    const r = SHAPES[kind].round / SHAPES[kind].size;
    return `<clipPath id="${kind}" clipPathUnits="objectBoundingBox"><rect width="1" height="1" rx="${r.toFixed(4)}"/></clipPath>`;
  };
  return [
    `<svg xmlns="http://www.w3.org/2000/svg" width="${WIDTH}" height="${y}" viewBox="0 0 ${WIDTH} ${y}" role="img" font-family="-apple-system,BlinkMacSystemFont,'Segoe UI','Noto Sans',Helvetica,Arial,sans-serif" fill="${c.text}">`,
    "<title>The sponsors of Open Rattle</title>",
    `<defs>${clipped("organization")}${clipped("person")}</defs>`,
    `<rect width="${WIDTH}" height="${y}" fill="${c.page}"/>`,
    ...parts,
    "</svg>",
    "",
  ].join("\n");
};
