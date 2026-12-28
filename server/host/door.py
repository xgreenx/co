"""What the user `job` gets for any ssh call: its input goes to a job, the job's answer comes back.

While every place is taken the call waits, in the order of arrival: `waits <calls before this one>` at once and each minute.
Exit status: the command's own from the last line, which carries the word of the first; 75 where the server takes no job,
70 where the job broke off.
"""
import fcntl
import os
import re
import select
import socket
import sys
import time
from pathlib import Path

FULL, BROKE = 75, 70
PLACES = 12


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
    start = re.match(rb"(?:base (?:[0-9a-f]{40}|none)(?: built (?:[0-9a-f]{40}|none))?\n)?started \d+ ([0-9a-f]{32})\n", first)
    end = start and re.search(rb"\nended " + start[1] + rb" (\d+) \d+\n\Z", last)
    return min(int(end[1]), 255) if end else BROKE


def main() -> int:
    row = Row(Path("/run/build-row"))
    if not row.wait(1):
        return BROKE
    job = socket.socket(socket.AF_UNIX)
    job.settimeout(5)
    try:
        job.connect("/run/build-job.sock")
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
