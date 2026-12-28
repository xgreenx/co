"""The build folder of a branch, from one job of it to the next: which files the next job must count as new.

cargo compiles a crate again where a source is newer than what was made of it. Each machine has a fresh checkout, so the
time of a file says nothing there. This keeps, for each path that a branch ever changed, its content and the time at which
that first came. It reads the contents from the list that the queue sends beside the files: nothing that a job wrote.
"""
import re
from dataclasses import dataclass

# How `git diff --raw -z --no-abbrev --no-renames` begins the line of a file; its path follows behind a zero byte.
CHANGED = re.compile(r":[0-7]{6} ([0-7]{6}) [0-9a-f]{40} ([0-9a-f]{40}) [A-Z]")


class Unread(Exception):
    """A list that is not git's: its job builds without a kept folder."""


def changed(listed: bytes) -> dict[str, str]:
    """The files that differ from `main`, each with its mode and its content's hash."""
    try:
        *words, last = listed.decode().split("\0")
    except UnicodeDecodeError as error:
        raise Unread("a file's name is no text") from error
    lines = [CHANGED.fullmatch(line) for line in words[::2]]
    if last or len(words) % 2 or not all(lines):
        raise Unread("the list of changed files is not git's")
    # Of a file that no commit holds yet git says no hash: any two of its contents would pass for one.
    if any((line[1] == "0" * 6) != (line[2] == "0" * 40) for line in lines):
        raise Unread("the list names a file without its content")
    return {path: f"{line[1]} {line[2]}" for line, path in zip(lines, words[1::2])}


@dataclass(frozen=True)
class Came:
    """A content of a file: its mode and hash, none for that of `main`, and when it came, in nanoseconds."""

    content: str | None
    at: int


def came(before: dict[str, Came], files: dict[str, str], now: int) -> dict[str, Came]:
    """What `before` becomes with a job of `files` at `now`. A path stays once it is `main`'s again: the folder may hold
    what was made of the branch's text, so `main`'s counts as new there."""
    after = {}
    for path in before.keys() | files.keys():
        content, last = files.get(path), before.get(path)
        after[path] = last if last and last.content == content else Came(content, now)
    return after
