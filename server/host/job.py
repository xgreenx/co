"""One job, for one connection of /run/build-job.sock: a line of JSON and the files come in, the log goes out.

The files are the commit's tar. An order with `"send": "diff"` first hears `base <commit>`, the `main` that the image was
made from, or `base none`; then a line `diff` or `tar` comes, and the files of that kind: `git diff --binary --full-index`
of that commit against the job's, or the tar.

`started <number> <word>`, the log, then `ended <word> <exit code> <seconds>`. No first line: nothing ran. No last line with
the first line's word: the result is unknown, whatever the log says of itself; the machine never sees the word. systemd starts this as a user made for this one connection and removes its files afterwards.
"""
import json
import os
import re
import secrets
import select
import sys
import time
from pathlib import Path

from machine import BROKE, JOB, Machine, folder, used

IMAGES = Path("/var/lib/build-server/images")
LINE_LIMIT = 32_768
FILES_LIMIT = 200_000_000


class Refused(Exception):
    pass


def order(line: bytes) -> tuple[Path, list[str], bool]:
    """The image, the command, and whether the caller asks for the image's base before it sends the files."""
    try:
        said = json.loads(line)
        repository, commit, command = said["repository"], said["commit"], said["command"]
    except (ValueError, KeyError, TypeError) as error:
        raise Refused("the first line is no order") from error
    if not isinstance(repository, str) or not re.fullmatch(r"[A-Za-z0-9-]+/[A-Za-z0-9_-]+", repository):
        raise Refused("no such repository")
    if not isinstance(commit, str) or not re.fullmatch(r"[0-9a-f]{40}", commit):
        raise Refused("no commit")
    if not isinstance(command, list) or not command or not all(isinstance(w, str) and "\0" not in w for w in command):
        raise Refused("no command")
    sends = said.get("send", "tar")
    if sends not in ("tar", "diff"):
        raise Refused("no such way of sending")
    # GitHub reads a repository's name in any case, and so does the queue.
    named = {str(image.relative_to(IMAGES)).lower(): image for image in IMAGES.glob("*/*.qcow2")}
    image = named.get(f"{repository}.qcow2".lower())
    if not image:
        raise Refused("this repository has no image here")
    # The image that a new one may replace meanwhile: the base told is the one the machine starts from.
    return image.resolve(strict=True), command, sends == "diff"


def base(image: Path) -> str:
    """The commit of `main` that lies in `image`, as base.py wrote it beside it; `none` where it wrote none."""
    try:
        commit = image.with_suffix(".commit").read_text().strip()
    except FileNotFoundError:
        return "none"
    return commit if re.fullmatch(r"[0-9a-f]{40}", commit) else "none"


def kind(line: bytes) -> str:
    said = line.rstrip(b"\n")
    if said not in (b"diff", b"tar"):
        raise Refused("no kind of files")
    return said.decode()


def files(source):
    size = 0
    while piece := source.read(1 << 20):
        size += len(piece)
        if size > FILES_LIMIT:
            raise Refused("the files are larger than 200 MB")
        yield piece
    if not size:
        raise Refused("no files came")


def main() -> int:
    source, out = sys.stdin.buffer, sys.stdout.fileno()
    hangup = select.poll()
    hangup.register(out, 0)  # POLLHUP and POLLERR come unasked.

    def write(piece: bytes):
        while piece:
            piece = piece[os.write(out, piece):]

    began, word = time.monotonic(), secrets.token_hex(16)
    try:
        image, command, asks = order(source.readline(LINE_LIMIT))
        sent = "tar"
        if asks:
            write(f"base {base(image)}\n".encode())
            sent = kind(source.readline(LINE_LIMIT))
        with folder() as place:
            write(f"started {os.getpid()} {word}\n".encode())
            try:
                code = Machine(Path(place), JOB, ["-nic", "none"]).run(
                    image, command, files(source), write, lambda: bool(hangup.poll(0)), kind=sent,
                )
            finally:
                print(f"{used()}, {image.stem}, {json.dumps(command[0][:20])}", file=sys.stderr)
    except Refused as error:
        write(f"refused: {error}\n".encode())
        return 1
    except BrokenPipeError:
        return 1
    if code is BROKE:
        return 1
    write(f"\nended {word} {code} {time.monotonic() - began:.0f}\n".encode())
    return 0


if __name__ == "__main__":
    sys.exit(main())
