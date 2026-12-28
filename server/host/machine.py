"""One virtual machine for one piece of work: a throwaway copy of an image, one input disk, one way out.

The machine reads its order from a disk (a page of JSON, then the files as a tar) and writes its log, then one last line,
into one serial port. The last line starts with a word that is made for this machine and that root alone reads in it, so
the work can't write it.
"""
import json
import os
import resource
import secrets
import select
import signal
import subprocess
import sys
import tempfile
import time
from dataclasses import asdict, dataclass
from pathlib import Path

PAGE = 65536
LOG_LIMIT = 50_000_000
TIMED_OUT = 124
BROKE = None


@dataclass(frozen=True)
class Order:
    """What a machine is told on its input disk."""

    word: str
    command: list[str]
    files: int
    # `tar`: the whole commit; `diff`: `git diff --binary --full-index` against the image's main.
    kind: str = "tar"
    # The disk of a kept build folder: whether it is new, and when it was taken over. Behind the files lie `times` bytes of
    # JSON: the time of each file that its branch changed.
    folder: dict | None = None


@dataclass(frozen=True)
class Folder:
    """A copy of a branch's build folder, for one machine to write."""

    disk: Path
    # When the copy's original was taken over, in nanoseconds; none for an empty disk.
    taken: int | None
    times: dict[str, int]

    def arguments(self) -> list[str]:
        # A raw file: nothing that is written into it can name another file of the server.
        return [
            "-drive", f"file={self.disk},if=none,id=folder,format=raw,cache=unsafe,discard=unmap",
            "-device", "virtio-blk-pci,drive=folder,serial=folder",
        ]


@dataclass(frozen=True)
class Size:
    threads: int
    memory: str
    seconds: int


# All machines together get what units/build.slice allows; filled ones may be more. The kernel then ends the largest.
JOB = Size(threads=4, memory="12G", seconds=1800)
BASE = Size(threads=12, memory="12G", seconds=7200)
DISK = "80G"


def used() -> str:
    """For the journal: the most memory that this unit took, with the files it wrote, and that its machine took."""
    machine = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss / 2**20
    try:
        group = Path("/proc/self/cgroup").read_text().strip().removeprefix("0::/")
        unit = f"{int(Path('/sys/fs/cgroup', group, 'memory.peak').read_text()) / 2**30:.1f}"
    except (OSError, ValueError):
        unit = "?"
    return f"memory peak {unit} GB, machine {machine:.1f} GB"


class Machine:
    def __init__(self, folder: Path, size: Size, extra: list[str]):
        self.folder, self.size, self.extra = folder, size, extra
        self.word = secrets.token_hex(24)

    def input_disk(self, command: list[str], files, kind: str, folder: Folder | None) -> Path:
        """The order and the files behind it, of `kind`. `files` yields bytes."""
        path = self.folder / "input"
        with path.open("wb") as disk:
            disk.seek(PAGE)
            length = 0
            for piece in files:
                disk.write(piece)
                length += len(piece)
            times = json.dumps(folder.times).encode() if folder else b""
            disk.write(times)
            disk.truncate(PAGE + (length + len(times) + 511) // 512 * 512 + 512)
            hung = {"taken": folder.taken, "times": len(times)} if folder else None
            order = json.dumps(asdict(Order(self.word, command, length, kind, hung))).encode()
            if len(order) >= PAGE:
                raise ValueError("the command is too long")
            disk.seek(0)
            disk.write(order)
        return path

    def copy_of(self, image: Path) -> Path:
        """Every write goes into the copy; the image is only read."""
        path = self.folder / "disk.qcow2"
        subprocess.run(
            ["qemu-img", "create", "-q", "-f", "qcow2", "-F", "qcow2", "-b", str(image.resolve(strict=True)), str(path), DISK],
            check=True, stdout=subprocess.DEVNULL,
        )
        return path

    def arguments(self, disk: Path, order: Path, folder: Folder | None) -> list[str]:
        return [
            "qemu-system-x86_64", "-machine", "q35,accel=kvm", "-cpu", "host",
            "-smp", str(self.size.threads), "-m", self.size.memory,
            "-no-user-config", "-nodefaults", "-display", "none", "-no-reboot",
            "-sandbox", "on,obsolete=deny,elevateprivileges=deny,spawn=deny,resourcecontrol=deny",
            "-device", "virtio-rng-pci",
            "-drive", f"file={disk},if=none,id=disk,format=qcow2,cache=unsafe,discard=unmap",
            "-device", "virtio-blk-pci,drive=disk,bootindex=0",
            "-drive", f"file={order},if=none,id=order,format=raw,readonly=on",
            "-device", "virtio-blk-pci,drive=order,serial=order",
            "-device", "virtio-serial-pci", "-chardev", "file,id=out,path=/dev/stdout",
            "-device", "virtserialport,chardev=out,name=build.out",
            *(folder.arguments() if folder else []),
            *self.extra,
        ]

    def run(self, image: Path, command: list[str], files, write, gone=lambda: False, shut_down=False,
            kind: str = "tar", folder: Folder | None = None) -> int | None:
        """The command's exit code, or BROKE where the machine ended without its last line.

        `write` gets the log as it comes; `gone` tells that nobody listens any longer. With `shut_down` the machine goes
        off by itself, so that its disk is whole afterwards; without, it is cut off at the last line.
        """
        order = self.input_disk(command, files, kind, folder)
        end = time.monotonic() + self.size.seconds
        with subprocess.Popen(
            self.arguments(self.copy_of(image), order, folder), stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
        ) as machine:
            try:
                code = self.listen(machine.stdout.fileno(), end, write, gone)
                if shut_down and code == 0:
                    machine.wait(120)
                if code is BROKE and not gone():
                    print("the machine broke off, qemu's end:", machine.poll(), file=sys.stderr)
                return code
            finally:
                machine.send_signal(signal.SIGKILL)

    def listen(self, port: int, end: float, write, gone) -> int | None:
        held, passed = b"", 0
        mark = f"\n{self.word} ".encode()
        while True:
            left = end - time.monotonic()
            if left <= 0:
                write(held)
                return TIMED_OUT
            if gone():
                return BROKE
            if not select.select([port], [], [], min(left, 2))[0]:
                continue
            piece = os.read(port, PAGE)
            held += piece
            at = held.find(mark)
            if at >= 0 and held.endswith(b"\n") and held.count(b"\n", at + 1):
                self.pass_on(held[:at], passed, write)
                return int(held[at + len(mark):].split()[0])
            if not piece:
                write(held)
                return BROKE
            # What may be the start of the last line stays here until the next piece.
            keep = 0 if at < 0 else len(held) - at
            keep = max(keep, len(mark) - 1)
            free, held = held[:-keep], held[-keep:]
            passed = self.pass_on(free, passed, write)

    @staticmethod
    def pass_on(piece: bytes, passed: int, write) -> int:
        if passed < LOG_LIMIT:
            write(piece[: LOG_LIMIT - passed])
            if passed + len(piece) >= LOG_LIMIT:
                write(b"\nthe log is cut here: it is longer than 50 MB\n")
        return passed + len(piece)


def folder() -> tempfile.TemporaryDirectory:
    return tempfile.TemporaryDirectory(dir="/var/tmp")
