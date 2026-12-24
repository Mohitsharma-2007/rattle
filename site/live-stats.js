// Copyright 2026 Open Rattle contributors. Apache-2.0.
// Live numbers for the page. The page ships with the numbers of its last
// build. This script brings them up to date from two places, in this order:
//
//   1. stats.json, one file the stats job (tools/site-stats) writes every few
//      minutes. It holds every number and the fork table.
//   2. GitHub's own public API, asked only when both the file and the page's
//      build are more than FRESH old. It gives the numbers in LIVE below, so
//      a late stats job never leaves the page hours behind.
//
// Which numbers exist, and how each is written, is decided in
// tools/site-stats/numbers.json. Any element with data-stat="KEY" is kept up
// to date, wherever it stands on the page; the build writes its first text
// and its data-format. Whatever goes wrong (no file, no network, GitHub
// refusing a visitor who has used up the hourly calls of their address, an
// answer in another shape), the numbers already on the page stay.
//
// The fork table is rewritten only when the file says every fork was looked
// at and its rows are in rank order; the line "updated N min ago" is the age
// of the newest numbers shown.
(() => {
  const FILE = "https://raw.githubusercontent.com/openrattleorg/stats/main/stats.json";
  const API = "https://api.github.com";
  const OURS = "openrattleorg/rattle";
  const NAME = /^[A-Za-z0-9](?:[A-Za-z0-9-]{0,38})\/[A-Za-z0-9._-]{1,100}$/;
  const BRANCH = /^[A-Za-z0-9._\/-]{1,200}$/;
  const KEY = /^[a-z][a-z_]{0,30}$/;
  const STAMP = /^\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ$/;
  const EVERY = 5 * 60 * 1000; // how often the file is read again
  const SKEW = 5 * 60 * 1000; // a visitor's clock may be a little off
  const FRESH = 15 * 60 * 1000; // numbers this new need no second opinion
  const REST = 30 * 60 * 1000; // after GitHub gives no answer, how long before it is asked again
  const PLAIN = { credentials: "omit", referrerPolicy: "no-referrer" }; // nothing of the visitor's is sent, and no header of ours

  const isCount = (v) => typeof v === "number" && Number.isSafeInteger(v) && v >= 0;
  const isObject = (v) => typeof v === "object" && v !== null && !Array.isArray(v);
  const isBranch = (v) => typeof v === "string" && BRANCH.test(v) && !v.includes("..");
  const time = (v) => (typeof v === "string" && STAMP.test(v) ? Date.parse(v) : NaN);

  // How a count is written. The same names as in numbers.json and in
  // .github/scripts/fork_table.py, which writes the page's first numbers.
  const FORMATS = {
    plain: (n) => String(n),
    grouped: (n) => String(n).replace(/\B(?=(\d{3})+$)/g, ","),
  };

  // What GitHub is asked when the file is old: three addresses...
  const ASK = {
    repo: () => `/repos/${OURS}`,
    compare: (r) => `/repos/${r.parent.full_name}/compare/${r.parent.default_branch}...${OURS.replace("/", ":")}:${r.default_branch}?per_page=1&page=2`,
    search: () => `/search/issues?per_page=1&q=${encodeURIComponent(`repo:${OURS} is:pr is:merged`)}`,
  };
  // ...and the numbers read from their answers: number -> [answer, how to read it].
  const LIVE = {
    stars: ["repo", (a) => a.stargazers_count],
    forks: ["repo", (a) => a.forks_count],
    ahead: ["compare", (a) => a.ahead_by],
    merged_prs: ["search", (a) => (a.incomplete_results === false ? a.total_count : null)],
  };

  // Most commits ahead first, then contributors, then stars, then name.
  const before = (a, b) =>
    b.ahead - a.ahead || b.contributors - a.contributors || b.stars - a.stars || (a.name < b.name ? -1 : a.name > b.name ? 1 : 0);

  // What the page may use from the file: {at, repo, rows}, or null. `repo`
  // holds the file's counts by name; `rows` is null unless the table is
  // whole and its order holds.
  const read = (doc, now) => {
    if (!isObject(doc) || doc.version !== 1 || !isObject(doc.repo) || doc.repo.name !== OURS) return null;
    const at = time(doc.as_of);
    if (Number.isNaN(at) || at > now + SKEW) return null;
    const repo = {};
    for (const [key, value] of Object.entries(doc.repo)) {
      if (key === "name") continue;
      if (!KEY.test(key) || !isCount(value)) return null; // one bad number: the whole file is not trusted
      repo[key] = value;
    }
    if (!["ahead", "contributors", "stars"].every((k) => k in repo)) return null; // our row needs these
    let rows = null;
    const f = doc.forks;
    if (isObject(f) && f.complete === true && Array.isArray(f.rows) && f.rows.length >= 1 && f.rows.length <= 10) {
      const ok = f.rows.every((r) => isObject(r) && typeof r.name === "string" && NAME.test(r.name) &&
        isCount(r.ahead) && r.ahead > 0 && isCount(r.contributors) && isCount(r.stars));
      const sorted = ok && f.rows.every((r, i) => i === 0 || before(f.rows[i - 1], r) < 0);
      const mine = ok && f.rows.find((r) => r.name === OURS);
      // Our row must say what the numbers above say.
      if (sorted && mine && mine.ahead === repo.ahead && mine.contributors === repo.contributors &&
          mine.stars === repo.stars) {
        rows = f.rows.map((r) => ({ name: r.name, ahead: r.ahead, contributors: r.contributors, stars: r.stars }));
      }
    }
    return { at, repo, rows };
  };

  // One answer from GitHub's API as an object, or null.
  const ask = async (get, path) => {
    try {
      const answer = await get(API + path, PLAIN);
      if (!answer.ok) return null;
      const body = await answer.json();
      return isObject(body) ? body : null;
    } catch {
      return null;
    }
  };

  // The numbers GitHub gives right now: {stars: 64, ...}, or null when it
  // gave none (no network, or this visitor's address has no call left).
  // Our repository is asked first, and nothing else when it does not answer
  // or its answer is not whole; another answer that fails leaves only its
  // own number as it was.
  const live = async (get) => {
    const repo = await ask(get, ASK.repo());
    if (!repo || repo.full_name !== OURS) return null;
    const p = repo.parent;
    const knows = isObject(p) && typeof p.full_name === "string" && NAME.test(p.full_name) &&
      isBranch(p.default_branch) && isBranch(repo.default_branch);
    const [compare, search] = await Promise.all([knows ? ask(get, ASK.compare(repo)) : null, ask(get, ASK.search())]);
    const answers = { repo, compare, search };
    const values = {};
    for (const [key, [from, pick]] of Object.entries(LIVE)) {
      const v = answers[from] ? pick(answers[from]) : null;
      if (isCount(v)) values[key] = v;
    }
    const whole = Object.entries(LIVE).every(([key, [from]]) => from !== "repo" || key in values);
    return whole ? values : null;
  };

  // "updated 3 min ago", from the numbers' date and the visitor's clock.
  const ago = (at, now) => {
    const min = Math.floor((now - at) / 60000);
    if (min < 1) return "updated just now";
    if (min < 60) return `updated ${min} min ago`;
    const hours = Math.floor(min / 60);
    if (hours < 48) return `updated ${hours} h ago`;
    return `updated ${Math.floor(hours / 24)} days ago`;
  };

  const put = (node, text) => {
    if (node && node.textContent !== text) node.textContent = text;
  };

  const table = (doc, rows) => {
    const t = doc.querySelector("table.forks");
    if (!t) return;
    const heads = [...t.querySelectorAll("thead th")].map((th) => th.textContent.trim());
    const cols = ["#", "Fork", "Own commits", "Contributors", "Stars"];
    if (heads.length !== cols.length || heads.some((h, i) => h !== cols[i])) return;
    const trs = [...t.querySelectorAll("tbody tr")];
    const parts = trs.map((tr) => ({ tr, cells: [...tr.querySelectorAll("td")], link: tr.querySelector("a") }));
    if (parts.some((p) => p.cells.length !== cols.length || !p.link)) return;
    parts.forEach(({ tr, cells, link }, i) => {
      const r = rows[i];
      tr.hidden = !r; // fewer forks than rows: the spare rows are hidden
      if (!r) return;
      put(cells[0], String(i + 1));
      put(link, r.name);
      const href = `https://github.com/${r.name}`;
      if (link.getAttribute("href") !== href) link.setAttribute("href", href);
      put(cells[2], String(r.ahead));
      put(cells[3], String(r.contributors));
      put(cells[4], String(r.stars));
      const cls = r.name === OURS ? "ours" : "";
      if (tr.className !== cls) tr.className = cls;
    });
    // A sentence that holds only while we are the first row carries, in
    // data-unless-first, the wording to fall back to when the rows say
    // otherwise. Its first-place wording is kept in data-if-first the first
    // time it is seen, so a later table that puts us first again restores it.
    for (const node of doc.querySelectorAll("[data-unless-first]")) {
      let first = node.getAttribute("data-if-first");
      if (first === null) node.setAttribute("data-if-first", (first = node.textContent));
      put(node, rows[0].name === OURS ? first : node.getAttribute("data-unless-first"));
    }
  };

  // Our own row follows our numbers, but only if it then still sorts where
  // it stands among the rows in view: the table is never made to lie.
  const ownRow = (doc, values) => {
    const t = doc.querySelector("table.forks");
    if (!t) return;
    const rows = [...t.querySelectorAll("tbody tr")].filter((tr) => !tr.hidden).map((tr) => {
      const cells = [...tr.querySelectorAll("td")];
      const link = tr.querySelector("a");
      const n = cells.slice(2, 5).map((c) => (/^\d{1,15}$/.test(c.textContent) ? Number(c.textContent) : NaN));
      return { cells, name: link ? link.textContent.trim() : "", ahead: n[0], contributors: n[1], stars: n[2] };
    });
    if (rows.some((r) => r.cells.length !== 5 || !r.name || [r.ahead, r.contributors, r.stars].some(Number.isNaN))) return;
    const i = rows.findIndex((r) => r.name === OURS);
    if (i < 0) return;
    const mine = { ...rows[i] };
    for (const k of ["ahead", "contributors", "stars"]) if (isCount(values[k])) mine[k] = values[k];
    const next = rows.map((r, k) => (k === i ? mine : r));
    if (!next.every((r, k) => k === 0 || before(next[k - 1], r) < 0)) return;
    put(rows[i].cells[2], String(mine.ahead));
    put(rows[i].cells[3], String(mine.contributors));
    put(rows[i].cells[4], String(mine.stars));
  };

  // When the page was built, or NaN on a page without the status line.
  const builtAt = (doc) => {
    const when = doc.querySelector("[data-stats-when]");
    return when ? time(when.getAttribute("data-built")) : NaN;
  };

  // Writes the numbers into the page: the file's (unless the file is not
  // usable or is older than the page itself), then GitHub's own on top:
  // `fresh` is {at, values}, given only when it is newer than both. Returns
  // the date of the newest numbers shown, or null when there was nothing
  // to show.
  const show = (doc, file, fresh, now) => {
    const when = doc.querySelector("[data-stats-when]");
    const built = builtAt(doc);
    if (!when || Number.isNaN(built)) return null;
    let got = read(file, now);
    if (got && got.at < built) got = null;
    if (!got && !fresh) return null;
    const values = { ...(got ? got.repo : {}), ...(fresh ? fresh.values : {}) };
    for (const node of doc.querySelectorAll("[data-stat]")) {
      const key = node.getAttribute("data-stat");
      if (!Object.hasOwn(values, key)) continue;
      const how = node.getAttribute("data-format") ?? "plain";
      if (Object.hasOwn(FORMATS, how)) put(node, FORMATS[how](values[key]));
    }
    if (got && got.rows) table(doc, got.rows);
    ownRow(doc, values);
    const at = fresh ? fresh.at : got.at;
    put(when, ago(at, now));
    return at;
  };

  // One round: the file, then GitHub itself if what we have is old. `rest`
  // is an open tab's memory: what GitHub last gave it, and until when
  // GitHub is not to be asked again after giving nothing.
  const load = async (doc, get, now, rest = { until: 0, last: null }) => {
    let file = null;
    try {
      const answer = await get(FILE, PLAIN);
      if (answer.ok) file = await answer.json();
    } catch {
      file = null;
    }
    try {
      const built = builtAt(doc);
      if (Number.isNaN(built)) return null;
      const got = read(file, now());
      const newest = Math.max(built, got ? got.at : 0);
      let fresh = rest.last && rest.last.at > newest ? rest.last : null;
      if (now() - Math.max(newest, fresh ? fresh.at : 0) > FRESH && now() >= rest.until) {
        const values = await live(get);
        if (values) fresh = rest.last = { at: now(), values: { ...(fresh ? fresh.values : {}), ...values } };
        else rest.until = now() + REST;
      }
      return show(doc, file, fresh, now());
    } catch {
      return null;
    }
  };

  // In a browser: read once, then keep the "N min ago" line true and read
  // again every five minutes while the tab is in view.
  const start = (doc, get, now, every) => {
    let at = null;
    let asked = 0;
    const rest = { until: 0, last: null };
    const tick = async () => {
      const when = doc.querySelector("[data-stats-when]");
      if (at !== null && when) put(when, ago(at, now()));
      if (doc.visibilityState === "hidden" || now() - asked < EVERY) return;
      asked = now();
      at = (await load(doc, get, now, rest)) ?? at;
    };
    tick();
    every(tick, 60000);
  };

  if (typeof module === "object" && module.exports) {
    module.exports = { FILE, API, ASK, LIVE, FORMATS, FRESH, REST, read, live, ago, show, load, start }; // for the tests
  } else if (typeof fetch === "function" && document.querySelector("[data-stats-when]")) {
    start(document, (url, init) => fetch(url, init), () => Date.now(), (f, ms) => setInterval(f, ms));
  }
})();
