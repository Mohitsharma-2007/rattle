# Copyright 2026 Anthropic PBC
# SPDX-License-Identifier: Apache-2.0

"""antt's reserved words and lexical patterns, for programs that read antt's text without running antt.

The words are in words/words.json, which the test in crates/antt-elab/src/tests/words.rs writes from the lexer.
The patterns below are written by hand. --check tests them against the samples in words.json, each a text with the lexer's reading of it.

    python3 tools/words/words.py --write    rewrite the TextMate grammar, editors/antt.tmLanguage.json
    python3 tools/words/words.py --check    fail if it is out of date, or if it reads a sample differently from the lexer (devloop.sh runs this)
"""

import json
import re
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent / "words"
TABLE = json.loads((HERE / "words.json").read_text(encoding="utf-8"))

RESERVED = frozenset(TABLE["keywords"] + TABLE["sorts"] + TABLE["signs"])
DELIMITERS = TABLE["delimiters"]
# The words that may stand in front of a declaration, in their order. Those that are not reserved are names elsewhere: 'instance : T' declares one.
MARKS = tuple(TABLE["marks"])
MARKS_OF_A_USE_LINE = tuple(TABLE["marks_of_a_use_line"])


def neither_space_nor(delimiters):
    return "[^\\s" + re.sub(r"[\\\[\]^-]", r"\\\g<0>", delimiters) + "]"


def but(*left_out):
    return "".join(c for c in DELIMITERS if c not in left_out)


def one_of(words):
    return "(?:" + "|".join(re.escape(word) for word in words) + ")"


# the delimiters that are a token each
ALONE = but(".", '"', "«", "»")

# Pattern strings, in the syntax that both Python's re and VS Code's Oniguruma accept.
NAME_CHAR = neither_space_nor(DELIMITERS)
# matches where a word begins, but not just after a dot
NOT_BEFORE_WORD = neither_space_nor(but('.', '«'))
BEGINS = f"(?<!{NOT_BEFORE_WORD})"
# matches where a word ends, unless a dot joins it to a next segment
ENDS = f"(?!{NAME_CHAR}|\\.{neither_space_nor(but('«'))})"
PATTERN = "pattern(?=\\s+(?:unfoldable\\s+)?abbrev\\s)"
OTHER_MARK = one_of(w for w in MARKS if w != "pattern")
ANY_MARKS = f"(?:(?:{PATTERN}|{OTHER_MARK}(?!\\s*[:{{]))\\s+)*"
# the head of a block whose declarations share parameters
SECTION = f"mod(?:ule)?\\s+_{ENDS}"
OPENERS, CLOSERS = ("(", "{", "⦃", "["), (")", "}", "⦄", "]")

LINE_COMMENT = re.compile(f"(?<!{neither_space_nor(but('«'))})--.*")
TEXT = re.compile(r'"(?:[^"\\\n]|\\.)*"')
BYTE = re.compile(
    BEGINS
    + r"""b'(?:\\x[0-9a-fA-F]{2}|\\[\\"'nrt0]|[ -&(-\[\]-~])'"""
    + f"(?!{NAME_CHAR})"
)


def after(word):
    """Match spaces after a whole word. Both lookbehinds have fixed width."""
    return f"(?<!{NOT_BEFORE_WORD}{word})(?<={word})\\s+"


def leading_marks(words):
    """How many marks the list 'words', a declaration's first words, begins with. A word before ':' or '{' is a name, and so is 'pattern' where no 'abbrev' follows."""
    n = 0
    while (
        n + 1 < len(words)
        and words[n] in MARKS
        and words[n + 1] not in (":", "{")
        and (words[n] != "pattern" or "abbrev" in words[n + 1 : n + 3])
    ):
        n += 1
    return n


def use_of_a_from_line(words):
    """Where the 'use' stands in 'words', the tokens of an item behind its marks, if they are a line 'from a.b use c'. Else None: 'from' is a name there."""
    depth = 0
    for n, word in enumerate(words if words[:1] == ["from"] else []):
        if depth == 0 and word in ("use", ":", "=", ";", *CLOSERS):
            return n if word == "use" else None
        depth += (word in OPENERS) - (word in CLOSERS)
    return None


GRAMMAR = HERE.parent.parent / "editors/antt.tmLanguage.json"
SCOPES = {
    "comment": "comment.line.double-dash.antt",
    "text": "string.quoted.double.antt",
    "numeral": "constant.numeric.antt",
    "keyword": "keyword.control.antt",
    "sort": "constant.language.antt",
    "sign": "keyword.operator.antt",
    "hole": "invalid.hole.antt",
    "escape": "variable.other.escaped.antt",
    "declared": "entity.name.function.antt",
    "operator": "keyword.operator.antt",
    "type": "entity.name.type.antt",
}
# Kinds that color names, which the lexer's samples do not list.
NAMES = ("escape", "declared", "operator", "type")


def rules():
    """What an editor colors: each kind of word with its pattern. Of two that match at one place the first wins.
    Where a pattern has a group, the group alone is colored."""
    digits = lambda d: f"[{d}]+(?:_[{d}]+)*"
    numeral = f"(?:0x{digits('0-9a-fA-F')}|0o{digits('0-7')}|0b{digits('01')}|{digits('0-9')})"
    name = neither_space_nor(but("«", "»")) + "+"
    its_colon = f"\\s*(?:\\{{[^{{}}]*\\}}\\s*)?:{ENDS}"
    signature = name + its_colon
    a_token = f"--|[0-9?]|{BYTE.pattern}|{one_of(sorted(RESERVED))}{ENDS}"
    declared = f"(?!{a_token})({NAME_CHAR}+){ENDS}(?={its_colon})"
    no_letter = f"(?:(?!!\\}})[^\\w'{NAME_CHAR[2:]})"
    after_a_mark = "(?:" + "|".join(f"(?<={w} )" for w in MARKS) + ")"
    marks = f"(?:{one_of(w for w in MARKS if w in RESERVED)}|{PATTERN})"
    # (the 'use' of an 'open' further on the line is that one's)
    a_use_follows = f'(?=\\s(?:(?!\\s--|\\sopen\\s|").)*\\suse{ENDS})'
    return [
        ("escape", f"«{NAME_CHAR}+»"),
        ("comment", LINE_COMMENT.pattern),
        ("numeral", BYTE.pattern),
        ("text", TEXT.pattern),
        ("keyword", BEGINS + one_of(TABLE["keywords"]) + ENDS),
        ("keyword", BEGINS + "package(?=\\.)"),
        ("keyword", BEGINS + PATTERN),
        ("keyword", f"^\\s*(instance)(?=\\s+(?:{marks}\\s|{signature}))"),
        ("keyword", f"{after('let')}(instance)(?=\\s)(?!\\s*[:=]{ENDS})"),
        # (a guess: under a signature of that name it begins a clause)
        (
            "keyword",
            f"(?:^\\s*|{after('pub')})(instances)(?=\\s+{NAME_CHAR}+\\s+=\\s)",
        ),
        ("keyword", f"(?:^|(?<=\\{{))\\s*(from){a_use_follows}"),
        ("keyword", f"{after_a_mark}from{a_use_follows}"),
        ("sort", BEGINS + one_of(TABLE["sorts"]) + ENDS),
        ("sign", BEGINS + one_of(w for w in TABLE["signs"] if w not in "[]") + ENDS),
        ("numeral", BEGINS + numeral + ENDS),
        ("hole", BEGINS + f"\\?{NAME_CHAR}*"),
        # (a name that ends in ! before a brace, {x = n!}, is left as it is, and so is a !} set tight)
        ("hole", "(?<!\\.)\\{!|(?<![^\\s)}!])!\\}"),
        # Guesses from the spelling and the place, since only the scope checker knows what a name is.
        ("declared", "^\\s*" + declared),
        ("declared", after_a_mark + declared),
        ("operator", f"{BEGINS}(?!{a_token}){no_letter}+{ENDS}"),
        ("type", f"(?<!{neither_space_nor(but('«'))})[A-Zℕℤℚℝ]{NAME_CHAR}*"),
    ]


def colored(line):
    """What the rules color in a line that holds no block comment, as the editor applies them: rows [kind, text], names left out."""
    found, at = [], 0
    while matches := [
        (m.start(), k, kind, m)
        for k, (kind, pattern) in enumerate(rules())
        if (m := re.compile(pattern).search(line, at))
    ]:
        _, _, kind, m = min(matches)
        found.append([kind, m[m.lastindex or 0]])
        at = m.end()
    return [row for row in found if row[0] not in NAMES]


def grammar():
    """The text that GRAMMAR should have."""
    block = {"include": "#block-comment"}

    def rule(kind, pattern):
        scope = {"name": SCOPES[kind]}
        if re.compile(pattern).groups:
            scope = {"captures": {"1": scope}}
        return {**scope, "match": pattern}

    whole = {
        "$schema": "https://raw.githubusercontent.com/martinring/tmlanguage/master/tmlanguage.json",
        "comment": "Generated by tools/words/words.py --write. Edit tools/antt_words.py, not this file.",
        "name": "antt",
        "scopeName": "source.antt",
        "patterns": [block] + [rule(*row) for row in rules()],
        "repository": {
            "block-comment": {
                "name": "comment.block.antt",
                "begin": "\\{-",
                "end": "-\\}",
                "patterns": [block],
            }
        },
    }
    return json.dumps(whole, ensure_ascii=False, indent=2) + "\n"


def main(args):
    if args == ["--write"]:
        GRAMMAR.write_text(grammar(), encoding="utf-8")
        return 0
    if args != ["--check"]:
        print(__doc__, file=sys.stderr)
        return 2
    wrong = [
        f"the lexer reads {text!r} as {read}, but tools/antt_words.py reads it as {colored(text)}: fix the patterns there"
        for text, read in TABLE["samples"]
        if colored(text) != read
    ]
    if GRAMMAR.read_text(encoding="utf-8") != grammar():
        wrong.append(
            f"{GRAMMAR} is out of date: run python3 tools/words/words.py --write"
        )
    print("\n".join(wrong) or f"words: ok, {len(TABLE['samples'])} samples")
    return 1 if wrong else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
