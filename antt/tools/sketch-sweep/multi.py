#!/usr/bin/env python3
# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

"""sweep.py with SEVERAL clauses of a text made holes at once (README.md, 'Several holes at once').

Usage: as sweep.py's, with the same options:  python3 tools/sketch-sweep/multi.py --base PROGRAM --head PROGRAM --work DIR --jobs 12

Only the maker of sketches is replaced. For each clause i of a text, in the order of the text: clauses i and i+1; i and i+2; i, i+1 and i+2.
Only the texts that mention a dimension are taken: the aim is what is compared at a path constructor's faces.
"""

import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
# (sweep.py sets this too, but too late for its own .pyc: Python writes that before the file's first line runs)
sys.dont_write_bytecode = True
try:
    from . import sweep
except ImportError:  # run by its path
    import sweep

paste_back = sweep.paste_back


def holes_of(source):
    """As sweep.holes_of. The 'line' of a sketch is ten times the line of its first clause, plus 0, 1 or 2 for which clauses go with it."""
    if "𝕀" not in source:
        return []
    text = paste_back.Text(source)
    if text.pairs is None:
        return None
    spans = []
    clauses = [c for c, _, _ in paste_back.every_clause(paste_back.outline(text))]
    for clause in sorted(clauses, key=lambda c: c.lo):
        if clause.equals + 1 >= clause.body_end:
            continue
        first, last = text.toks[clause.equals + 1], text.toks[clause.body_end - 1]
        if first is last and first.text.startswith("?"):
            continue  # a hole already
        spans.append((text.toks[clause.lo].line + 1, first.start, last.end))

    def punched(which):
        out = source
        for _, lo, hi in sorted((spans[k] for k in which), key=lambda s: -s[1]):
            out = out[:lo] + "?" + out[hi:]
        return out

    found = []
    for i in range(len(spans)):
        for k, which in enumerate(((i, i + 1), (i, i + 2), (i, i + 1, i + 2))):
            if which[-1] < len(spans):
                found.append((spans[i][0] * 10 + k, punched(which)))
    return found


if __name__ == "__main__":
    sweep.holes_of = holes_of
    sys.exit(sweep.main(sys.argv[1:]))
