#!/usr/bin/env python3
"""Gives `co` its next number: opens the request that changes it, whose merge has `release.yml` publish the version.

    python3 -I changes/number.py due    prints the number that is due, or why none is on standard error
    python3 -I changes/number.py        opens the draft and prints its link
    git fetch origin <its branch> && git switch <its branch>
    co pr link <task> <its link>        links it to the task that it is for, from its branch
    gh pr ready <its link>              has it tested and reviewed

It tells the notes of the newest state of `main` whose release is no pre-release, for a state loses that mark once it
served and passed its look. The branch begins at the tip of `main`. A note that was added or changed since that state
stays there for the next number. A note that ends with `.do.md` grows the middle number, any other the last one. It
opens nothing and says why while the last number is on its way or a number's request is open, and where that state has
no note. It needs `gh`, and git with a name to sign off with. Where the request is refused, call it again: the branch
waits for it. Where the request conflicts with `main`, one of its notes was changed after the cut: close it, delete its
branch and call this again.
"""

import json
import re
import subprocess
import sys
import tempfile
import tomllib
from dataclasses import dataclass, replace
from pathlib import Path

HERE = Path(__file__).resolve().parent
MANIFEST = "crates/co-cli/Cargo.toml"
LOCKED = "Cargo.lock"
# How the branch of a number begins.
BRANCH = "version-"
# How the line of a number's commit begins that names the state whose notes it tells.
SOURCE = "Notes-of: "
STATE = re.compile(r"main-([0-9a-f]{8})")


class NotDue(Exception):
    """Why no number is due."""


class Failed(Exception):
    """What went wrong on the way to a number."""


def ran(*command: str, at: Path | None = None) -> str:
    """What `command` prints, in the checkout `at` or in this one."""
    done = subprocess.run(command, cwd=at or HERE.parent, capture_output=True, text=True)
    if done.returncode:
        raise Failed(f"`{' '.join(command[:3])}` failed: {done.stderr.strip()}")
    return done.stdout


@dataclass(frozen=True)
class Number:
    """A number to cut, with the notes of the state of `main` at `commit`."""

    last: str
    next: str
    commit: str
    # The tip of `main`, and its notes that are not as they were at `commit`.
    main: str
    later: tuple[str, ...]

    @property
    def branch(self) -> str:
        return f"{BRANCH}{self.next}"

    @property
    def title(self) -> str:
        """`release.yml` and `ci.yml` know the commit of a number by this beginning."""
        return f"chore: version {self.next}"

    @property
    def source(self) -> str:
        """The line of its commit that names the state, for a later call."""
        return f"{SOURCE}{self.commit}"

    @property
    def body(self) -> str:
        return f"""\
Whoever takes `co` from its releases gets what `main` has got since {self.last}.

**Changes**
- `co` is {self.next}.
- `CHANGELOG.md` has the part `{self.next}`, written by `changes/changes.py cut {self.next}` from `main` at \
{self.commit[:8]}, which also deletes the notes in `changes/`.

**What the merge starts:** `release.yml` tests and builds the merged commit and publishes it.

**Verified**
- `main` at {self.commit[:8]} served and passed its look.

**Not verified**
- What `main` got after {self.commit[:8]}. The release holds that too, and the notes that were added or changed since \
stay in `changes/` for the next number.
"""

    def moved(self, text: str, before: str) -> str:
        """`text` with the number moved: `before`, which stands in it once, holds the old one."""
        old = f'{before}version = "{self.last}"\n'
        if text.count(old) != 1:
            raise Failed(f"{old!r} stands {text.count(old)} times, not once")
        return text.replace(old, f'{before}version = "{self.next}"\n')


def number_at(rev: str) -> str:
    """The number that `rev` holds."""
    return tomllib.loads(ran("git", "show", f"{rev}:{MANIFEST}"))["package"]["version"]


def served() -> str:
    """The commit of the newest state of `main` that served."""
    releases = json.loads(ran("gh", "release", "list", "--limit", "100", "--json", "tagName,isPrerelease,isDraft"))
    for release in releases:
        named = STATE.fullmatch(release["tagName"])
        if named and not release["isPrerelease"] and not release["isDraft"]:
            return ran("git", "rev-parse", "--verify", f"{named[1]}^{{commit}}").strip()
    raise NotDue("no state of main has served")


def due() -> Number:
    """The number that is due."""
    # Of any number: the next one changes with the notes, and two requests would change the same lines.
    asked = ("--limit", "1000", "--json", "url,headRefName,isCrossRepository")
    for request in json.loads(ran("gh", "pr", "list", *asked)):
        if request["headRefName"].startswith(BRANCH) and not request["isCrossRepository"]:
            raise NotDue(f"{request['url']} is open")
    ran("git", "fetch", "--quiet", "--tags", "--force", "origin", "main")
    main = ran("git", "rev-parse", "FETCH_HEAD").strip()
    commit = served()
    ran("git", "merge-base", "--is-ancestor", commit, main)
    last = number_at(commit)
    if number_at(main) != last:
        raise NotDue(f"{number_at(main)} is on its way: no state of main that holds it has served")
    if not ran("git", "tag", "--list", last).strip():
        raise NotDue(f"{last} is not published yet")
    since = ("--name-only", "--no-renames", "--diff-filter=d", commit, main)
    later = ran("git", "diff", *since, "--", "changes/*.md").split()
    held = ran("git", "ls-tree", "--name-only", main, "changes/").split()
    notes = [name for name in held if name.endswith(".md") and name not in later]
    if not notes:
        raise NotDue(f"main at {commit[:8]} has no note that stands unchanged")
    first, middle, end = map(int, last.split("."))
    asks = any(note.endswith(".do.md") for note in notes)
    following = f"{first}.{middle + 1}.0" if asks else f"{first}.{middle}.{end + 1}"
    return Number(last, following, commit, main, tuple(later))


def cut(number: Number, at: Path) -> None:
    """Commits `number` in the checkout `at`."""
    for note in number.later:
        (at / note).unlink()
    ran(sys.executable, "-I", "changes/changes.py", "cut", number.next, at=at)
    if number.later:
        ran("git", "checkout", "--quiet", "--", *number.later, at=at)
    for file, before in ((MANIFEST, "\n"), (LOCKED, '\nname = "co-cli"\n')):
        path = at / file
        path.write_text(number.moved(path.read_text(), before))
    ran("git", "add", "--", "CHANGELOG.md", LOCKED, MANIFEST, "changes", at=at)
    ran("git", "commit", "--quiet", "--signoff", "-m", number.title, "-m", number.source, at=at)


def pushed(number: Number) -> Number:
    """Cuts `number` and pushes its branch. One that is there already, whose request was refused, stays as it is."""
    ref = f"refs/heads/{number.branch}"
    if ran("git", "ls-remote", "origin", ref):
        ran("git", "fetch", "--quiet", "origin", ref)
        said = ran("git", "log", "-1", "--format=%B", "FETCH_HEAD").splitlines()
        sources = [line.removeprefix(SOURCE) for line in said if line.startswith(SOURCE)]
        if len(sources) != 1:
            raise Failed(f"the branch {number.branch} names no state: delete it and call this again")
        return replace(number, commit=sources[0])
    with tempfile.TemporaryDirectory() as folder:
        at = Path(folder) / "co"
        ran("git", "worktree", "add", "--quiet", "--detach", str(at), number.main)
        try:
            cut(number, at)
            ran("git", "push", "--quiet", "origin", f"HEAD:{ref}", at=at)
        finally:
            ran("git", "worktree", "remove", "--force", str(at))
    return number


def main(asked: list[str]) -> None:
    if asked not in ([], ["due"]):
        raise Failed("changes/number.py [due]")
    try:
        number = due()
    except NotDue as why:
        print(why, file=sys.stderr)
        return
    if asked:
        print(f"co {number.next} is due, from main at {number.commit[:8]}")
        return
    number = pushed(number)
    opened = ran("gh", "pr", "create", "--draft", "--base", "main", "--head", number.branch, "--title", number.title,
                 "--body", number.body)
    print(opened.strip())


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
    except Failed as why:
        sys.exit(str(why))
