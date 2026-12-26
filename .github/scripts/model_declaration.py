#!/usr/bin/env python3
"""Fail a PR whose AI disclosure does not name both the harness and the exact model.

"Antigravity", "Claude", "Cursor" or "an LLM" says too little: the same tool
runs many models, and a model name with no version says nothing about which.
A declaration is `Harness (model-with-version)`, for example
`Claude Code (claude-opus-5-5)` or `Antigravity (gemini-4-neon)`.

It judges two things:
  - The PR description: when the "An LLM helped" box is ticked, the Model(s)
    text on that line must hold at least one declaration, and only declarations.
  - Each commit of the PR made on or after CUTOFF: every `Assisted-by:` trailer
    is a declaration, and a commit with a `Co-authored-by:` from an AI address
    also carries an `Assisted-by:` declaration. A commit with an AI trailer needs
    the box ticked in the PR.

Usage: model_declaration.py BASE_REV HEAD_REV   (PR body in $PR_BODY)
"""
import os
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
# Commits before the rule landed keep their trailers; no one rewrites history for it.
CUTOFF = "2026-12-22"
DECL = re.compile(r"^(?P<harness>[A-Za-z][\w .+/-]*?)\s*\((?P<model>[^()]+)\)$")
VAGUE = {"auto", "latest", "default", "unknown", "any", "best", "max", "fast", "thinking", "pro", "mini"}
# Addresses AI tools sign co-authored commits with.
AI_MAIL = re.compile(r"<[^>]*(anthropic\.com|openai\.com|cursor\.(com|sh)|copilot|codeium|windsurf|"
                     r"antigravity|gemini|google-labs|devin|aider|cognition)[^>]*>", re.I)
EXAMPLE = "Claude Code (claude-opus-5-5) or Antigravity (gemini-4-neon)"


def declaration_problem(text):
    """None if text is one `Harness (model-with-version)` declaration, else why not."""
    text = text.strip().rstrip(".;,")
    m = DECL.match(text)
    if not m:
        return f"'{text}' is not `Harness (model)`, e.g. {EXAMPLE}"
    harness, model = m.group("harness").strip(), m.group("model").strip()
    words = set(re.split(r"[\s._-]+", model.lower()))
    if not re.search(r"[a-z]", model, re.I) or not re.search(r"\d", model):
        return f"'{text}': the model '{model}' has no version; name the exact model, e.g. {EXAMPLE}"
    if words <= VAGUE | {""} or re.fullmatch(r"[\d.\s-]+", model):
        return f"'{text}': '{model}' is not a model"
    if harness.lower() == model.lower():
        return f"'{text}': name the harness (the tool) and the model apart, e.g. {EXAMPLE}"
    return None


def split_declarations(text):
    """The comma, 'and' or '+' separated parts of a Model(s) field."""
    return [p for p in re.split(r"\s*(?:,|;|\band\b|\s\+\s)\s*(?![^()]*\))", text) if p.strip()]


def body_problems(body):
    body = re.sub(r"<!--.*?-->", "", body or "", flags=re.S)
    m = re.search(r"^\s*[-*]\s*\[[xX]\]\s*An LLM helped\.\s*Model\(s\):(.*)$", body, flags=re.M)
    if not m:
        return None  # The box is not ticked.
    field = re.split(r"\band what it did\b", m.group(1), maxsplit=1, flags=re.I)[0].strip()
    if not field:
        return [f"the PR ticks 'An LLM helped' but names no model: write Harness (model), e.g. {EXAMPLE}"]
    return [f"PR description: {p}" for d in split_declarations(field) if (p := declaration_problem(d))]


def trailers(message, key):
    return [v.strip() for v in re.findall(rf"^{key}:\s*(.+)$", message, flags=re.M | re.I)]


def commit_problems(sha, date, message):
    out = []
    assisted = trailers(message, "Assisted-by")
    for value in assisted:
        if (p := declaration_problem(value)):
            out.append(f"commit {sha[:10]} Assisted-by: {p}")
    ai = [v for v in trailers(message, "Co-authored-by") if AI_MAIL.search(v)]
    if ai and not assisted:
        out.append(f"commit {sha[:10]} is co-authored by {ai[0]} but has no `Assisted-by: Harness (model)` "
                   f"trailer, e.g. Assisted-by: {EXAMPLE.split(' or ')[0]}")
    return out, bool(assisted or ai)


def commits(base, head, cwd=ROOT):
    # Merge commits too: an AI trailer written only while merging is still a disclosure.
    log = subprocess.run(["git", "log", "--format=%H%x00%cs%x00%B%x01", f"{base}..{head}"],
                         cwd=cwd, check=True, capture_output=True, text=True).stdout
    for record in log.split("\x01"):
        if record.strip():
            sha, date, message = record.strip("\n").split("\x00", 2)
            yield sha, date, message


def problems(body, log):
    out, used_ai = [], False
    for sha, date, message in log:
        if date < CUTOFF:
            continue
        found, ai = commit_problems(sha, date, message)
        out += found
        used_ai |= ai
    declared = body_problems(body)
    if declared is None and used_ai:
        out.append("commits carry an AI trailer, but the PR does not tick 'An LLM helped' with Harness (model)")
    return out + (declared or [])


def main(argv):
    if len(argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    bad = problems(os.environ.get("PR_BODY", ""), commits(argv[0], argv[1]))
    for msg in bad:
        print(f"::error::{msg}")
    if not bad:
        print("model-declaration: every AI disclosure names the harness and the exact model")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
