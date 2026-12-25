#!/usr/bin/env bash
# Land a pull request the way AGENTS.md says, keeping the author's credit:
#   1. bring main into the PR branch with a merge (never a rebase), and keep
#      both sides of a conflict in FORK-CHANGES.yaml, or of rows added to a list;
#   2. refuse unless the PR head is the commit the maintainer reviewed
#      (--reviewed SHA), so nothing pushed after the review can land and no
#      unread script of the PR runs in the steps below;
#   3. regenerate REDTEST-CHECKLIST.yaml so main never holds a stale one;
#   4. run the offline repo checks;
#   5. push to the PR branch (the author's fork when maintainers may edit it),
#      record the owner's approval on that exact commit (the `owner-approved`
#      commit status, which lets trusted-base pass on the owner's paths), wait
#      until ci-ok and trusted-base pass on it and every other workflow it
#      started has ended with none red (red_runs.py), read the reviews once
#      more, and merge that commit with a merge commit. It never merges over a
#      required check or a standing request for changes (review_hold.py). When main
#      moved meanwhile, step 4 runs once more on the tree the merge makes;
#   6. publish the web page to Cloudflare Pages when the PR changed it.
# Any other conflict stops the script for a person to resolve.
#
# Usage: tools/maintainer/land-pr.sh PR_NUMBER --reviewed SHA [--no-merge]
#   SHA is the PR head commit whose diff you read (gh pr view N --json headRefOid).
#   When CI takes long, use --no-merge, and run this again once ci-ok is green:
#   a reviewed head that is green and still merges cleanly lands without a new push.
set -euo pipefail
usage="usage: land-pr.sh PR_NUMBER --reviewed SHA [--no-merge]"
pr=${1:?$usage}; shift
reviewed= nomerge=
while [ $# -gt 0 ]; do
  case "$1" in
    --reviewed) reviewed=${2:?$usage}; shift 2 ;;
    --no-merge) nomerge=1; shift ;;
    *) echo "$usage" >&2; exit 2 ;;
  esac
done
[ -n "$reviewed" ] || { echo "land-pr: read the PR's diff first, then pass --reviewed SHA" >&2; exit 2; }
repo=openrattleorg/rattle
top=$(git rev-parse --show-toplevel); cd "$top"
[ -z "$(git status --porcelain --untracked-files=no)" ] || { echo "land-pr: the checkout has changes; commit or stash them" >&2; exit 1; }

info=$(gh pr view "$pr" -R "$repo" --json headRefName,headRepositoryOwner,headRepository,state \
  --jq '"\(.state) \(.headRepositoryOwner.login) \(.headRepository.name) \(.headRefName)"')
read -r state owner name ref <<<"$info"
[ "$state" = OPEN ] || { echo "land-pr: #$pr is $state" >&2; exit 1; }

# One landing at a time per checkout: a land-N branch that is not this PR's
# is another landing still running (its tests can take many minutes), and
# switching branches under it would carry its merge into this one.
others=$(git for-each-ref --format='%(refname:short)' 'refs/heads/land-*' | grep -vxF -e "land-$pr" -e "$ref" || true)
[ -z "$others" ] || { echo "land-pr: another landing is in progress here ($others); wait for it, or delete that branch if it was abandoned" >&2; exit 1; }

git fetch -q origin main
git fetch -q https://github.com/anthropics/rattle.git main:refs/upstream/main
git switch -q main && git merge -q --ff-only origin/main
# main's own copy, kept aside: the PR's copy must not judge the PR.
aside=$(mktemp -d)
trap 'rm -rf "$aside"' EXIT
cp tools/maintainer/ci_ok.py .github/scripts/keep_both.py .github/scripts/review_hold.py .github/scripts/red_runs.py "$aside"
ci_ok=$aside/ci_ok.py; keep_both=$aside/keep_both.py; review_hold=$aside/review_hold.py; red_runs=$aside/red_runs.py
roles=$aside/MAINTAINERS
main_before=$(git rev-parse HEAD)
git show "$main_before:MAINTAINERS" >"$roles"
git branch -D "land-$pr" >/dev/null 2>&1 || true
git fetch -q "https://github.com/$owner/$name.git" "$ref:land-$pr"
git switch -q "land-$pr"
before=$(git rev-parse HEAD)

# The maintainer reviewed one exact head commit; a later push must be read
# again. Check it before anything below runs the PR's own scripts.
case "$(git rev-parse "$before")" in
  "$(git rev-parse --verify -q "$reviewed^{commit}" 2>/dev/null || echo none)") ;;
  *) echo "land-pr: #$pr head is $before, not the reviewed $reviewed; read the new commits" >&2
     git switch -q main; exit 1 ;;
esac

clean=1
if ! git merge -q --no-edit origin/main; then
  clean=
  # Three files resolve themselves: FORK-CHANGES.yaml keeps both sides' rows,
  # MISTAKES.yaml keeps both sides' lessons (mistakes.py --resolve stops when
  # both sides changed the same lesson), and REDTEST-CHECKLIST.yaml is
  # regenerated just below, so either side does. Four lists keep both sides' new
  # rows when neither side changed an old one. Anything else is resolved by hand.
  for list in NAMING.yaml stack/README.md stack/test.sh stack/controls.py; do
    if git diff --name-only --diff-filter=U | grep -qxF "$list"; then
      python3 -B "$keep_both" "$list" || true  # what it leaves is still in conflict, and stops the landing below
    fi
  done
  conflicted=$(git diff --name-only --diff-filter=U)
  others=$(printf '%s\n' "$conflicted" | grep -vxF -e FORK-CHANGES.yaml -e MISTAKES.yaml -e REDTEST-CHECKLIST.yaml || true)
  if [ -n "$others" ]; then
    echo "land-pr: resolve these by hand, then commit and rerun:" >&2; echo "$others" >&2; exit 1
  fi
  if printf '%s\n' "$conflicted" | grep -qxF FORK-CHANGES.yaml; then
    python3 -B - <<'PY'
import re
p = "FORK-CHANGES.yaml"
s = open(p, encoding="utf-8").read()
def keep_both(m):
    ours = m.group(1)
    return ours + "".join(l for l in m.group(2).splitlines(True) if l not in ours)
s = re.sub(r"<<<<<<< [^\n]*\n(.*?)=======\n(.*?)>>>>>>> [^\n]*\n", keep_both, s, flags=re.S)
open(p, "w", encoding="utf-8").write(s)
PY
    python3 -B .github/scripts/fork_changes.py --tidy >/dev/null
    git add FORK-CHANGES.yaml
  fi
  if printf '%s\n' "$conflicted" | grep -qxF MISTAKES.yaml; then
    python3 -B .github/scripts/mistakes.py --resolve
    git add MISTAKES.yaml
  fi
  if printf '%s\n' "$conflicted" | grep -qxF REDTEST-CHECKLIST.yaml; then
    git checkout -q --theirs REDTEST-CHECKLIST.yaml
    python3 -B .github/scripts/redtest_checklist.py >/dev/null
    git add REDTEST-CHECKLIST.yaml
  fi
  git commit -q --no-edit
fi

python3 -B .github/scripts/redtest_checklist.py >/dev/null
if ! git diff --quiet REDTEST-CHECKLIST.yaml; then
  git commit -q -m "REDTEST-CHECKLIST.yaml: regenerate for #$pr" -m "No-lesson: routine reconcile when landing a PR" REDTEST-CHECKLIST.yaml
fi

python3 -B .github/scripts/tree_checks.py --base origin/main --upstream refs/upstream/main
[ ! -f antt/tools/american/american.py ] || python3 -B antt/tools/american/american.py --check >/dev/null

head=$(git rev-parse HEAD)
if [ "$head" != "$before" ]; then
  if [ -n "$clean" ] && [ -z "$nomerge" ] && python3 -B "$ci_ok" "$before"; then
    head=$before  # CI passed on what was reviewed, and the checks above passed on it merged with main
  else
    git push -q --no-verify "https://github.com/$owner/$name.git" "HEAD:$ref"
  fi
fi
git switch -q main
[ -n "$nomerge" ] && { echo "land-pr: #$pr is ready"; exit 0; }
# The owner lands this exact commit, and says so on it. trusted-base passes on
# the owner's paths only with this status from the owner's account.
gh api -X POST "repos/$repo/statuses/$head" -f state=success -f context=owner-approved \
  -f "description=The owner lands this commit with land-pr.sh (#$pr)" >/dev/null
# trusted-base may have run before the approval was there: start it once more.
# It passes only when the other workflows have ended, so they are waited for before it.
if ! python3 -B "$ci_ok" "$head" --wait || ! python3 -B "$red_runs" "$repo" "$head" --wait >&2 ||
   ! python3 -B "$ci_ok" "$head" --check trusted-base --rerun --wait; then
  git branch -D "land-$pr" >/dev/null
  echo "land-pr: #$pr is not merged: ci-ok, trusted-base and the other workflows have not all passed on $head" >&2; exit 1
fi
# Asked now and not earlier: a check that passed an hour ago knows no newer
# review (MISTAKES: landed-over-a-request-for-changes).
if ! python3 -B "$review_hold" "$repo" "$pr" "$head" "$roles" >&2; then
  git branch -D "land-$pr" >/dev/null
  echo "land-pr: #$pr is not merged: its reviews hold it, or could not be read" >&2; exit 1
fi
# main may have moved while the checks ran, and two changes that are green apart can
# be red together (MISTAKES: green-apart-red-together). So the quick checks run once
# more on the tree that this merge makes, unless that is the one they ran on above.
git fetch -q origin main
if [ "$(git rev-parse origin/main)" != "$main_before" ] &&
   ! PR_BODY=$(gh pr view "$pr" -R "$repo" --json body --jq .body) \
     python3 -B .github/scripts/tree_checks.py --merge origin/main "$head" --upstream refs/upstream/main >&2; then
  git branch -D "land-$pr" >/dev/null
  echo "land-pr: #$pr is not merged: main moved, and the quick checks fail on the two together" >&2; exit 1
fi
# Never with administrator rights: those pass over the required checks
# (MISTAKES: admin-merge-skips-every-check). GitHub refuses when the head moved.
gh api -X PUT "repos/$repo/pulls/$pr/merge" -f sha="$head" -f merge_method=merge >/dev/null
# GitHub can take a moment to show the merge; wait for it before reading main.
merged=$(gh pr view "$pr" -R "$repo" --json mergeCommit --jq .mergeCommit.oid)
for _ in $(seq 20); do
  git fetch -q origin main
  git merge-base --is-ancestor "$merged" origin/main 2>/dev/null && break
  sleep 3
done
git merge -q --ff-only origin/main
git branch -D "land-$pr" >/dev/null
echo "land-pr: #$pr merged"

# The web page is served from Cloudflare Pages; publish it when the PR changed
# anything the page is built from. This is pages.yml's path list (test_land_pr.py
# keeps the two in step): the GitHub workflow only builds, so a publish
# happens here or not at all.
page_paths='^(site/|\.github/workflows/pages\.yml$|\.github/wrangler/|\.github/scripts/(build_site\.sh|fork_table\.py|support_matrix\.py|table_svg\.py)$|FUNCTIONALITY-CHECKLIST\.yaml$|tools/site-stats/numbers\.json$)'
if git diff --name-only "$main_before" HEAD | grep -qE "$page_paths"; then
  tools/maintainer/deploy-site.sh || echo "land-pr: #$pr landed but the site did not publish; run tools/maintainer/deploy-site.sh" >&2
fi
