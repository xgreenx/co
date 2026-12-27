"""The build folder of a branch, from one job of it to the next: which files the next job must count as new.

cargo compiles a crate again where a source is newer than what was made of it. Each machine has a fresh checkout, so the
time of a file says nothing there. This keeps, for each path that a branch ever changed, its content's hash and the time at
which that content first came. It reads both sides from the difference that the queue sent: nothing that a job wrote.
"""
import re
from dataclasses import dataclass

# What `git diff --full-index` says of a file: a line of the file itself starts with a sign or a space, one of a binary
# file holds no space.
FILE = re.compile(rb"diff --git a/(?P<path>.+) b/(?P=path)")
CONTENT = re.compile(rb"index [0-9a-f]{40}\.\.([0-9a-f]{40})(?: [0-7]{6})?")


class Unread(Exception):
    """A difference whose files this does not tell apart: its job builds without a kept folder."""


def changed(difference: bytes) -> dict[str, str | None]:
    """The files in which `difference` leaves `main`, each with the hash of its content; none where only its mode changed."""
    files: dict[str, str | None] = {}
    path = None
    for line in difference.split(b"\n"):
        if line.startswith(b"diff --git "):
            named = FILE.fullmatch(line)
            if not named:
                raise Unread("a file's name is quoted or changed")
            try:
                path = named["path"].decode()
            except UnicodeDecodeError as error:
                raise Unread("a file's name is no text") from error
            files[path] = None
        elif path and line.startswith(b"index ") and (content := CONTENT.fullmatch(line)):
            files[path] = content[1].decode()
    return files


@dataclass(frozen=True)
class Came:
    """A content of a file: its hash, none for that of `main`, and when it came, in nanoseconds."""

    content: str | None
    at: int


def came(before: dict[str, Came], files: dict[str, str | None], now: int) -> dict[str, Came]:
    """What `before` becomes with a job of `files` at `now`. A path stays once it is `main`'s again: the folder may hold
    what was made of the branch's text, so `main`'s counts as new there."""
    after = {}
    for path in before.keys() | files.keys():
        content, last = files.get(path), before.get(path)
        # A changed mode has no hash to compare.
        same = last is not None and last.content == content and (content is not None or path not in files)
        after[path] = last if same else Came(content, now)
    return after
