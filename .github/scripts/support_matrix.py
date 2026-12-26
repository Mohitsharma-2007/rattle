"""Make the support tables from site/support.json and FUNCTIONALITY-CHECKLIST.yaml.

One source, two readers, the same tables. The site has every table as real text
(selectable, searchable, read by screen readers). The README shows the same
tables drawn by table_svg.py, because GitHub puts a sideways scroll bar under a
wide text table and the owner wants none; each drawing links to its text on the
site. Both have the same titles, columns, rows and order (the owner, 22 Dec
2026: "make sure tables on github and website is same!"): a drawing is never
turned on its side, and a table with many columns gets smaller letters.

Nobody has to redraw anything when a feature is done. A pull request that sets
a checklist row to Yes is enough: the stats job (tools/site-stats) runs this
with --publish on main about every six minutes and commits the drawings and
tables.json to openrattleorg/stats. The README shows the drawings from there,
site/live-tables.js puts tables.json into the page, and build_site.sh writes
the same tables into the page it builds. So neither the README nor the page in
this repository holds a count, and neither changes when a row does.

No table is folded away behind a click, on either. Each grid is ONE table with
every row and column in it, like a spreadsheet, at every width: its columns are
never split over smaller tables, never lists or cards (the owner, twice:
site-grid-turned-into-cards in MISTAKES.yaml). A long grid is several full
tables, one for each topic, with no scroll box (the owner, 22 Dec 2026:
"breakup into many table"). Besides the hand-made grids, three kinds are made
from the checklist, so no feature is ever only a number in "86 of 120":
"platforms" (one row for each UI feature, one column for each platform), "list"
(every feature of one area, with its test or what is missing) and "areas" (the
totals).

Every cell is a count, "25/150 features" or "2/3 checkpoints": green when it is
full, yellow (in development) when it is not. No cell says "roadmap" or "works
today" (the owner, 22 Dec 2026).

One more table stands apart, in its own section and block (the owner, 23 Dec
2026: "a seperate table, dont merge into existing one and cause confusion"): how
much of the checklist Anthropic's Rattle had, by each row's origin, next to ours.

Usage: support_matrix.py                       rewrite the README's blocks
       support_matrix.py --check               fail if one of them is stale
       support_matrix.py --page FILE --as-of T [--source DIR]   put the tables into a built page
       support_matrix.py --publish DIR --as-of T                write DIR/tables/
T is the date of the commit the tables are made from, as 2026-12-22T02:00:00Z.
"""
import argparse
import hashlib
import html
import html.parser
import json
import re
import sys
from pathlib import Path

import functionality_checklist
import table_svg

ROOT = Path(__file__).resolve().parents[2]
DATA = "site/support.json"
ISSUES = "https://github.com/openrattleorg/rattle/issues/"
START, END = "<!-- support:start -->", "<!-- support:end -->"
ORIGINAL = "<!-- original:start -->", "<!-- original:end -->"  # a table of its own, in a section of its own
NOT_PLANNED = "Not planned"
NOT_APPLICABLE = "n/a"
PICTURES = "https://raw.githubusercontent.com/openrattleorg/stats/main/tables"  # where the stats job puts the drawings
STAMP = re.compile(r"\d{4}-\d\d-\d\dT\d\d:\d\d:\d\dZ")
PAGE = "https://openrattle.org/"
DENSE = 6  # a drawn grid with more columns than this gets smaller letters
# The widths of the drawn columns, for each kind of table made from the checklist.
WIDTHS = {"platforms": [170] + [90] * 7, "list": [272, 112, 256, 94, 66], "areas": [320, 160, 160, 160], "original": [320, 240, 240]}
BLOB = "https://github.com/openrattleorg/rattle/blob/main/"
WORDS = {"no": "Not planned", "na": "n/a"}  # everything else shows its count: 2/2, 25/150, 0/2
PARTS = {"yes": "Done", "dev": "In development", "no": "Not planned"}  # a list's tables
UNITS = ("features", "checks", "checkpoints")
TOTALS = "How much works, counted"  # the first of a platforms grid's tables
EMPTY = "Nothing here right now"  # a list always has its first two tables, so a finished feature never renames one
DESKTOP, MOBILE = 261, 262  # the issues of the native renderers
# How a UI feature reaches each platform: its state in the shared code, the
# web, macOS, Windows, Linux, iOS and Android. "own" is the state of the
# feature's checklist row, "wait" waits for that platform's renderer, "mac" the
# same where the first native window is being built.
# A feature has three checkpoints on a platform: it works in the shared code,
# the platform's page or window that carries it exists, and a test drives it
# there (web_test, macos_test in its row). A finished feature has two of them
# under "next" and "mac", and one under "wait".
PLACES = ("Shared code", "Web", "macOS", "Windows", "Linux", "iOS", "Android")
CARRIED = "2/3 checkpoints"
SHARED = "1/3 checkpoints"
# Anywhere else a feature has two checkpoints: it works, and a test proves it.
# A row that lists its own steps (done_steps, open_steps) counts those instead.
CHECKPOINTS, ON_A_PLATFORM = 2, 3
KINDS = {
    "everywhere": ("own", "own", "mac", "wait", "wait", "wait", "wait"),
    # done and tested in the shared code, not yet carried by the browser host
    "events": ("own", "next", "mac", "wait", "wait", "wait", "wait"),
    "missing": ("own", "own", "wait", "wait", "wait", "wait", "wait"),
    "web": ("own", "own", "na", "na", "na", "na", "na"),
    # what the systems themselves offer, from their own documentation (Dec 2026:
    # the "sources" in site/support.json). Mice work on iPads and Android, touch
    # on Macs with a touch display; no phone lets an app take global shortcuts.
    "gesture": ("na", "own", "own", "own", "own", "own", "own"),
    "haptic": ("na", "own", "own", "own", "na", "own", "own"),
    "menu-bar": ("na", "na", "own", "own", "own", "own", "na"),
    "native": ("na", "na", "own", "own", "own", "own", "own"),
    "desktop": ("na", "na", "own", "own", "own", "na", "na"),
    "mobile": ("na", "na", "na", "na", "na", "own", "own"),
    "terminal": ("own", "na", "own", "own", "own", "na", "na"),
    "tool": ("own", "na", "na", "na", "na", "na", "na"),
}


def done_of(rows):
    """How many of the checklist rows are not open: Yes, or an owner ruling."""
    return sum(r.get("openrattle") != "No" for r in rows)


def steps_of(row, column=None):
    """(done, open): the steps of an open row that count in this column, or all of them.

    "macOS - a native window" counts in the macOS column only; a step that names no column counts in each.
    """
    def mine(step):
        name, dash, _ = step.partition(" - ")
        return column is None or not dash or name == column

    return tuple([s for s in row.get(key, ()) if mine(s)] for key in ("done_steps", "open_steps"))


def counted(done, total, unit):
    """(state, words) of a count: all of it is green, anything less is in development, also when nothing is done yet."""
    return "yes" if done == total else "dev", f"{done}/{total} {unit}"


def state_of(row, column=None, total=CHECKPOINTS):
    """(state, words) of one checklist row: how many of its checkpoints are done, or that it is not planned.

    The owner, 22 Dec 2026: "why is so many things written in dev, it should say 23/150 etc, an actual checkpoint",
    then "i dont like roadmap, let's put all in development and write 25/150" and "i dont like works today as well,
    i prefer 152/152". So a state is a count, never a word of its own.
    """
    if row["openrattle"] in ("Owner don't need it", "Others"):
        return "no", WORDS["no"]
    if row["openrattle"] != "No":
        return counted(total, total, "checkpoints")
    done, left = map(len, steps_of(row, column))
    return counted(done, done + left or total, "checkpoints")


def place_in_order(state, words):
    """Sorts what is done first, then what has begun, then what nobody has begun, then what is not planned."""
    return list(PARTS).index(state), words.startswith("0/")


def tally(states):
    """(state, words) for "N/M features" over the cells of one column; what a platform cannot have counts in none."""
    done, total = states.count("yes"), len([s for s in states if s not in ("na", "no")])
    if not total:
        return "na", WORDS["na"]
    return counted(done, total, "features")


def platform_rows(grid, rows):
    """The UI table: a (section, None) line, then (name, cells) for each feature; a cell is (state, issue, words).

    The first section, TOTALS, counts the others.

    A checklist row that no section names still shows, in the last section, so
    a pull request that adds a feature never has to touch the site.
    """
    left = {r["id"]: r for r in rows if r["area"] == grid["area"]}
    wrong = sorted({k for s in grid["sections"] for k in s} - {"title", "note", "sources"} - set(KINDS))
    if wrong:
        raise ValueError(f"{grid['id']}: unknown kinds {wrong}")
    out = []
    sections = [(s["title"], [(k, i) for k in s if k in KINDS for i in s[k]]) for s in grid["sections"]]
    named = [i for _, pairs in sections for _, i in pairs]
    unknown = sorted(set(named) - set(left)) + sorted({i for i in named if named.count(i) > 1})
    if unknown:
        raise ValueError(f"{grid['id']}: not in the checklist, or named twice: {unknown}")
    sections[-1][1].extend(("events", i) for i in left if i not in named)
    for title, pairs in sections:
        if pairs:
            out.append((title, None))
        # what is done first, then what is being built, then the rest
        for kind, rid in sorted(pairs, key=lambda p: place_in_order(*state_of(left[p[1]]))):
            row = left[rid]
            finished, issue = state_of(row)[0] == "yes", row.get("issue") or 0
            tested = {"Web": "web_test" in row, "macOS": "macos_test" in row}
            cells = []
            for place, (column, rule) in enumerate(zip(PLACES, KINDS[kind])):
                native = 0 if place < 2 else DESKTOP if place < 5 else MOBILE
                named = any(s.startswith(f"{column} - ") for s in row.get("done_steps", ()))
                if rule == "na":
                    state = "na", WORDS["na"]
                elif finished and tested.get(column):
                    state = counted(ON_A_PLATFORM, ON_A_PLATFORM, "checkpoints")
                elif finished and rule in ("next", "mac"):
                    state = "dev", CARRIED
                elif rule in ("own", "next") or named:
                    state = state_of(row, column, ON_A_PLATFORM if place else CHECKPOINTS)
                else:  # nothing that could carry it there yet
                    state = "dev", SHARED if finished else f"0/{ON_A_PLATFORM} checkpoints"
                cells.append((state[0], 0 if state[0] in ("na", "no", "yes") else native or issue or 56, state[1]))
            out.append((row["feature"], cells))
    topics = []
    for name, cells in out:
        if cells is None:
            topics.append((name, []))
        else:
            topics[-1][1].append([c[0] for c in cells])
    everything = [c for _, found in topics for c in found]
    totals = [(name, [(s, 0, w) for s, w in map(tally, map(list, zip(*found)))])
              for name, found in [("Everything", everything), *topics]]
    return [(TOTALS, None), *totals, *out]


def list_rows(grid, rows):
    """(feature, state, its words, proof or gap, its file, date, issue) for every row of one area."""
    out = []
    for r in rows:
        if r["area"] != grid["area"]:
            continue
        state, shown = state_of(r)
        if state == "yes":
            path = r.get("test_file") or next(iter(r.get("evidence") or []), "")
            words = r["test_name"] if r.get("test_name") else "Rattle's own test suite" if r.get("origin") == "upstream" else "see the code"
        elif r.get("done_steps"):  # what is left, by name
            words, path = "Left: " + "; ".join(r["open_steps"]), ""
        else:
            words, path = r.get("reason") or r.get("owner_decision") or "Not finished", ""
        out.append((r["feature"], state, shown, str(words), path, str(r.get("achieved_at") or ""), r.get("issue") or 0))
    return sorted(out, key=lambda line: place_in_order(line[1], line[2]))


def area_rows(grid, rows):
    """(name, issue, done, in development, all) for each area, the sum first; rows not wanted count in none."""
    out = []
    for line in grid["rows"]:
        states = [state_of(r)[0] for r in rows if r["area"] == line["area"]]
        if not states:
            raise ValueError(f"{grid['id']}: no checklist rows in area {line['area']!r}")
        counts = [states.count(s) for s in ("yes", "dev")]
        out.append((line["capability"], line["issue"], *counts, sum(counts)))
    return [("Everything", 0, *(sum(line[n] for line in out) for n in range(2, 5))), *out]


def prose(text):
    """Text for a line of Markdown, with nothing in it that GitHub would format."""
    return html.escape(text, quote=False).replace("*", "\\*").replace("_", "\\_")


def small(count):
    """A count for a drawing: ("2/3", "checkpoints"), the unit in small letters under it."""
    unit = next((u for u in UNITS if count.endswith(" " + u)), "")
    return (count.removesuffix(" " + unit), unit) if unit else (count, "")


def picture(files, name, title, heads, rows, widths=None, anchor="support", dense=False):
    """Draw one table into files and return the README's line for it: the drawing, linked to its text on the site."""
    path = f"{name}.svg"
    if path in files:
        raise ValueError(f"two tables are called {name}")
    files[path] = table_svg.draw(title, heads, rows, widths, dense)
    return f"[![{prose(f'Table: {title}; click for the text version.')}]({PICTURES}/{path})]({PAGE}#{anchor})"


def made_grid(data, grid, fmt, files):
    """One grid of a kind that is made from the checklist, as lines of HTML or Markdown."""
    legend, rows = data["legend"], data["checklist"]
    page = fmt == "html"

    def link(text, address):
        return f'<a href="{html.escape(address)}">{text}</a>' if page else text

    def words(text):
        return html.escape(text) if page else text  # table_svg escapes what it draws

    def sign(name):
        return f"{legend[name][0]} " if page else ""  # a drawing has its own dots

    def state(name, issue, text):
        text = sign(name) + text
        return link(text, f"{ISSUES}{issue}") if issue else text

    tags = []  # the last part of each table's name, else its number
    lines = []  # (heading, [(css class, content)]) or (heading, None) for a section
    if grid["kind"] == "platforms":
        for name, cells in platform_rows(grid, rows):
            if cells is None:
                tags.append(len(tags) or "all")
            lines.append((words(name), cells and [(f"s-{s}", state(s, i, w)) for s, i, w in cells]))
        first = "Feature"
    elif grid["kind"] == "list":
        last, found = None, list_rows(grid, rows)
        have = {line[1] for line in found}
        for s in ("yes", "dev"):
            if s not in have:
                found.append((EMPTY, s, "", "", "", "", 0))
        for name, s, shown, why, path, when, issue in sorted(found, key=lambda line: list(PARTS).index(line[1])):
            if s != last:
                lines.append((words(PARTS[s]), None))
                tags.append(s)  # a table is named after its state, not its place: list-cloud-dev
                last = s
            if name == EMPTY:
                lines.append((EMPTY, [("", "")] * 4))
                continue
            lines.append((words(name), [
                (f"s-{s}", state(s, 0, shown)), ("why", link(words(why), BLOB + path) if path else words(why)),
                ("when", when), ("when", link(f"#{issue}", f"{ISSUES}{issue}") if issue else "")]))
        first = "Feature"
    elif grid["kind"] == "areas":
        for name, issue, done, dev, total in area_rows(grid, rows):
            title = link(words(name), f"{ISSUES}{issue}") if issue else words(name)
            mark, count = counted(done, total, "features")
            lines.append((title, [(f"s-{mark}", sign(mark) + count), ("when", str(dev)), ("when", str(total))]))
        first = "Part"
    else:
        raise ValueError(f"{grid['id']}: unknown kind {grid['kind']!r}")
    columns = grid["columns"]
    parts = []  # one table for each part, never one long one (the owner, 22 Dec 2026)
    for name, cells in lines:
        if cells is None:
            parts.append((name, []))
        else:
            if not parts:
                parts.append(("", []))
            parts[-1][1].append((name, cells))
    tags = [f"{grid['id']}-{t}" for t in tags or range(1, len(parts) + 1)]
    notes = {}  # part -> what the systems' own documentation says, with links
    for s in grid.get("sections", ()):
        if s.get("note"):
            links = ", ".join(link(words(name), address) if page else f"[{prose(name)}]({address})" for name, address in s.get("sources", ()))
            notes[words(s["title"])] = (words if page else prose)(s["note"]) + (f" Sources: {links}." if links else "")
    # Every table stands open: the owner, 22 Dec 2026, "stop hiding table in click to open menu! ban it!"
    title = grid["title"]  # with no count in it: the README must not change when a row does
    if page:
        out = [f"<h3>{html.escape(title)}</h3>"]
        if len(parts) > 1:
            out.append('<p class="jump">' + " · ".join(
                f'<a href="#{tag}">{name}</a>' for tag, (name, _) in zip(tags, parts)) + "</p>")
        for tag, (part, part_lines) in zip(tags, parts):
            if part:
                out.append(f'<h4 id="{tag}">{part}</h4>')
            out.append(f'<div class="scroll"><table class="support by-{grid["kind"]}">')
            out.append(f'<thead><tr><th scope="col">{first}</th>' + "".join(f'<th scope="col">{html.escape(c)}</th>' for c in columns)
                       + "</tr></thead><tbody>")
            for name, cells in part_lines:
                out.append(f'<tr><th scope="row">{name}</th>' + "".join(f'<td class="{c}">{t}</td>' if c else f"<td>{t}</td>" for c, t in cells) + "</tr>")
            out.append("</tbody></table></div>")
            if part in notes:
                out.append(f'<p class="note">{notes[part]}</p>')
        return out
    out = ["", f"**{prose(title)}**"]
    for tag, (part, part_lines) in zip(tags, parts):
        if part:
            out += ["", f"**{prose(part)}**"]
        rows = [[("", name, ""), *((c[2:], *small(t)) if c.startswith("s-") else ("", t, "") for c, t in cells)] for name, cells in part_lines]
        out += ["", picture(files, tag, f"{grid['title']}, {part}" if part else grid["title"], [first, *columns], rows,
                            WIDTHS[grid["kind"]], tag if part else "support")]
        if part in notes:
            out += ["", notes[part]]
    return out


def progress(row, cell, rows, column=None):
    """The "N/M" a cell shows, from what its fourth element names.

    {"areas": [...]}: every checklist row of those areas; they count as done
    only where the cell's platform runs them (status yes), since a feature
    works on a platform only once Rattle does. {"rows": [ids]}: those
    checklist rows, and one row alone counts its checkpoints in this column.
    {"checks": [...]}: the CI checks run there, out of the
    grid row's "checks".
    """
    status, _, _, src = cell
    if "checks" in src:
        unknown = set(src["checks"]) - set(row["checks"])
        if unknown:
            raise ValueError(f"{row['capability']}: checks {sorted(unknown)} not in the row's list")
        return f"{len(src['checks'])}/{len(row['checks'])} checks"
    if "areas" in src:
        picked = [r for r in rows if r.get("area") in src["areas"]]
        done = done_of(picked) if status == "yes" else 0
    else:
        by_id = {r["id"]: r for r in rows}
        missing = [i for i in src["rows"] if i not in by_id]
        if missing:
            raise ValueError(f"{row['capability']}: no checklist rows {missing}")
        picked = [by_id[i] for i in src["rows"]]
        done = done_of(picked)
    if not picked:
        raise ValueError(f"{row['capability']}: no checklist rows for {src}")
    if len(picked) == 1 and "rows" in src:
        return state_of(picked[0], column)[1]  # one feature: its checkpoints
    return f"{done}/{len(picked)} features"


def colour(count):
    """The state a counted cell shows: all of it is green, anything less is in development.

    The owner, 22 Dec 2026: "why are issue with 5/5 still yellow, not green?,
    if something not done, should be 4/5 yellow?" So the count decides, never
    the state typed in site/support.json.
    """
    found = re.match(r"(\d+)/(\d+) ", count)
    if not found:  # one feature that is not planned
        return next(s for s, words in WORDS.items() if words == count)
    return "yes" if found[1] == found[2] else "dev"


def from_checklist(data, rows):
    """`data` with every cell's progress counted from the checklist `rows`.

    A ["checklist", AREA, issue] cell takes its status from its area too, and
    a ["no", note, issue] cell (not planned) shows no count.
    Every cell ends up [status, note, issue, progress].
    """
    grids = []
    for grid in data["grids"]:
        if "kind" in grid:  # made_grid() reads the checklist itself
            grids.append(grid)
            continue
        out_rows = []
        for row in grid["rows"]:
            cells = []
            for place, cell in enumerate(row["cells"]):
                status, note, issue = cell[:3]
                if status == "na":
                    cells.append([status, "", 0, NOT_APPLICABLE])
                elif status == "no":
                    # Never coming to that platform: no progress to count.
                    cells.append([status, note, issue, NOT_PLANNED])
                elif status == "checklist":
                    area = [r for r in rows if r.get("area") == note]
                    if not area:
                        raise ValueError(f"{grid['id']}: no checklist rows in area {note!r}")
                    status, count = counted(done_of(area), len(area), "features")
                    cells.append([status, "", issue, count])
                elif len(cell) == 4:
                    column = grid["columns"][place] if place < len(grid["columns"]) else None
                    count = progress(row, cell, rows, column)
                    cells.append([colour(count), note, issue, count])
                else:
                    raise ValueError(f"{grid['id']}: '{row['capability']}' has a cell with no progress source")
            out_rows.append({**row, "cells": cells})
        grids.append({**grid, "rows": out_rows})
    return {**data, "grids": grids, "checklist": rows}


def cell_words(cell):
    """The progress, then the note: "3/8 features, machine code"."""
    _, note, _, count = cell
    return f"{count}, {note}" if note else count


def cell_text(legend, cell):
    status, _, issue, _ = cell
    text = html.escape(f"{legend[status][0]} {cell_words(cell)}")
    return f'<a href="{ISSUES}{issue}">{text}</a>' if issue else text


def drawn_grid(files, grid):
    """A hand-made grid as one drawing: the site's table, its columns and rows where the site has them."""
    def cell(c):
        status, note, _, count = c
        count, unit = small(count)
        return (status, count, " · ".join(w for w in (unit, note) if w))

    cols, dense = grid["columns"], len(grid["columns"]) > DENSE
    widths = [107] + [(table_svg.WIDTH - 107) / len(cols)] * len(cols) if dense else None
    rows = [[("", row["capability"], ""), *map(cell, row["cells"])] for row in grid["rows"]]
    return picture(files, grid["id"], grid["title"], [grid.get("first", ""), *cols], rows, widths, dense=dense)


def legend_line(legend, fmt):
    parts = [f"{icon} {words}" for icon, words in legend.values()]
    text = " · ".join(parts)
    return f'<p class="legend">{html.escape(text)}</p>' if fmt == "html" else text


def render(data, fmt, files=None):
    """The block between the markers. For the README, the drawings it shows are put in files: path -> SVG."""
    legend, files = data["legend"], {} if files is None else files
    out = [START]
    if fmt == "md":
        out.append("")
    out.append(legend_line(legend, fmt))
    for grid in data["grids"]:
        if "kind" in grid:
            out += made_grid(data, grid, fmt, files)
            continue
        width = len(grid["columns"])
        for row in grid["rows"]:
            if len(row["cells"]) != width:
                raise ValueError(f"{grid['id']}: '{row['capability']}' has {len(row['cells'])} cells, not {width}")
            for status, *_ in row["cells"]:
                if status not in legend:
                    raise ValueError(f"{grid['id']}: unknown status {status!r}")
        links = grid.get("sources", ())
        if fmt == "html":
            note = "".join([f'<p class="note">{html.escape(grid["note"])}' if grid.get("note") else "", " Sources: " * bool(links),
                            ", ".join(f'<a href="{html.escape(a)}">{html.escape(n)}</a>' for n, a in links), "." * bool(links)])
            out.append(f"<h3>{html.escape(grid['title'])}</h3>")
            out.append('<div class="scroll"><table class="support">')
            heads = "".join(f'<th scope="col">{html.escape(c)}</th>' for c in grid["columns"])
            out.append(f"<thead><tr><th>{html.escape(grid.get('first', ''))}</th>{heads}</tr></thead><tbody>")
            for row in grid["rows"]:
                cells = "".join(
                    f'<td class="s-{c[0]}" data-label="{html.escape(col)}">{cell_text(legend, c)}</td>'
                    for col, c in zip(grid["columns"], row["cells"]))
                out.append(f'<tr><th scope="row">{html.escape(row["capability"])}</th>{cells}</tr>')
            out.append("</tbody></table></div>")
            if note:
                out.append(note + "</p>")
        else:
            out += ["", f"**{prose(grid['title'])}**", "", drawn_grid(files, grid)]
            if grid.get("note"):
                more = ", ".join(f"[{prose(n)}]({a})" for n, a in links)
                out += ["", prose(grid["note"]) + (f" Sources: {more}." if links else "")]
    if fmt == "md":
        out.append("")
    out.append(END)
    return "\n".join(out)


def original_rows(table, rows):
    """(area, finished in Anthropic's Rattle, finished here), as counts of every row on the list, the sum last.

    What upstream had is still here, so ours counts both origins.
    """
    areas = [line["area"] for line in table["rows"]]
    if sorted(areas) != sorted({r["area"] for r in rows}):
        raise ValueError(f"original: the areas are {sorted(areas)}, not each of the checklist's once")
    out = []
    for name, mine in [(line["name"], [line["area"]]) for line in table["rows"]] + [("Everything", areas)]:
        picked = [r for r in rows if r["area"] in mine]
        done = [r for r in picked if state_of(r)[0] == "yes"]
        theirs = sum(r["origin"] == "upstream" for r in done)
        out.append((name, *(f"{n}/{len(picked)} features" for n in (theirs, len(done)))))
    return out


def original(data, fmt, files=None):
    """The block that compares Anthropic's Rattle with this fork: text for the page, a drawing for the README."""
    table, files = data["original"], {} if files is None else files
    heads = ["Part", *table["columns"]]
    rows = [*original_rows(table, data["checklist"]), *table["facts"]]
    start, end = ORIGINAL
    if fmt == "md":
        drawn = [[("", name, ""), *(("", *small(words)) for words in cells)] for name, *cells in rows]
        return "\n".join([start, "", picture(files, "original", table["title"], heads, drawn, WIDTHS["original"], "original"),
                          "", prose(table["note"]), "", end])
    out = [start, '<div class="scroll"><table class="support by-original">',
           "<thead><tr>" + "".join(f'<th scope="col">{html.escape(h)}</th>' for h in heads) + "</tr></thead><tbody>"]
    for name, *cells in rows:
        out.append(f'<tr><th scope="row">{html.escape(name)}</th>' + "".join(f"<td>{html.escape(c)}</td>" for c in cells) + "</tr>")
    return "\n".join([*out, "</tbody></table></div>", f'<p class="note">{html.escape(table["note"])}</p>', end])


def splice(text, block, marks=(START, END)):
    a, b = text.index(marks[0]), text.index(marks[1]) + len(marks[1])
    return text[:a] + block + text[b:]


def build(root=ROOT):
    """The tables' data, counted from the checklist in root."""
    data = json.loads((root / DATA).read_text(encoding="utf-8"))
    checklist = (root / functionality_checklist.NAME).read_text(encoding="utf-8")
    return from_checklist(data, functionality_checklist.parse(checklist)[1])


def digest(block):
    return hashlib.sha256(block.encode()).hexdigest()[:16]


def boxed(block, marks, name, as_of):
    """A block of the site in a box that says which tables it holds: site/live-tables.js swaps in newer ones."""
    inside = block[len(marks[0]):-len(marks[1])].strip("\n")
    return f'{marks[0]}\n<div id="{name}" data-tables="{digest(block)}" data-as-of="{as_of}">\n{inside}\n</div>\n{marks[1]}'


def page_block(data, as_of):
    return boxed(render(data, "html"), (START, END), "tables", as_of)


class Tree(html.parser.HTMLParser):
    """HTML as nested lists: text, or [tag, {attribute: value}, [children]]. live-tables.js builds
    the page's tables from this with createElement, so no text from outside is ever read as HTML."""

    def __init__(self, text):
        super().__init__()
        self.nodes, self.open = [], []
        self.feed(text)
        self.close()
        if self.open:
            raise ValueError(f"not closed: {self.open[-1][0]}")

    def add(self, node):
        (self.open[-1][2] if self.open else self.nodes).append(node)

    def handle_starttag(self, tag, attrs):
        node = [tag, dict(attrs), []]
        self.add(node)
        self.open.append(node)

    def handle_endtag(self, tag):
        if not self.open or self.open.pop()[0] != tag:
            raise ValueError(f"</{tag}> closes nothing")

    def handle_data(self, text):
        if text.strip():  # the line ends between rows are not text
            self.add(text)


def publish(data, folder, as_of):
    """Write tables.json, original.json and every drawing into folder, and remove the drawings no table uses any more."""
    blocks, files = {"tables.json": render(data, "html"), "original.json": original(data, "html")}, {}
    render(data, "md", files)
    original(data, "md", files)
    for name, block in blocks.items():
        old, date = folder / name, as_of
        if old.exists():
            kept = json.loads(old.read_text(encoding="utf-8"))
            if kept.get("tables") == digest(block):
                date = kept["as_of"]  # the same tables keep their date, so there is nothing to commit
        doc = {"version": 1, "as_of": date, "tables": digest(block), "nodes": Tree(block).nodes}
        files[name] = json.dumps(doc, ensure_ascii=False, separators=(",", ":")) + "\n"
    folder.mkdir(parents=True, exist_ok=True)
    for path in folder.iterdir():
        if path.name not in files:
            path.unlink()
    for name, text in files.items():
        (folder / name).write_text(text, encoding="utf-8")


def main(argv):
    ask = argparse.ArgumentParser(description="the support tables of the README and the site")
    ask.add_argument("--check", action="store_true")
    ask.add_argument("--page", type=Path)
    ask.add_argument("--publish", type=Path)
    ask.add_argument("--as-of", default="")
    ask.add_argument("--source", type=Path, default=ROOT, help="a folder with the two data files, if not this checkout")
    args = ask.parse_args(argv)
    if (args.page or args.publish) and not STAMP.fullmatch(args.as_of):
        ask.error("--as-of must be a date like 2026-12-22T02:00:00Z")
    data = build(args.source)
    if args.publish:
        publish(data, args.publish / "tables", args.as_of)
        return 0
    path = args.page or ROOT / "README.md"
    old = path.read_text(encoding="utf-8")
    new = splice(old, page_block(data, args.as_of) if args.page else render(data, "md"))
    new = splice(new, boxed(original(data, "html"), ORIGINAL, "original-table", args.as_of) if args.page else original(data, "md"), ORIGINAL)
    if args.check:
        if new != old:
            print("::error file=README.md::the support tables differ from site/support.json; run .github/scripts/support_matrix.py")
        return int(new != old)
    if new != old:
        path.write_text(new, encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
