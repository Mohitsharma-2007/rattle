"""tools/site-stats makes the sponsor list from GitHub and never a bad one.

src/sponsors.js runs in node against a made-up GitHub: public sponsors in
pages, pictures, and failures where a test wants them. Any failure to read the
list writes nothing; a picture that fails never does.
"""
import base64
import json
import os
import re
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path
from xml.etree import ElementTree

JOB = Path(__file__).resolve().parents[2] / "tools/site-stats"
PNG = b"\x89PNG\r\n\x1a\n" + b"p" * 20
JPEG = b"\xff\xd8\xff\xe0" + b"j" * 20
HOST = "https://avatars.githubusercontent.com/u/"

HARNESS = r"""
const job = JSON.parse(require("fs").readFileSync(0, "utf8"));
const asked = [];
const fetch = async (url, init) => {
  asked.push({ url, method: init.method ?? "GET", auth: init.headers.Authorization ?? null, body: init.body ? JSON.parse(init.body) : null });
  if (url === "https://api.github.com/graphql") {
    if (job.throws) throw new Error("secret-token in a message");
    const at = Number(JSON.parse(init.body).variables.after ?? 0);
    const answer = job.answers[at];
    return { status: job.status ?? 200, json: async () => answer };
  }
  const p = job.pictures[url];
  if (!p) throw new Error("no network");
  const bytes = Buffer.from(p.bytes, "base64");
  return { status: p.status ?? 200, arrayBuffer: async () => bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.length) };
};
import(process.argv.at(-1)).then(async (m) => {
  let doc = null, stop = null;
  try { doc = await m.list({ fetch, token: "secret-token", previous: job.previous ?? null }); }
  catch (e) { if (!(e instanceof m.Stop)) throw e; stop = e.message; }
  console.log(JSON.stringify({ doc, stop, asked, light: doc && m.drawing(doc, "light"), dark: doc && m.drawing(doc, "dark") }));
});
"""


def who(login, kind="User", name=None, picture=None):
    return {"sponsorEntity": {"__typename": kind, "login": login, "name": name, "avatarUrl": picture or f"{HOST}{login}?s=96&v=4"}}


def answer(nodes, total=None, after=None):
    return {"data": {"organization": {"sponsorshipsAsMaintainer": {
        "totalCount": len(nodes) if total is None else total, "nodes": nodes,
        "pageInfo": {"hasNextPage": after is not None, "endCursor": after}}}}}


def png(*logins, bytes_=PNG):
    return {f"{HOST}{login}?s=96&v=4": {"bytes": base64.b64encode(bytes_).decode()} for login in logins}


# Skipped only on a machine without node; CI has it and must run these.
@unittest.skipUnless(shutil.which("node") or os.environ.get("CI"), "node is not installed")
class Sponsors(unittest.TestCase):
    def play(self, answers, pictures=None, **more):
        out = subprocess.run(["node", "-e", HARNESS, str(JOB / "src/sponsors.js")], capture_output=True, text=True, timeout=60,
                             input=json.dumps({"answers": answers, "pictures": pictures or {}, **more}))
        self.assertEqual(out.returncode, 0, out.stderr)
        return json.loads(out.stdout)

    def test_organizations_come_first_then_people_each_oldest_first_over_all_pages(self):
        got = self.play([answer([who("ann"), who("acme", "Organization", "Acme Works")], 4, "1"), answer([who("bob", name="Bob B"), who("zed", "Organization")], 4)],
                        png("ann", "acme", "bob", "zed"))
        doc = got["doc"]
        self.assertEqual([(s["login"], s["name"], s["kind"]) for s in doc["sponsors"]], [
            ("acme", "Acme Works", "organization"), ("zed", "zed", "organization"), ("ann", "ann", "person"), ("bob", "Bob B", "person")])
        self.assertEqual((doc["version"], doc["total"]), (1, 4))
        self.assertTrue(all(s["avatar"] == "data:image/png;base64," + base64.b64encode(PNG).decode() for s in doc["sponsors"]))

    def test_it_asks_only_for_active_public_sponsors_and_shows_the_token_to_github_alone(self):
        got = self.play([answer([who("ann")])], png("ann"))
        ask, picture = got["asked"]
        self.assertIn("activeOnly: true, includePrivate: false", ask["body"]["query"])
        self.assertEqual(ask["body"]["variables"], {"org": "openrattleorg", "after": None})
        self.assertEqual((ask["method"], ask["auth"], picture["auth"]), ("POST", "Bearer secret-token", None))
        self.assertNotIn("secret-token", json.dumps(got["doc"]) + got["light"])

    def test_a_list_that_cannot_be_read_stops_the_run_and_says_nothing_secret(self):
        good = answer([who("ann")])
        for more in ({"throws": True}, {"status": 502}, {"answers": [{**good, "errors": [{"message": "no"}]}]},
                     {"answers": [{"data": {"organization": None}}]}, {"answers": ["garbage"]}, {"answers": [answer([], -1)]},
                     {"answers": [answer([who("<b>")])]}, {"answers": [answer([who("ann", "Robot")])]},
                     {"answers": [answer([who("ann")], 2, "")]}):
            with self.subTest(more=more):
                got = self.play(**{"answers": [good], "pictures": png("ann"), **more})
                self.assertIsNone(got["doc"])
                self.assertTrue(got["stop"])
                self.assertNotIn("secret-token", got["stop"])

    def test_an_account_that_is_gone_is_left_out(self):
        got = self.play([answer([{"sponsorEntity": None}, who("ann")])], png("ann"))
        self.assertEqual([s["login"] for s in got["doc"]["sponsors"]], ["ann"])

    def test_a_picture_is_taken_only_from_github_and_only_if_it_is_a_small_picture(self):
        url = f"{HOST}ann?s=96&v=4"
        self.assertTrue(self.play([answer([who("ann")])], png("ann", bytes_=JPEG))["doc"]["sponsors"][0]["avatar"].startswith("data:image/jpeg;base64,"))
        for pictures in ({}, png("ann", bytes_=b"<svg onload=x>"), png("ann", bytes_=PNG + b"x" * 40000),
                         {url: {"status": 404, "bytes": base64.b64encode(PNG).decode()}}):
            got = self.play([answer([who("ann")])], pictures)
            self.assertIsNone(got["doc"]["sponsors"][0]["avatar"])
            self.assertIn(">A</text>", got["light"])  # their letter stands in
        got = self.play([answer([who("ann", picture="https://example.com/a.png")])])
        self.assertEqual(len(got["asked"]), 1)  # another host is never asked

    def test_the_last_picture_is_kept_and_not_asked_for_again(self):
        first = self.play([answer([who("ann")])], png("ann"))["doc"]
        again = self.play([answer([who("ann")])], previous=first)
        self.assertEqual((again["doc"], len(again["asked"])), (first, 1))
        new = f"{HOST}ann?s=96&v=5"
        failed = self.play([answer([who("ann", picture=new)])], previous=first)["doc"]
        self.assertEqual(failed, first)  # the old picture and its address, so the next run asks again
        changed = self.play([answer([who("ann", picture=new)])], {new: {"bytes": base64.b64encode(JPEG).decode()}}, previous=first)["doc"]["sponsors"][0]
        self.assertEqual((changed["from"], changed["avatar"][:15]), (new, "data:image/jpeg"))
        bad = {**first, "sponsors": [{**first["sponsors"][0], "avatar": 'data:image/png;base64,"/><script>'}]}
        self.assertIsNone(self.play([answer([who("ann")])], previous=bad)["doc"]["sponsors"][0]["avatar"])
        for previous in ("garbage", [1], {"sponsors": 3}, {"sponsors": [None]}):
            self.assertEqual(self.play([answer([])], previous=previous)["doc"]["sponsors"], [])
        self.assertEqual(self.play([answer([])], previous=first)["doc"]["sponsors"], [])  # who stops is gone

    def test_the_drawing_is_a_whole_svg_that_loads_nothing_and_shows_names_as_text(self):
        name = "\u202e<script>&\"'\x07 Ünï"
        got = self.play([answer([who("acme", "Organization", name), who("ann")])], png("ann"))
        self.assertEqual(got["doc"]["sponsors"][0]["name"], "<script>&\"' Ünï")
        self.assertNotEqual(got["light"], got["dark"])
        for svg in (got["light"], got["dark"]):
            root = ElementTree.fromstring(svg)
            tags = {e.tag.split("}")[1] for e in root.iter()}
            self.assertEqual(tags, {"svg", "title", "defs", "clipPath", "rect", "text", "image"})
            self.assertEqual([t.text for t in root.iter() if t.tag.endswith("text")], ["<", "<script>&\"' Ünï", "ann"])
            self.assertEqual(set(re.findall(r"https?://[^\"]+", svg)), {"http://www.w3.org/2000/svg"})
            for e in root.iter():
                if e.tag.endswith(("image", "rect")) and "x" in e.attrib:
                    self.assertGreaterEqual(float(e.get("x")), 0)
                    self.assertLessEqual(float(e.get("y")) + float(e.get("height")), float(root.get("height")))

    def test_no_sponsors_and_very_many_are_both_said(self):
        self.assertIn("No sponsors yet. Be the first.", self.play([answer([])])["light"])
        people = [who(f"p{i}") for i in range(100)]
        got = self.play([answer(people, 130, "1"), answer([who(f"q{i}") for i in range(30)], 130)])
        self.assertEqual((len(got["doc"]["sponsors"]), got["doc"]["total"]), (100, 130))
        self.assertIn("and 30 more", got["light"])
        self.assertNotIn("more", self.play([answer(people)])["light"])

    def test_the_command_keeps_the_last_files_when_it_cannot_ask(self):
        with tempfile.TemporaryDirectory() as tmp:
            (Path(tmp) / "sponsors.json").write_text("last", encoding="utf-8")
            env = {"PATH": os.environ["PATH"]}
            done = subprocess.run(["node", str(JOB / "src/sponsors.mjs"), tmp], env=env, capture_output=True, text=True, timeout=60)
            self.assertEqual((done.returncode, os.listdir(tmp)), (0, ["sponsors.json"]), done.stderr)
            self.assertIn("no GITHUB_TOKEN", done.stdout)
            done = subprocess.run(["node", str(JOB / "src/sponsors.mjs")], env=env, capture_output=True, text=True, timeout=60)
            self.assertEqual(done.returncode, 2)
        text = (JOB / "src/sponsors.mjs").read_text(encoding="utf-8")
        self.assertLess(text.index("process.exit(1)"), text.index("await writeFile("))  # written only after a good answer


if __name__ == "__main__":
    unittest.main()
