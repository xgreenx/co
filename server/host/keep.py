"""Takes in the `main` of one private repository, for one connection of /run/build-keep.sock. Runs as the user `private`.

A line of JSON and a git pack come in: `{"repository": …, "commit": <main>, "private": true, "keeps": <the main whose place it
takes, or null>}`, and the pack of that one commit with all its files. It lies in `<name>.pack` afterwards, behind a line with
the commit, for base.py. Back goes `kept <commit>`, or `refused: <why>`. Nothing here reads into the pack: git opens it in a
machine alone.
"""
import fcntl
import hashlib
import json
import os
import re
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from recipes import NAME, PRIVATE  # noqa: E402

LINE_LIMIT = 32_768
PACK_LIMIT = 200_000_000
COMMIT = re.compile("[0-9a-f]{40}")


class Refused(Exception):
    pass


def held(repository: str) -> str | None:
    """The commit of the `main` that lies here of `repository`, as its recipe spells it; None before the first."""
    try:
        with (PRIVATE.folder() / f"{repository}.pack").open("rb") as pack:
            return pack.readline(64).decode().strip()
    except FileNotFoundError:
        return None


def pack(source, into) -> None:
    """Writes the pack of `source` into the file `into`, and refuses one that did not come whole: it ends with the SHA-1 of all
    before."""
    size, summed, last = 0, hashlib.sha1(), b""
    while piece := source.read(1 << 20):
        if not size and not piece.startswith(b"PACK"):
            raise Refused("the files are no pack")
        size += len(piece)
        if size > PACK_LIMIT:
            raise Refused("the files are larger than 200 MB")
        into.write(piece)
        last += piece
        summed.update(last[:-20])
        last = last[-20:]
    if last != summed.digest():
        raise Refused("the pack did not come whole")


def take(line: bytes, source) -> str:
    """Keeps what comes, and gives its commit."""
    try:
        said = json.loads(line)
        asked, commit, before = said["repository"], said["commit"], said["keeps"]
    except (ValueError, KeyError, TypeError) as error:
        raise Refused("the first line is no order") from error
    if not isinstance(asked, str) or not NAME.fullmatch(asked):
        raise Refused("no such repository")
    if not isinstance(commit, str) or not COMMIT.fullmatch(commit):
        raise Refused("no commit")
    repository = PRIVATE.named(asked)
    if not repository:
        raise Refused("this private repository has no recipe here")
    place = PRIVATE.folder() / f"{repository}.pack"
    place.parent.mkdir(exist_ok=True)
    with place.with_name(f"{place.stem}.lock").open("w") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        if held(repository) != before:
            raise Refused("another main came meanwhile")
        part = place.with_name(f"{place.stem}.part")
        try:
            with part.open("wb") as new:
                new.write(f"{commit}\n".encode())
                pack(source, new)
                new.flush()
                os.fsync(new.fileno())
            part.replace(place)
        finally:
            part.unlink(missing_ok=True)
    return commit


def main() -> int:
    source = sys.stdin.buffer
    try:
        answer, code = f"kept {take(source.readline(LINE_LIMIT), source)}\n", 0
    except Refused as error:
        answer, code = f"refused: {error}\n", 1
    sys.stdout.write(answer)
    return code


if __name__ == "__main__":
    sys.exit(main())
