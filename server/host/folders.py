"""Keeps the build folder of a branch from one job of it to the next, as a disk that only the machines of jobs open.

A job of a branch asks for its folder before its machine starts, and hands its own copy in after a command that ended by
itself. Both go as an open file over /run/build-folders.sock, so a job sees no folder but the one it asked for. What a folder
stands on and which files it holds as built comes from the job's process on the server, never from its machine, and nothing
here reads into a disk.
"""
import hashlib
import json
import os
import re
import shutil
import socket
import threading
import time
from dataclasses import asdict, dataclass
from pathlib import Path

STORE = Path("/var/lib/build-server/folders")
SOCKET = "/run/build-folders.sock"
# Of a disk, by what it takes on the server. The build of the largest tests of xgreenx/co writes 5 GB.
LARGEST = 6 * 10**9
STANDING = 60
TOGETHER = 200 * 10**9
FREE = 100 * 10**9
UNUSED = 2 * 86400
# What a job says of its folder: the hash and time of each file its branch changed.
LONGEST = 16 * 2**20
KEY = re.compile("[0-9a-f]{64}")


@dataclass(frozen=True)
class State:
    """What a folder was built on and from."""

    # The file name of its image, and the commit whose build it holds.
    image: str
    head: str
    # When it was taken over, in nanoseconds: whatever in it says a later time is wrong.
    taken: int
    # Each file that the branch ever changed: its content's hash and when that came, as kept.py has it.
    files: dict[str, list]


def key(repository: str, branch: str, kind: str, who: str) -> str:
    """A folder's name. Two of the four words can't run into each other."""
    return hashlib.sha256(json.dumps([repository.lower(), branch, kind, who]).encode()).hexdigest()


class Folders:
    def __init__(self, store: Path):
        self.store, self.turn = store, threading.Lock()
        # A power cut may leave a disk that is half written and looks whole: each start begins with none.
        for left in store.iterdir():
            left.unlink()

    def said(self, key: str) -> Path:
        return self.store / f"{key}.json"

    def disk(self, said: Path) -> Path:
        return self.store / json.loads(said.read_text())["disk"]

    def of(self, key: str) -> tuple[State, int] | None:
        """The folder of `key` and its disk, open for reading; none where it has none."""
        with self.turn:
            said = self.said(key)
            if not said.exists():
                return None
            kept = json.loads(said.read_text())
            disk = os.open(self.store / kept.pop("disk"), os.O_RDONLY)
            # The one used longest ago goes first.
            os.utime(said)
            return State(**kept), disk

    def take(self, key: str, state: State, disk: int, found: int | None) -> str:
        """Makes `disk` the folder of `key` in place of the one before; says what became of it. `found` is when the folder
        that stood as the job began was taken over. Where another stands by now, a job beside this one handed it in, and the
        one that holds more stays: a short job builds little."""
        takes = os.fstat(disk).st_blocks * 512
        if takes > LARGEST:
            return f"not kept: {takes / 1e9:.1f} GB is more than {LARGEST / 1e9:.0f}"
        if shutil.disk_usage(self.store).free < FREE:
            return "not kept: the disk has too little room"
        new, said = self.store / f"{key}.{time.time_ns()}.disk", self.said(key)
        try:
            copy(disk, new)
        except OSError:
            new.unlink(missing_ok=True)
            raise
        with self.turn:
            before = self.disk(said) if said.exists() else None
            if before and json.loads(said.read_text())["taken"] != found and before.stat().st_blocks * 512 > takes:
                new.unlink()
                return "not kept: a job beside it handed in more"
            part = said.with_suffix(".part")
            part.write_text(json.dumps({**asdict(state), "disk": new.name}))
            part.replace(said)
            if before:
                before.unlink()
            self.make_room()
        return f"kept, {takes / 1e9:.1f} GB"

    def drop(self, key: str) -> str:
        with self.turn:
            said = self.said(key)
            if not said.exists():
                return "none"
            disk = self.disk(said)
            said.unlink()
            disk.unlink()
        return "gone"

    def make_room(self):
        """What nobody used for two days goes, and what was used longest ago where the room is full."""
        together, now = 0, time.time()
        for place, said in enumerate(sorted(self.store.glob("*.json"), key=lambda s: s.stat().st_mtime, reverse=True)):
            disk = self.disk(said)
            together += disk.stat().st_blocks * 512
            if place >= STANDING or together > TOGETHER or now - said.stat().st_mtime > UNUSED:
                said.unlink()
                disk.unlink()


def copy(disk: int, to: Path):
    """Copies the parts of `disk` that hold data; the rest stays empty in the new file too."""
    size, at = os.fstat(disk).st_size, 0
    with to.open("wb") as new:
        while at < size:
            try:
                at = os.lseek(disk, at, os.SEEK_DATA)
            except OSError:
                # No data lies behind it.
                break
            end = os.lseek(disk, at, os.SEEK_HOLE)
            new.seek(at)
            while at < end:
                piece = os.pread(disk, min(end - at, 1 << 20), at)
                new.write(piece)
                at += len(piece)
        new.truncate(size)


def hear(call: socket.socket) -> tuple[dict, int | None]:
    """One line of JSON, with the open file that came beside it."""
    said, held = b"", None
    while not said.endswith(b"\n"):
        piece, files, _, _ = socket.recv_fds(call, 1 << 16, 1)
        if not piece or len(said) > LONGEST:
            raise ValueError("no whole line")
        said, held = said + piece, files[0] if files else held
    return json.loads(said), held


def say(call: socket.socket, what: dict, disk: int | None = None):
    said = json.dumps(what).encode() + b"\n"
    sent = socket.send_fds(call, [said[:1]], [] if disk is None else [disk])
    call.sendall(said[sent:])


def answer(folders: Folders, call: socket.socket):
    """One call: `{"of": key}` asks for a folder, `{"take": key, ...}` with an open file hands one in, `{"drop": key}` ends one."""
    held = None
    try:
        asked, held = hear(call)
        name = asked.get("of") or asked.get("take") or asked.get("drop")
        if not isinstance(name, str) or not KEY.fullmatch(name):
            raise ValueError("no folder's name")
        if "of" in asked:
            state, disk = folders.of(name) or (None, None)
            try:
                say(call, {"state": state and asdict(state)}, disk)
            finally:
                if disk is not None:
                    os.close(disk)
        elif "drop" in asked:
            say(call, {"did": folders.drop(name)})
        elif held is None:
            raise ValueError("no disk came")
        else:
            did = folders.take(name, State(**asked["state"]), held, asked["found"])
            print(did, flush=True)
            say(call, {"did": did})
    except (OSError, ValueError, TypeError, KeyError, AttributeError) as error:
        # The job goes on without its folder.
        print(f"{type(error).__name__}: {error}", flush=True)
    finally:
        if held is not None:
            os.close(held)
        call.close()


def main():
    folders = Folders(STORE)
    calls = socket.socket(fileno=3)
    while True:
        call, _ = calls.accept()
        # A job that hangs keeps no other waiting.
        call.settimeout(60)
        threading.Thread(target=answer, args=(folders, call), daemon=True).start()


if __name__ == "__main__":
    main()
