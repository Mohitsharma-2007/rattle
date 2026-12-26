# The stats job for openrattle.org

The web page shows numbers from GitHub: stars, contributors, commits ahead of upstream, merged pull requests, and the fork table. This job keeps them current, for free. No count is typed by hand anywhere: not on the page, not in the README.

| Part | What it does |
|---|---|
| `numbers.json` | The one list of numbers: each one's name, words, format, where GitHub's API has it, and where it shows |
| `src/stats.js` | All the logic: which GitHub calls to make, how to check the answers, what the file looks like |
| `src/main.mjs` | One run: reads the last `stats.json`, asks GitHub, writes the new file only if the run succeeded |
| `src/readme.js` | Writes `README.md` of `openrattleorg/stats` from the file: our numbers and the fork table as a text table, which rattle's README links to |
| `src/table.js` | Draws the same fork table as `forks.svg` and `forks-dark.svg`, which the front page of rattle's README shows: a README cannot read a file, and a picture there updates without a commit to rattle |
| `src/sponsors.js`, `src/sponsors.mjs` | Ask GitHub who sponsors us in public and make `sponsors.json` for the page, and `sponsors.svg` and `sponsors-dark.svg` for the README: organizations first, then people, each oldest first, with their pictures inside the files. A sponsor who chose to be private is never asked for, and one who stops is gone at the next run |
| [`support_matrix.py`](../../.github/scripts/support_matrix.py) `--publish` | Makes `tables/` from `FUNCTIONALITY-CHECKLIST.yaml` and `site/support.json`: one drawing for each support table of rattle's README, and `tables.json`, the same tables for the page. The table that compares us with the original Rattle has its own drawing and `original.json` |
| `publish.sh` | One run and its commit: `src/main.mjs`, the support tables and the sponsor list, then `stats.json`, `README.md`, the two drawn fork tables, the three sponsor files and `tables/` are committed and pushed if they changed |
| `stats.yml` | The workflow of the public repo [`openrattleorg/stats`](https://github.com/openrattleorg/stats): about every six minutes it runs `publish.sh` from this repo's `main`, then starts its own next run |
| [`site/live-stats.js`](../../site/live-stats.js) | The page's side: reads `https://raw.githubusercontent.com/openrattleorg/stats/main/stats.json`, and asks GitHub's public API itself when that file is more than 15 minutes old |
| [`site/live-tables.js`](../../site/live-tables.js) | Puts the tables of `tables.json` and `original.json` on the page when they are newer than the ones it was built with |

## Three layers, so no one of them has to work

| Layer | Gives | When it fails |
|---|---|---|
| The page's own build | Every number, as of the last deploy | Never: it is the page |
| `stats.json` (the workflow) | Every number and the fork table, minutes old | The page uses the next layer; after 12 hours the `welcome` workflow opens an issue |
| GitHub's API, from the visitor's browser | Stars, forks, commits ahead, merged pull requests, as of now | The visitor's address has used its 60 calls an hour: the page keeps what it has and shows no error |

## Adding a number, or a place to show one

| To | Change |
|---|---|
| Show an existing number somewhere else on the page | Put `data-stat="KEY"` on an element that holds only text. The build fills it and the script keeps it current |
| Show it on the page's stats block or in the stats repository's README | Add `page` or `readme` to its `shown` in `numbers.json` |
| Change how it is written | Its `format` in `numbers.json`: `plain` (1436) or `grouped` (1,436) |
| Add a new number | One line in `numbers.json`; the value in `repo` of the file (`src/stats.js`) and in `values` of `.github/scripts/fork_table.py`; and, if GitHub's API gives it to a browser in one call, one line in `LIVE` of `site/live-stats.js` |

The tests fail when the list, the file, the page and the script disagree.

## Rules it keeps

- **A page view costs nothing.** Visitors read a static file from GitHub's raw file CDN. No Cloudflare Worker, bucket or KV is involved, so nothing here spends Cloudflare quota.
- **The data has its own repo.** A commit every few minutes would bloat every clone of rattle, so `stats.json` lives in `openrattleorg/stats`, which holds only the workflow and what the job writes: that file, its `README.md`, the two drawn fork tables, the three sponsor files and `tables/`. Only its admins and its own Actions token can push there.
- **No secret in GitHub.** The workflow uses GitHub's built-in token, which reads public data (1,000 calls an hour) and pushes to its own repo. One round makes at most 39 calls; the sponsor list is one more question a run, which GitHub counts apart. A run is one round, so an hour of twelve runs stays under 470; until every fork has been looked at once, a run is up to four rounds.
- **One chain of runs.** One run goes at a time and at most one waits, so the chain never doubles. Nobody force-pushes.
- **Nobody's computer.** All of it runs on GitHub, and no maintainer keeps a machine on or a token for it.
- **A visitor sends GitHub nothing of their own.** The page's requests carry no cookie, no referrer and no header of ours, read public data only, and are made only when the file is old.
- **A GitHub failure writes nothing.** No answer, a rate limit, a 5xx or an answer in another shape stops the run, and the last good file stays. Its `as_of` date then gets older, and the page says so ("updated 40 min ago").
- **The code is reviewed here.** The workflow runs `tools/site-stats` from rattle's `main`, so a change to the job goes through a rattle pull request. The rattle checkout gets no token.
- **No email address is kept.** People without a GitHub account are counted, never stored.

GitHub starts a timed workflow late, and in December 2026 ran this one every three to nine hours instead of every five minutes. So the workflow keeps its own time: each run waits five minutes in the environment `every-five-minutes` (GitHub's wait timer, which holds no runner), does the job, and starts the next run. The schedule only starts the chain again if it ever broke. The file is then normally about ten minutes old at most, plus the time GitHub takes to find a free runner; when that is long, the page asks GitHub itself for stars, forks, commits ahead and merged pull requests, and the contributor count and the fork table wait for the next run.

## The file

```json
{
  "version": 1,
  "updated": "2026-12-20T12:10:00Z",
  "as_of": "2026-12-20T12:10:00Z",
  "repo": {"name": "openrattleorg/rattle", "stars": 24, "forks": 17, "ahead": 1028, "contributors": 22, "merged_prs": 433},
  "forks": {"complete": true, "rows": [{"name": "openrattleorg/rattle", "ahead": 1028, "contributors": 22, "stars": 24}]},
  "state": {}
}
```

| Field | Meaning |
|---|---|
| `updated` | When the file was written |
| `as_of` | The oldest check behind any number in it. The page's "updated N min ago" uses this one |
| `repo` | Our own numbers. `null` until the first measure is done |
| `forks.rows` | The top ten forks in rank order: most commits ahead, then contributors, then stars, then name |
| `forks.complete` | `true` once every fork of upstream has been looked at. The page rewrites its table only then |
| `state` | The job's own notes for its next run: the forks it tracks, where the sweep is. The page ignores it |

For Open Rattle, commits ahead is GitHub's `ahead_by` for upstream's default branch against ours, and contributors are the people with commits on ours who have none on upstream's, bots left out. Every other fork is measured against our main instead: a fork that merged our work would otherwise be credited with our commits and our people. Ours holds every upstream commit, so what is left is the fork's own work: its `ahead_by` against our main, and the distinct authors of those commits (an account, else an email held only for the count), bots left out.

## The support tables

A pull request that finishes a feature sets its row in `FUNCTIONALITY-CHECKLIST.yaml` to `Yes` and names its test, which CI checks. Nothing else is needed: the next run after the merge makes every support table again, and the README and the page both show the feature as done. The README's text changes only when a table is added, renamed or removed, and CI fails (`support_matrix.py --check`) until it is made again. If the tables cannot be made, the numbers are still pushed and the run fails. The sponsor list has the same rule.

## Tests

```sh
python3 -B -m unittest discover -s .github/scripts -p 'test_site_stats.py'
python3 -B -m unittest discover -s .github/scripts -p 'test_sponsors.py'
python3 -B -m unittest discover -s .github/scripts -p 'test_live_stats.py'
python3 -B -m unittest discover -s .github/scripts -p 'test_live_tables.py'
python3 -B -m unittest discover -s .github/scripts -p 'test_support_matrix.py'
```

The first four need `node`. They run the real code against a made-up GitHub and a made-up page.

## Setting it up (maintainers, once)

1. Create the public repo `openrattleorg/stats` with this `stats.yml` as `.github/workflows/stats.yml`, under the same licence.
2. In its Settings → Environments, create `every-five-minutes` with a wait timer of 5 minutes and nothing else.
3. Run the workflow once by hand (Actions → stats → Run workflow); after that each run starts the next.
4. Protect its `main` branch so only admins and its Actions can push.

When `stats.yml` changes here, copy it to `openrattleorg/stats` too. The job overwrites that repository's `README.md` on every run, so change its words in `src/readme.js`, never there.

### Turning it off

Disable the workflow in `openrattleorg/stats`. The last file stays, and the page shows it with its true age, topping up from GitHub's API what it can.
