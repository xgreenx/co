"""One job, for one connection of /run/build-job.sock: a line of JSON and the files come in, the log goes out.

The files are the commit's tar. An order with `"send": "diff"` first hears `base <commit>`, the `main` that the image was
made from, or `base none`; then a line `diff` or `tar` comes, and the files of that kind: `git diff --binary --full-index`
of that commit against the job's, or the tar.

An order with a `folder`, the words `branch`, `kind`, `who` and `head`, may build on what the last such job left: folders.py.
It hears `base <commit> built <commit>`, whichever way its files come: the `main` below that folder, and the head whose build
lies in it, or `none`. Its line `diff <bytes>` or `tar <bytes>` tells how long the list is that then comes before the files:
kept.py. With `anew` behind it that head is none of its own line, and the job begins an empty folder.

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
from contextlib import suppress
from dataclasses import asdict, dataclass, replace
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "guest"))
import folders  # noqa: E402
import kept  # noqa: E402
import locks  # noqa: E402
from machine import BROKE, JOB, TIMED_OUT, Folder, Machine, folder, used  # noqa: E402
from stranger import Asked  # noqa: E402

IMAGES = Path("/var/lib/build-server/images")
ASKS = "/run/build-stranger.sock"
FOLDERS = folders.SOCKET
LINE_LIMIT = 32_768
# About 100,000 files.
LIST_LIMIT = 16_000_000
FILES_LIMIT = 200_000_000
# How much a job may write into its folder; folders.LARGEST is what the server keeps of it.
FOLDER = 10 * 2**30


class Refused(Exception):
    pass


@dataclass(frozen=True)
class Order:
    repository: str
    commit: str
    command: list[str]
    # Whether the caller waits for the image's base before it sends the files.
    asks: bool
    # The repository's own image; none where it has no recipe.
    image: Path | None
    # The key of the branch's build folder; none where the caller asks for none.
    folder: str | None
    # The commit that the caller calls the head of its branch.
    head: str | None


def commit_like(word) -> bool:
    return isinstance(word, str) and re.fullmatch("[0-9a-f]{40}", word) is not None


def order(line: bytes) -> Order:
    try:
        said = json.loads(line)
        repository, commit, command = said["repository"], said["commit"], said["command"]
    except (ValueError, KeyError, TypeError) as error:
        raise Refused("the first line is no order") from error
    if not isinstance(repository, str) or not re.fullmatch(r"[A-Za-z0-9-]{1,39}/[A-Za-z0-9_-][A-Za-z0-9._-]{0,99}", repository):
        raise Refused("no such repository")
    if not commit_like(commit):
        raise Refused("no commit")
    if not isinstance(command, list) or not command or not all(isinstance(w, str) and "\0" not in w for w in command):
        raise Refused("no command")
    sends = said.get("send", "tar")
    if sends not in ("tar", "diff"):
        raise Refused("no such way of sending")
    folder = head = None
    if "folder" in said:
        asks = said["folder"] if isinstance(said["folder"], dict) else {}
        *words, head = (asks.get(word) for word in ("branch", "kind", "who", "head"))
        if not all(isinstance(word, str) and 0 < len(word) <= 300 for word in words) or not commit_like(head):
            raise Refused("no such folder")
        folder = folders.key(repository, *words)
    # GitHub reads a repository's name in any case, and so does the queue. A link names the image that stands.
    named = {str(image.relative_to(IMAGES)).lower(): image for image in IMAGES.glob("*/*.qcow2") if image.is_symlink()}
    image = named.get(f"{repository}.qcow2".lower())
    # The image that a new one may replace meanwhile: the base told is the one the machine starts from.
    return Order(repository, commit, command, sends == "diff" or folder is not None, image and image.resolve(strict=True),
                 # A project without a recipe has none.
                 folder if image else None, head)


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


@dataclass(frozen=True)
class Coming:
    """What the caller sends behind its line."""

    # `diff` or `tar`.
    kind: str
    # How long the list of changed files before them is; none where none comes.
    listed: int | None = None
    # Whether the branch's folder is of another line.
    anew: bool = False


def coming(line: bytes) -> Coming:
    said = re.fullmatch(rb"(diff|tar)(?: ([0-9]{1,8})( anew)?)?\n", line)
    if not said or said[2] and int(said[2]) > LIST_LIMIT:
        raise Refused("no kind of files")
    return Coming(said[1].decode(), said[2] and int(said[2]), bool(said[3]))


class Kept:
    """The build folder of the job's branch: asked for, copied for its machine, and handed in again."""

    def __init__(self, key: str):
        self.key, self.state, self.disk = key, None, None
        with suppress(OSError, ValueError, TypeError):
            said, self.disk = self.call({"of": key})
            self.state = said["state"] and folders.State(**said["state"])
        # When the folder that stands was taken over, also where this job can't build in it.
        self.found = self.state.taken if self.state else None

    @staticmethod
    def call(what: dict, disk: int | None = None) -> tuple[dict, int | None]:
        with socket.socket(socket.AF_UNIX) as service:
            service.settimeout(60)
            service.connect(FOLDERS)
            folders.say(service, what, disk)
            return folders.hear(service)

    def image(self, newest: Path) -> Path:
        """The image below the folder while it is one of the two newest: base.py takes older ones away while a job starts.
        A folder over another image is none."""
        repository = newest.name.rsplit(".", 2)[0]
        standing = sorted(image.name for image in newest.parent.glob(f"{repository}.*.qcow2"))
        # One that is still tried has a later name than the newest.
        usable = [image for image in standing if image <= newest.name][-2:]
        if self.state and self.state.image not in usable:
            self.state = None
        return newest.with_name(self.state.image) if self.state else newest

    def hang(self, place: Path, image: Path, head: str, files: dict[str, str], anew: bool) -> Folder:
        """A copy for this job's machine, whose `files` differ from the main of `image`."""
        before = None if anew else self.state
        path = place / "folder"
        if before:
            folders.copy(self.disk, path)
        else:
            with path.open("wb") as disk:
                disk.truncate(FOLDER)
        # Read after the copy: a folder that was taken over meanwhile may not be newer than a file that counts as new.
        now = time.time_ns()
        came = kept.came({file: kept.Came(*of) for file, of in before.files.items()} if before else {}, files, now)
        # Each job hands in the list that it began with: a job beside it may have had other files.
        self.state = folders.State(image.name, head, 0, {file: [of.content, of.at] for file, of in came.items()})
        return Folder(path, before.taken if before else None, {file: of.at for file, of in came.items()})

    def hand_in(self, hung: Folder):
        with hung.disk.open("rb") as disk:
            state = replace(self.state, taken=time.time_ns())
            print(self.call({"take": self.key, "state": asdict(state), "found": self.found}, disk.fileno())[0]["did"], file=sys.stderr)

    def drop(self):
        """Ends the folder: one that breaks its machine would break that of each later job too."""
        with suppress(OSError, ValueError):
            self.call({"drop": self.key})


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


def main() -> int:
    source, out = sys.stdin.buffer, sys.stdout.fileno()
    hangup = select.poll()
    hangup.register(out, 0)  # POLLHUP and POLLERR come unasked.

    def write(piece: bytes):
        while piece:
            piece = piece[os.write(out, piece):]

    began, word = time.monotonic(), secrets.token_hex(16)
    try:
        asked = order(source.readline(LINE_LIMIT))
        image, command, sent = asked.image, asked.command, Coming("tar")
        branch, hung = Kept(asked.folder) if asked.folder else None, None
        if branch:
            image = branch.image(image)
        if asked.asks:
            built = f" built {branch.state.head if branch.state else 'none'}" if branch else ""
            write(f"base {base(image) if image else 'none'}{built}\n".encode())
            sent = coming(source.readline(LINE_LIMIT))
        with folder() as place:
            if sent.listed is not None:
                listed = source.read(sent.listed)
                if branch:
                    try:
                        hung = branch.hang(Path(place), image, asked.head, kept.changed(listed), sent.anew)
                    except kept.Unread as why:
                        print(f"no folder: {why}", file=sys.stderr)
            pieces = files(source)
            if not image:
                if sent.kind != "tar":
                    raise Refused("a difference needs an image")
                came = Path(place) / "files"
                with came.open("wb") as tar:
                    tar.writelines(pieces)
                image = stranger(asked, came)
                pieces = again(came)
            write(f"started {os.getpid()} {word}\n".encode())
            try:
                code = Machine(Path(place), JOB, ["-nic", "none"]).run(
                    image, command, pieces, write, lambda: bool(hangup.poll(0)), kind=sent.kind, folder=hung,
                )
            finally:
                print(f"{used()}, {image.stem}, {json.dumps(command[0][:20])}", file=sys.stderr)
            if code is BROKE:
                if hung and not hangup.poll(0):
                    branch.drop()
                return 1
            write(f"\nended {word} {code} {time.monotonic() - began:.0f}\n".encode())
            if hung and code != TIMED_OUT:
                # The caller has its answer and waits for nothing more.
                with suppress(OSError), socket.socket(fileno=os.dup(out)) as caller:
                    caller.shutdown(socket.SHUT_RDWR)
                try:
                    branch.hand_in(hung)
                except (OSError, ValueError, KeyError) as error:
                    print(f"the folder is not kept: {type(error).__name__}: {error}", file=sys.stderr)
    except Refused as error:
        write(f"refused: {error}\n".encode())
        return 1
    except BrokenPipeError:
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
