#!/usr/bin/env python3
"""The changes `main` has and no version yet, each in a file of its own beside this one, so two requests never meet.

    changes.py              prints the next version's part of CHANGELOG.md
    changes.py cut <x.y.z>  writes that part into CHANGELOG.md under its number and deletes the files
    changes.py check <rev>  exits 1 when CHANGELOG.md has a line under `Not released yet` that <rev> has not

A file is named `<what>.<section>.md`, its section one of `do`, `may` and `changed`, and holds list items as they stand
in CHANGELOG.md. A file of another name or shape is refused by each of the three.
"""

import argparse
import re
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
LOG = HERE.parent / "CHANGELOG.md"
OPEN = "## Not released yet"
SECTIONS = {"do": "**What you have to do**", "may": "**What you may add**", "changed": "**Changed**"}
NAME = re.compile(r"[a-z0-9-]+\.(do|may|changed)\.md")


class Refused(Exception):
    """A file or a changelog that does not read, or a line that stands in the wrong place."""


def files() -> dict[str, list[Path]]:
    """Each section's files, by name."""
    found: dict[str, list[Path]] = {section: [] for section in SECTIONS}
    for path in sorted(HERE.iterdir()):
        if path == Path(__file__).resolve() or path.name.startswith("."):
            continue
        named = NAME.fullmatch(path.name)
        if not named:
            raise Refused(f"changes/{path.name}: name it <what>.<section>.md, the section one of {', '.join(SECTIONS)}")
        if path.is_symlink() or not path.is_file():
            raise Refused(f"changes/{path.name}: it is no file of its own")
        lines = path.read_text().splitlines()
        if not lines or not lines[0].startswith("- ") or any(line and line[:2] not in ("- ", "  ") for line in lines):
            raise Refused(f"changes/{path.name}: write list items, `- ` before each and two spaces before what follows")
        found[named[1]].append(path)
    return found


def split(log: str) -> tuple[str, str, str]:
    """What stands before the open part of `log`, that part without its heading, and the versions after it."""
    lines = log.splitlines(keepends=True)
    heads = [at for at, line in enumerate(lines) if line.startswith("## ")]
    if not heads:
        raise Refused("CHANGELOG.md has no version")
    first = heads[0]
    if lines[first].rstrip() != OPEN:
        return "".join(lines[:first]), "", "".join(lines[first:])
    after = heads[1] if len(heads) > 1 else len(lines)
    return "".join(lines[:first]), "".join(lines[first + 1 : after]), "".join(lines[after:])


def part(written: str, found: dict[str, list[Path]]) -> str:
    """The next version's part: what is `written` in the open one, and each file's items at the end of its section."""
    titles = "|".join(map(re.escape, SECTIONS.values()))
    pieces = re.split(rf"^({titles})$", written, flags=re.MULTILINE)
    if re.search(r"^- ", pieces[0], flags=re.MULTILINE):
        raise Refused("CHANGELOG.md: an item stands above the first section of the open part")
    twice = [title for title in SECTIONS.values() if pieces[1::2].count(title) > 1]
    if twice:
        raise Refused(f"CHANGELOG.md: the open part has {twice[0]} twice: join the two")
    old = dict(zip(pieces[1::2], pieces[2::2]))
    texts = {
        title: "\n".join(text.strip("\n") for text in [old.get(title, ""), *map(Path.read_text, found[section])] if text)
        for section, title in SECTIONS.items()
    }
    return "\n\n".join(f"{title}\n\n{text}" for title, text in texts.items() if text) + "\n"


def main() -> None:
    parser = argparse.ArgumentParser(description="The changes no version has yet.")
    commands = parser.add_subparsers(dest="command")
    commands.add_parser("cut").add_argument("version")
    commands.add_parser("check").add_argument("rev")
    args = parser.parse_args()
    found = files()
    before, written, versions = split(LOG.read_text())
    if args.command == "check":
        shown = subprocess.run(
            ["git", "show", f"{args.rev}:CHANGELOG.md"], cwd=HERE, check=True, capture_output=True, text=True
        )
        old = split(shown.stdout)[1].splitlines()
        added = [line for line in written.splitlines() if line and line not in old]
        if added:
            raise Refused(f"CHANGELOG.md: give this a file in changes/ (see changes.py): {added[0][:100]}")
    elif args.command == "cut":
        if not re.fullmatch(r"\d+\.\d+\.\d+", args.version):
            raise Refused(f"no version: {args.version}")
        if f"## {args.version}" in versions.splitlines():
            raise Refused(f"CHANGELOG.md has a part {args.version} already")
        if not part(written, found).strip():
            raise Refused("nothing has changed since the last version")
        LOG.write_text(f"{before}## {args.version}\n\n{part(written, found)}\n{versions}")
        for path in sum(found.values(), []):
            path.unlink()
    else:
        print(part(written, found), end="")


if __name__ == "__main__":
    try:
        main()
    except Refused as error:
        sys.exit(str(error))
