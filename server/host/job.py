"""One job, for one connection of /run/build-job.sock: a line of JSON and the files come in, the log goes out.

usage: job.py [private]. With the word it does the jobs of private repositories alone, for /run/build-private.sock and as a member
of the group that reads their images; without it those of all others.

The files are the commit's tar. An order with `"send": "diff"` first hears `base <commit>`, the `main` that the image was
made from, or `base none`; for a private repository ` main <commit>` follows in that line, the `main` that lies here for the
next image, or ` main none`. Then a line `diff` or `tar` comes, and the files of that kind: `git diff --binary --full-index`
of that commit against the job's, or the tar.

A public project without a recipe has an image for each set of packages that its files name, so its files come first. Each
of its jobs says to stranger.py which one it needs; where that is not there yet, the job is refused.

`started <number> <word>`, the log, then `ended <word> <exit code> <seconds>`. No first line: nothing ran. No last line with
the first line's word: the result is unknown, whatever the log says of itself; the machine never sees the word. systemd starts this as a user made for this one connection and removes its files afterwards.
"""
import json
import os
import re
import secrets
import select
import socket
import sys
import tarfile
import time
from dataclasses import asdict, dataclass
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "guest"))
import locks  # noqa: E402
from keep import held  # noqa: E402
from machine import BROKE, JOB, Machine, folder, used  # noqa: E402
from recipes import PRIVATE, PUBLIC, Kind  # noqa: E402
from stranger import Asked  # noqa: E402

ASKS = "/run/build-stranger.sock"
LINE_LIMIT = 32_768
FILES_LIMIT = 200_000_000


class Refused(Exception):
    """Why a job does not run, now or ever."""


class NotYet(Refused):
    """The same job runs later."""


@dataclass(frozen=True)
class Order:
    repository: str
    commit: str
    command: list[str]
    # Whether the caller asks for the image's base before it sends the files.
    asks: bool
    # The repository's own image; none where it has no recipe.
    image: Path | None
    # The `main` that lies here for the next image, or `none`; None for a public repository.
    main: str | None


def order(line: bytes, kind: Kind) -> Order:
    try:
        said = json.loads(line)
        repository, commit, command = said["repository"], said["commit"], said["command"]
    except (ValueError, KeyError, TypeError) as error:
        raise Refused("the first line is no order") from error
    if not isinstance(repository, str) or not re.fullmatch(r"[A-Za-z0-9-]{1,39}/[A-Za-z0-9_-][A-Za-z0-9._-]{0,99}", repository):
        raise Refused("no such repository")
    if not isinstance(commit, str) or not re.fullmatch(r"[0-9a-f]{40}", commit):
        raise Refused("no commit")
    if not isinstance(command, list) or not command or not all(isinstance(w, str) and "\0" not in w for w in command):
        raise Refused("no command")
    sends = said.get("send", "tar")
    if sends not in ("tar", "diff"):
        raise Refused("no such way of sending")
    is_private = kind == PRIVATE
    if (said.get("private", False) is True) != is_private:
        raise Refused("a private repository has a door of its own")
    name = kind.named(repository)
    if is_private and not name:
        raise Refused("this private repository has no recipe here")
    # A link names the image that stands. A new one may take its place meanwhile: the base told is the one the machine starts
    # from.
    image = name and kind.folder() / f"{name}.qcow2"
    main = (held(name) or "none") if is_private else None
    return Order(repository, commit, command, sends == "diff", image and image.exists() and image.resolve() or None, main)


def stranger(asked: Order, files: Path) -> Path:
    """The image for the packages that `files`, a tar, names. stranger.py hears of each job: it marks the image as used, or
    makes it."""
    try:
        with files.open("rb") as tar:
            wanted = Asked(asked.repository, asked.commit, locks.of_tar(tar))
    except (tarfile.TarError, ValueError) as error:
        raise Refused("the files are no whole tar") from error
    with socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM) as asks:
        asks.setblocking(False)
        heard = True
        try:
            asks.sendto(json.dumps(asdict(wanted)).encode(), ASKS)
        except BlockingIOError:
            # Many are asked for already: a later job asks again.
            pass
        except OSError as error:
            heard = False
            print(f"no image can be asked for: {type(error).__name__}: {error}", file=sys.stderr)
    if wanted.image.exists():
        return wanted.image
    if wanted.failed.exists():
        raise Refused("no image could be made for this project's packages, and none is tried again within a day")
    if not heard:
        raise Refused("this project has no image here, and none can be asked for")
    raise Refused("this project has no image here yet: one is asked for, and a later run finds it once it is made")


def base(image: Path) -> str:
    """The commit of `main` that lies in `image`, as base.py wrote it beside it; `none` where it wrote none."""
    try:
        commit = image.with_suffix(".commit").read_text().strip()
    except FileNotFoundError:
        return "none"
    return commit if re.fullmatch(r"[0-9a-f]{40}", commit) else "none"


def sort_of_files(line: bytes) -> str:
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


def again(came: Path):
    """The files that lie in `came`, which goes once they are read."""
    with came.open("rb") as tar:
        came.unlink()
        while piece := tar.read(1 << 20):
            yield piece


def main(kind: Kind) -> int:
    source, out = sys.stdin.buffer, sys.stdout.fileno()
    hangup = select.poll()
    hangup.register(out, 0)  # POLLHUP and POLLERR come unasked.

    def write(piece: bytes):
        while piece:
            piece = piece[os.write(out, piece):]

    began, word = time.monotonic(), secrets.token_hex(16)
    try:
        asked = order(source.readline(LINE_LIMIT), kind)
        image, command, sent = asked.image, asked.command, "tar"
        if asked.asks:
            keeps = f" main {asked.main}" if asked.main else ""
            write(f"base {base(image) if image else 'none'}{keeps}\n".encode())
            sent = sort_of_files(source.readline(LINE_LIMIT))
        if not image and kind.named(asked.repository):
            raise NotYet("the image of this repository is not made yet")
        with folder() as place:
            pieces = files(source)
            if not image:
                if sent != "tar":
                    raise Refused("a difference needs an image")
                came = Path(place) / "files"
                with came.open("wb") as tar:
                    tar.writelines(pieces)
                image = stranger(asked, came)
                pieces = again(came)
            write(f"started {os.getpid()} {word}\n".encode())
            try:
                code = Machine(Path(place), JOB, ["-nic", "none"]).run(
                    image, command, pieces, write, lambda: bool(hangup.poll(0)), kind=sent,
                )
            finally:
                print(f"{used()}, {image.stem}, {json.dumps(command[0][:20])}", file=sys.stderr)
    except NotYet as error:
        write(f"refused for now: {error}\n".encode())
        return 1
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
    sys.exit(main(PRIVATE if sys.argv[1:] == ["private"] else PUBLIC))
