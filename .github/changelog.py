"""Decides the next version and writes its part of CHANGELOG.md, whose top version is the one
every build uses.

A version at the top that has no tag yet was written by hand and is released as it is. Otherwise
the commits since the last release become the next version: something added raises the middle
number, anything else the last one. Commits of the types docs, site, ci, test, chore, build and
style don't count.

  python .github/changelog.py          updates CHANGELOG.md, writes notes.md, tells the workflow
  python .github/changelog.py --test   checks the rules below
"""

import datetime
import os
import re
import subprocess
import sys

FILE = "CHANGELOG.md"
SECTION = re.compile(r"^## \[(\d+)\.(\d+)\.(\d+)\].*$", re.M)
TYPED = re.compile(r"^(\w+)(?:\([^)]*\))?(!)?:\s+(.+)$")
SILENT = {"docs", "site", "ci", "test", "tests", "chore", "build", "style"}
GROUPS = {"feat": "Added", "fix": "Fixed", "add": "Added", "remove": "Removed", "delete": "Removed"}


def sort(subject):
    """(group, text, breaking) for one commit, or None if users won't notice it."""
    typed = TYPED.match(subject)
    kind = typed[1].lower() if typed else ""
    if kind in SILENT:
        return None
    if kind in {"feat", "fix", "perf", "refactor", "revert"}:
        text, breaking = typed[3], bool(typed[2])
    else:  # a plain sentence, such as "Add a timer"
        kind, text, breaking = re.split(r"\W", subject.lower(), maxsplit=1)[0], subject, False
        kind = re.sub(r"(ed|es|s)$", "", kind) if kind not in GROUPS else kind
        kind = {"remov": "remove", "delet": "delete"}.get(kind, kind)
    return GROUPS.get(kind, "Changed"), text[0].upper() + text[1:], breaking


def raised(version, changes):
    major, minor, patch = version
    if any(c[2] for c in changes) and major:
        return major + 1, 0, 0
    if any(c[2] or c[0] == "Added" for c in changes):
        return major, minor + 1, 0
    return major, minor, patch + 1


def section(version, date, changes):
    text = f"## [{'.'.join(map(str, version))}] - {date}\n"
    for group in ("Added", "Changed", "Fixed", "Removed"):
        lines = [f"- {'**Breaking:** ' if b else ''}{t}" for g, t, b in changes if g == group]
        if lines:
            text += f"\n### {group}\n\n" + "\n".join(lines) + "\n"
    return text


def git(*args):
    return subprocess.run(["git", *args], check=True, capture_output=True, encoding="utf-8").stdout


def main():
    text = open(FILE, encoding="utf-8").read()
    top = SECTION.search(text)
    version = tuple(map(int, top.groups()))
    tags = [tuple(map(int, t[1:].split("."))) for t in git("tag").split() if re.fullmatch(r"v\d+\.\d+\.\d+", t)]
    release = True
    if version in tags:
        last = max(tags)
        log = git("log", "--no-merges", "--reverse", "--format=%s", f"v{'.'.join(map(str, last))}..HEAD")
        changes = [c for c in map(sort, filter(None, log.splitlines())) if c]
        release = bool(changes)
        if release:
            version = raised(last, changes)
            today = datetime.datetime.now(datetime.timezone.utc).date()
            text = text[: top.start()] + section(version, today, changes) + "\n" + text[top.start() :]
            open(FILE, "w", encoding="utf-8", newline="\n").write(text)
    parts = list(SECTION.finditer(text))
    end = parts[1].start() if len(parts) > 1 else len(text)
    open("notes.md", "w", encoding="utf-8", newline="\n").write(text[parts[0].end() : end].strip() + "\n")
    result = f"version={'.'.join(map(str, version))}\nrelease={'true' if release else 'false'}\n"
    print(result, end="")
    if "GITHUB_OUTPUT" in os.environ:
        open(os.environ["GITHUB_OUTPUT"], "a").write(result)


def test():
    assert sort("feat(obs): add a timer") == ("Added", "Add a timer", False)
    assert sort("Add a timer: it counts") == ("Added", "Add a timer: it counts", False)
    assert sort("Fixes the light") == ("Fixed", "Fixes the light", False)
    assert sort("Removed HEVC") == ("Removed", "Removed HEVC", False)
    assert sort("better colours") == ("Changed", "Better colours", False)
    assert sort("docs: explain") is None
    assert sort("site: add a guide") is None
    fix, add, big = sort("fix: a"), sort("feat: b"), sort("fix!: c")
    assert raised((0, 5, 2), [fix]) == (0, 5, 3)
    assert raised((0, 5, 2), [fix, add]) == (0, 6, 0)
    assert raised((0, 5, 2), [big]) == (0, 6, 0)
    assert raised((1, 5, 2), [big]) == (2, 0, 0)
    text = section((0, 6, 0), "2027-01-01", [fix, add])
    assert text == "## [0.6.0] - 2027-01-01\n\n### Added\n\n- B\n\n### Fixed\n\n- A\n"
    assert SECTION.match(text)


test() if "--test" in sys.argv else main()
