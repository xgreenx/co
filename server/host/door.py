"""What the user `job` gets for any ssh call: its input goes to a job, the job's answer comes back.

The first line says what is asked. A private repository is one with a recipe among the private ones, and the caller has to call it
private too: where the two differ, nothing starts. Its jobs have a unit of their own, and a line with `keeps` brings its `main`.

While every place is taken the call waits, in the order of arrival: `waits <calls before this one>` at once and each minute.
Exit status: the command's own from the last line, which carries the word of the first; 75 where the server takes no job,
70 where the job broke off.
"""
import fcntl
import json
import os
import re
import select
import socket
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from recipes import PRIVATE  # noqa: E402

FULL, BROKE = 75, 70
PLACES = 12
LINE_LIMIT = 32_768
RUN = Path("/run")


class Row:
    """The calls in a folder of locks. The system drops a lock with its process, so a call that is gone holds nothing."""

    def __init__(self, folder: Path):
        self.folder, self.ticket, self.place = folder, None, None

    def lock(self, name: str, how=fcntl.LOCK_EX | fcntl.LOCK_NB):
        """The locked file, or None where another process holds it."""
        file = (self.folder / name).open("a")
        try:
            fcntl.flock(file, how)
        except BlockingIOError:
            file.close()
            return None
        return file

    def before(self) -> int | None:
        """How many calls stand before this one, or None once it has a place."""
        with self.lock("turn", fcntl.LOCK_EX):
            if not self.ticket:
                last = max((int(path.name[7:]) for path in self.folder.glob("ticket-*")), default=0)
                self.ticket = self.lock(f"ticket-{last + 1:012}")
            count = 0
            for path in sorted(self.folder.glob("ticket-*")):
                if path.name == Path(self.ticket.name).name:
                    break
                left = self.lock(path.name)
                if left:
                    path.unlink()
                    left.close()
                else:
                    count += 1
            if count:
                return count
            for number in range(PLACES):
                self.place = self.lock(f"place-{number}")
                if self.place:
                    Path(self.ticket.name).unlink()
                    self.ticket.close()
                    return None
            return 0

    def wait(self, out: int) -> bool:
        """Stands in the row until a place is free. False: the caller is gone."""
        caller, said = select.poll(), None
        caller.register(out, select.POLLHUP)
        while (count := self.before()) is not None:
            if said is None or time.monotonic() - said >= 60:
                os.write(out, f"waits {count}\n".encode())
                said = time.monotonic()
            if caller.poll(1000):
                return False
        return True


def code(first: bytes, last: bytes) -> int:
    """From the answer's first and last bytes. A line `base …` may stand before the first."""
    if not first:
        return FULL
    start = re.match(rb"(?:base (?:[0-9a-f]{40}|none)(?: main (?:[0-9a-f]{40}|none))?\n)?started \d+ ([0-9a-f]{32})\n", first)
    end = start and re.search(rb"\nended " + start[1] + rb" (\d+) \d+\n\Z", last)
    return min(int(end[1]), 255) if end else BROKE


def first_line() -> bytes:
    """The caller's first line; what came of it where the caller is gone or never ends it."""
    line = b""
    while not line.endswith(b"\n") and len(line) < LINE_LIMIT and (sign := os.read(0, 1)):
        line += sign
    return line


def asked(line: bytes) -> str:
    """The socket that takes the call of this first line."""
    try:
        said = json.loads(line)
        is_private, brings = said.get("private", False) is True, "keeps" in said
        known = PRIVATE.named(str(said["repository"])) is not None
    except (ValueError, KeyError, AttributeError, RecursionError):
        # The job's own process says what is wrong with it.
        return "build-job.sock"
    if is_private and not known:
        raise ValueError("this private repository has no recipe here")
    if known and not is_private:
        raise ValueError("this repository is private here, and the call does not say so")
    if not is_private:
        return "build-job.sock"
    return "build-keep.sock" if brings else "build-private.sock"


def main() -> int:
    line = first_line()
    if not line:
        return BROKE
    try:
        takes = asked(line)
    except ValueError as why:
        os.write(1, f"refused: {why}\n".encode())
        return BROKE
    row = Row(RUN / "build-row")
    # A `main` that comes in starts no machine, so it needs no place.
    if takes != "build-keep.sock" and not row.wait(1):
        return BROKE
    job = socket.socket(socket.AF_UNIX)
    job.settimeout(5)
    try:
        job.connect(str(RUN / takes))
        job.sendall(line)
    except OSError:
        return FULL
    job.settimeout(None)
    ready = select.poll()
    ready.register(0, select.POLLIN)
    ready.register(1, 0)  # The caller is gone: POLLHUP or POLLERR.
    ready.register(job, select.POLLIN)
    first, last = b"", b""
    while True:
        for number, event in ready.poll():
            if number == 1:
                return BROKE
            if number == 0:
                piece = os.read(0, 65536)
                try:
                    job.sendall(piece)
                except OSError:
                    piece = b""
                if not piece:
                    ready.unregister(0)
                    try:
                        job.shutdown(socket.SHUT_WR)
                    except OSError:
                        pass
            if number == job.fileno():
                try:
                    piece = job.recv(65536)
                except ConnectionResetError:
                    piece = b""
                if not piece:
                    return code(first, last)
                if first.count(b"\n") < 2:
                    first += piece[:200]
                last = (last + piece)[-100:]
                while piece:
                    piece = piece[os.write(1, piece):]


if __name__ == "__main__":
    try:
        sys.exit(main())
    except BrokenPipeError:
        sys.exit(BROKE)
