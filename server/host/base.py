"""Makes the image of one repository anew, in one of two ways, and tries it once.

In full: Ubuntu's own cloud image, prepared by guest/prepare.sh. By a step: the last full image, whose checkout guest/next.sh
brings to `main` and builds. Steps are for a repository with a <name>.build.sh, over an image made with the files of guest/ as
they are now, and each starts from the full one, so nothing gathers from step to step. The first image of a day is made in
full; where that fails, or another image is being made, steps go on from the older one. Where a step fails, the image is made
in full.

usage: base.py <owner>/<name>. Does nothing where the image that stands holds `main` as it is now, or where all was tried
today with it: one that fails waits for a new commit, new files or the next day, and keeps no other image waiting. A repository
without an image is tried at each look. The new image takes the old one's place only after a job's machine started from it.
"""
import fcntl
import hashlib
import io
import json
import re
import subprocess
import sys
import tarfile
import time
from pathlib import Path

from machine import BASE, JOB, Machine, Size, folder, used

HERE = Path(__file__).resolve().parent
STORE = Path("/var/lib/build-server")
UBUNTU = "https://cloud-images.ubuntu.com/noble/current/"
IMAGE = "noble-server-cloudimg-amd64.img"
KEYS = "/usr/share/keyrings/ubuntu-cloudimage-keyring.gpg"
NETWORK = ["-netdev", "user,id=net,ipv6=off", "-device", "virtio-net-pci,netdev=net"]

# cloud-init runs this as root: it unpacks the order's files and runs its command.
FIRST_START = """
import json, os, subprocess
disk = os.open("/dev/disk/by-id/virtio-order", os.O_RDONLY)
order = json.loads(os.read(disk, 65536).rstrip(b"\\0"))
os.lseek(disk, 65536, os.SEEK_SET)
os.mkdir("/root/build")
subprocess.run(["tar", "-x", "-C", "/root/build"], stdin=disk, check=True)
port = os.open("/dev/virtio-ports/build.out", os.O_WRONLY)
code = subprocess.run(order["command"], stdin=subprocess.DEVNULL, stdout=port, stderr=port).returncode
subprocess.run(["rm", "-r", "/root/build"])
os.sync()
os.write(port, f"\\n{order['word']} {code}\\n".encode())
subprocess.run(["systemctl", "poweroff"])
"""


def say(piece: bytes):
    sys.stdout.buffer.write(piece)
    sys.stdout.buffer.flush()


def ubuntu(place: Path) -> Path:
    """Ubuntu's image, checked against the list that Ubuntu signs."""
    for name in ("SHA256SUMS", "SHA256SUMS.gpg", IMAGE):
        subprocess.run(["curl", "-fsS", "--retry", "3", "-o", str(place / name), UBUNTU + name], check=True)
    subprocess.run(["gpgv", "--keyring", KEYS, "SHA256SUMS.gpg", "SHA256SUMS"], cwd=place, check=True)
    line = next(l for l in (place / "SHA256SUMS").read_text().splitlines() if l.endswith(f"*{IMAGE}"))
    subprocess.run(["sha256sum", "-c", "-"], cwd=place, input=line + "\n", text=True, check=True)
    return place / IMAGE


def seed(place: Path) -> Path:
    """The disk on which cloud-init finds what to do at the first start."""
    (place / "user-data").write_text(
        "#cloud-config\n" + json.dumps({"runcmd": [["python3", "-I", "-c", FIRST_START]]})
    )
    (place / "meta-data").write_text(json.dumps({"instance-id": "base", "local-hostname": "build"}))
    subprocess.run(["cloud-localds", "seed.img", "user-data", "meta-data"], cwd=place, check=True)
    return place / "seed.img"


def guest_files() -> list[bytes]:
    whole = io.BytesIO()
    with tarfile.open(fileobj=whole, mode="w") as tar:
        tar.add(HERE.parent / "guest", arcname=".")
    return [whole.getvalue()]


def state(repository: str) -> tuple[str, str, str]:
    """What an image is made of: `main`'s commit, its files of guest/, and the day, for Ubuntu's own updates."""
    main = subprocess.run(
        ["git", "ls-remote", "--exit-code", f"https://github.com/{repository}", "refs/heads/main"],
        check=True, capture_output=True, text=True, timeout=60, env={"PATH": "/usr/bin:/bin", "GIT_TERMINAL_PROMPT": "0"},
    ).stdout.split()[0]
    files = hashlib.sha256()
    guest = HERE.parent / "guest"
    for path in sorted([*guest.glob("*.*"), *guest.glob(f"repositories/{repository}.*")]):
        files.update(f"{path} ".encode() + hashlib.sha256(path.read_bytes()).digest())
    return main, files.hexdigest(), time.strftime("%F", time.gmtime())


class Unmade(Exception):
    """Why there is no new image."""


def prepared(
    command: list[str], made: Path, size: Size, hear, tries: list[str], says: bytes, start: Path | None = None,
) -> re.Match:
    """Makes the image `made` by `command`, with a network: from Ubuntu's as root, or from the standing image `start` as
    `dev`. Then starts a job's machine from it, without one: `tries` has to print a line that begins as the pattern
    `says`, which is given back."""
    with folder() as place:
        place = Path(place)
        if start:
            code = Machine(place, size, NETWORK).run(start, command, [], hear, shut_down=True)
        else:
            first = ["-drive", f"file={seed(place)},if=virtio,format=raw,readonly=on"]
            code = Machine(place, size, NETWORK + first).run(ubuntu(place), command, guest_files(), hear, shut_down=True)
        print(used())
        if code != 0:
            raise Unmade(f"the preparation ended with {code}")
        subprocess.run(["qemu-img", "convert", "-f", "qcow2", "-O", "qcow2", str(place / "disk.qcow2"), str(made)], check=True)
    made.chmod(0o444)
    with folder() as place:
        told = []

        def heard(piece: bytes):
            told.append(piece)
            hear(piece)

        code = Machine(Path(place), JOB, ["-nic", "none"]).run(made, tries, [], heard)
    line = re.search(rb"^" + says, b"".join(told), re.M)
    if code != 0 or not line:
        raise Unmade(f"no job starts from the new image ({code})")
    return line


def lay(link: Path, image: Path):
    """`link` names `image` from here on, and at each moment before it one that stands."""
    new = link.with_name(f"{link.name}.new")
    new.symlink_to(image.name)
    new.replace(link)


def said(file: Path) -> list[str]:
    """The words of a file; none where it is not there."""
    return file.read_text().split() if file.exists() else []


def main(repository: str):
    link = STORE / "images" / f"{repository}.qcow2"
    link.parent.mkdir(exist_ok=True)
    main, files, day = state(repository)
    # The last image that was made in full, with the files and the day it was made of beside it; and what was tried last.
    full, tried = link.with_suffix(".full"), link.with_suffix(".state")
    whole = full.resolve()
    made_of, failed = said(whole.with_suffix(".recipe")), said(tried)
    is_new = made_of == [files, day] or failed[1:] == [files, day]
    held = said(link.resolve().with_suffix(".commit")) if link.exists() else []
    if is_new and (held == [main] or link.exists() and failed == [main, files, day]):
        return
    made = link.with_name(f"{link.stem}.{int(time.time())}.qcow2")
    builds = HERE.parent / "guest" / "repositories" / f"{repository}.build.sh"
    may_step = builds.exists() and made_of[:1] == [files]
    # A new `main` that only a full making brings waits for its turn. Any other full making leaves it to the next look.
    waits = not may_step and held != [main]
    failures = []

    def make(command: list[str], start: Path | None = None) -> bool:
        """Makes it, with the commit of main that lies in it beside it: job.py tells that to a caller that sends a
        difference against it."""
        try:
            line = prepared(
                command, made, BASE, say, ["git", "log", "-1", "--format=%H %cI"], rb"([0-9a-f]{40}) ", start=start,
            )
        except (Unmade, subprocess.SubprocessError) as why:
            made.unlink(missing_ok=True)
            print(f"{repository}: no {'step' if start else 'full image'}: {why}", flush=True)
            failures.append(why)
            return False
        made.with_suffix(".commit").write_text(line[1].decode() + "\n")
        return True

    def step() -> bool:
        return make(["bash", "/usr/local/lib/build-next.sh"], whole)

    def in_full() -> bool:
        nonlocal files, day
        # One at a time: it takes long, and as much memory as a job. A step waits for none.
        with (STORE / "images" / "turn").open("w") as turn:
            try:
                fcntl.flock(turn, fcntl.LOCK_EX if waits or failures else fcntl.LOCK_EX | fcntl.LOCK_NB)
            except BlockingIOError:
                # A step that fails after this has it made after all, and then it waits.
                ways.extend([in_full] if steps else [])
                return False
            # It may have waited past midnight. `main` stays the one of this look: a newer one has had no step yet.
            _, files, day = state(repository)
            if not make(["bash", "/root/build/prepare.sh", repository]):
                tried.write_text(f"{main} {files} {day}")
                return False
        made.with_suffix(".recipe").write_text(f"{files} {day}")
        lay(full, made)
        return True

    steps = [step] if may_step and held != [main] else []
    ways = [*steps, in_full] if is_new else [in_full, *steps]
    if not any(way() for way in ways):
        if failures:
            sys.exit(f"{repository}: the image before it stays")
        return
    lay(link, made)
    # A job may have opened the one before, and each step starts from the full one; older ones go.
    stays = full.resolve()
    others = [image for image in sorted(link.parent.glob(f"{link.stem}.*.qcow2")) if image.resolve() != stays]
    for old in others[:-2]:
        for file in (old, old.with_suffix(".commit"), old.with_suffix(".recipe")):
            file.unlink(missing_ok=True)


if __name__ == "__main__":
    main(sys.argv[1])
