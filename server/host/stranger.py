"""Makes the images of public projects that have no recipe, one at a time, as jobs ask for them.

The jobs' unit writes one datagram for each job of such a project: its name, its commit and the word of its lock files. An
image that stands is marked as used; one that is missing is made, while the limits below allow it. What is asked is a
stranger's: anything but such a datagram is passed over, and a name of ours too.
"""
import json
import os
import re
import shutil
import socket
import sys
import time
from dataclasses import dataclass
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from base import Unmade, guest_files, prepared  # noqa: E402
from machine import Size  # noqa: E402

STORE = Path("/var/lib/build-server")
OURS = STORE / "images"
IMAGES = STORE / "strangers"
# In the image, where prepare.sh puts it: it says for which packages the image is.
LOCKS = "/usr/local/lib/build-locks.py"
RECIPES = HERE.parent / "guest" / "repositories"

SIZE = Size(threads=4, memory="12G", seconds=1200)
IN_A_DAY = 12
STANDING = 8
TOGETHER = 100 * 10**9
FREE = 100 * 10**9
DAY = 86400
# How much of what the machine says goes to the journal.
SAID = 4000
LONGEST = 1000

NAME = re.compile(r"[A-Za-z0-9-]{1,39}/[A-Za-z0-9_-][A-Za-z0-9._-]{0,99}")
COMMIT = re.compile("[0-9a-f]{40}")
PACKAGES = re.compile("[0-9a-f]{64}")


@dataclass(frozen=True)
class Asked:
    """An image: of which repository, made at which commit, for which packages."""

    repository: str
    commit: str
    packages: str

    @staticmethod
    def read(said: bytes) -> "Asked | None":
        try:
            asked = Asked(**json.loads(said))
        except (ValueError, TypeError, RecursionError):
            return None
        whole = [(asked.repository, NAME), (asked.commit, COMMIT), (asked.packages, PACKAGES)]
        return asked if all(isinstance(word, str) and shape.fullmatch(word) for word, shape in whole) else None

    @property
    def image(self) -> Path:
        """Its place holds no text of a stranger's but letters, digits and the signs of a name."""
        return IMAGES / f"{self.repository.lower().replace('/', '@')}@{self.packages}.qcow2"

    @property
    def failed(self) -> Path:
        return self.image.with_suffix(".failed")

    def is_ours(self) -> bool:
        ours = [*OURS.glob("*/*.qcow2"), *RECIPES.glob("*/*.env")]
        return self.repository.lower() in {f"{path.parent.name}/{path.name.rsplit('.', 1)[0]}".lower() for path in ours}


def made_today(now: float) -> list[float]:
    try:
        times = [float(line) for line in (IMAGES / "made").read_text().split()]
    except FileNotFoundError:
        return []
    return [then for then in times if now - then < DAY]


def make_room():
    """Leaves room for one more: those used longest ago go."""
    standing = sorted(IMAGES.glob("*.qcow2"), key=lambda image: image.stat().st_mtime, reverse=True)
    together = 0
    for place, image in enumerate(standing):
        together += image.stat().st_blocks * 512
        if place >= STANDING - 1 or together > TOGETHER:
            image.unlink()


def make(asked: Asked) -> str:
    """Makes the image; says what became of it."""
    now = time.time()
    for old in IMAGES.glob("*.failed"):
        if now - old.stat().st_mtime > DAY:
            old.unlink()
    # What a stop in the middle left behind.
    for part in IMAGES.glob("*.part"):
        part.unlink()
    if asked.failed.exists():
        return "it failed within a day"
    today = made_today(now)
    if len(today) >= IN_A_DAY:
        return f"{IN_A_DAY} were made within a day"
    make_room()
    if shutil.disk_usage(IMAGES).free < FREE:
        return "the disk has too little room"
    # Counted before it begins: one that breaks off had its network too.
    (IMAGES / "made").write_text("".join(f"{then}\n" for then in [*today, now]))
    said = bytearray()

    def hear(piece: bytes):
        said.extend(piece)
        del said[:-SAID]

    part = asked.image.with_suffix(".part")
    command = ["bash", "/root/build/prepare.sh", asked.repository, asked.commit]
    try:
        prepared(command, part, SIZE, hear, ["python3", "-I", LOCKS], f"packages {asked.packages}\n".encode(), guest_files())
    except Unmade as why:
        part.unlink(missing_ok=True)
        asked.failed.touch()
        told = "".join(sign if sign.isascii() and sign.isprintable() else " " for sign in said.decode(errors="replace"))
        return f"{why}: {told}"
    part.replace(asked.image)
    return "made"


def answer(said: bytes) -> str | None:
    """What it did for one datagram; None where that asks for nothing."""
    asked = Asked.read(said)
    if not asked or asked.is_ours():
        return None
    if asked.image.exists():
        os.utime(asked.image)
        return None
    try:
        return f"{asked.repository}: {make(asked)}"
    except Exception as error:
        # The next one is another project's.
        asked.failed.touch()
        return f"{asked.repository}: {type(error).__name__}: {error}"


def main():
    # The socket that systemd holds, so what is asked while nothing runs here waits.
    asks = socket.socket(fileno=3)
    while True:
        did = answer(asks.recv(LONGEST))
        if did:
            print(did, flush=True)


if __name__ == "__main__":
    main()
