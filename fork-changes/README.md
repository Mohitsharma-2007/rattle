# Rows of the fork-change list, one file for each pull request

A pull request that edits a file of upstream's says so in a row. It can put
its rows in a file of its own here, NAME.yaml, so that two pull requests do not
conflict in FORK-CHANGES.yaml. The form is in that file's header.
.github/scripts/fork_changes.py reads both as one list.
