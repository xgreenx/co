#!/usr/bin/env python3
"""Gives `co` its next number: opens the request that changes it, whose merge has `release.yml` publish the version.

    python3 -I changes/number.py due    prints the number that is due, or why none is on standard error
    python3 -I changes/number.py        opens the draft and prints its link
    git fetch origin <its branch> && git switch <its branch>
    co pr link <task> <its link>        links it to the task that it is for, from its branch
    gh pr ready <its link>              has it tested and reviewed

A number is due where the newest state of `main` whose release is no pre-release has a note, for a state loses that mark
once it served and passed its look. The number begins at the tip of `main` and tells every note there, since the release
is built from the merged commit; the request says which commit served. A note that ends with `.do.md` grows the middle
number, any other the last one. It opens nothing and says why while the last number is on its way or a number's request
is open. It needs `gh`, and git with a name to sign off with. Where the request is refused, call it again: the branch
waits for it. Where the request conflicts with `main`, or a `.do.md` came to `main` after the cut, close it, delete its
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
# How the line of a number's commit begins that names the newest state that had served.
SERVED = "Served: "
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
    """A number to cut from `main` at `commit`, whose newest state that served is `served`."""

    last: str
    next: str
    commit: str
    served: str

    @property
    def branch(self) -> str:
        return f"{BRANCH}{self.next}"

    @property
    def title(self) -> str:
        """`release.yml` and `ci.yml` know the commit of a number by this beginning."""
        return f"chore: version {self.next}"

    @property
    def source(self) -> str:
        """The line of its commit that names the state that served, for a later call."""
        return f"{SERVED}{self.served}"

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
- `main` at {self.served[:8]} served and passed its look.

**Not verified**
- What `main` got after {self.served[:8]}. The release holds that too, and `CHANGELOG.md` tells it up to \
{self.commit[:8]}. Did a `.do.md` come to `main` since? Then close this and cut the number again, or no \
version tells that step before the update.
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


def notes(rev: str) -> list[str]:
    """The notes that `rev` holds."""
    return [name for name in ran("git", "ls-tree", "--name-only", rev, "changes/").split() if name.endswith(".md")]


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
    if not notes(commit):
        raise NotDue(f"main at {commit[:8]} has no note")
    told = notes(main)
    if not told:
        raise NotDue("main has no note left")
    first, middle, end = map(int, last.split("."))
    asks = any(note.endswith(".do.md") for note in told)
    return Number(last, f"{first}.{middle + 1}.0" if asks else f"{first}.{middle}.{end + 1}", main, commit)


def cut(number: Number, at: Path) -> None:
    """Commits `number` in the checkout `at`."""
    ran(sys.executable, "-I", "changes/changes.py", "cut", number.next, at=at)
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
        states = [line.removeprefix(SERVED) for line in said if line.startswith(SERVED)]
        if len(states) != 1:
            raise Failed(f"the branch {number.branch} names no state: delete it and call this again")
        return replace(number, commit=ran("git", "rev-parse", "FETCH_HEAD^").strip(), served=states[0])
    with tempfile.TemporaryDirectory() as folder:
        at = Path(folder) / "co"
        ran("git", "worktree", "add", "--quiet", "--detach", str(at), number.commit)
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
