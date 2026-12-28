"""In the machine: puts the job's files into the checkout, runs the command as `dev`, writes the log and the end.

Runs once, as root, where a disk named `order` hangs on the machine; then the machine goes off.
"""
import contextlib
import json
import os
import pwd
import shutil
import subprocess
import time
from pathlib import Path

PAGE = 65536
DISK = "/dev/disk/by-id/virtio-order"
PORT = "/dev/virtio-ports/build.out"
CHECKOUT = Path("/home/dev/checkout")
NEW = Path("/home/dev/new")
DEV = pwd.getpwnam("dev")
SUBMODULE = "160000"
# The disk of the branch's build folder, and where it hangs.
FOLDER = "/dev/disk/by-id/virtio-folder"
KEPT = Path("/home/dev/folder")
OWN = Path("/usr/local/lib/build-job.sh")
# How that script ends where the image lacks what the job's files need.
LACKING = 75


def start(command: list[str], **more) -> subprocess.Popen:
    """Starts it as `dev`, with the variables of the image alone."""
    lines = Path("/etc/build-environment").read_text().splitlines()
    return subprocess.Popen(
        command, cwd=CHECKOUT, user=DEV.pw_uid, group=DEV.pw_gid, extra_groups=[],
        env=dict(line.split("=", 1) for line in lines if line), start_new_session=True, **more,
    )


def must(command: list[str], **more) -> bytes:
    done = start(command, stdout=subprocess.PIPE, **more)
    answer = done.communicate()[0]
    if done.returncode:
        raise RuntimeError(f"{command[0]} {command[1]} failed in the build server's machine")
    return answer


def unpack(disk: int, length: int):
    os.lseek(disk, PAGE, os.SEEK_SET)
    NEW.mkdir()
    os.chown(NEW, DEV.pw_uid, DEV.pw_gid)
    tar = start(["tar", "-x", "-C", str(NEW), "--no-same-owner"], stdin=subprocess.PIPE)
    with tar.stdin:
        while length:
            piece = os.read(disk, min(length, 1 << 20))
            tar.stdin.write(piece)
            length -= len(piece)
    if tar.wait():
        raise RuntimeError("the files are no whole tar")


def bring_in():
    """The checkout holds the job's files afterwards, committed. A file that is equal keeps its time, so cargo builds
    nothing anew for it."""
    for entry in must(["git", "ls-files", "-s", "-z"], stdin=subprocess.DEVNULL).split(b"\0"):
        kind, _, name = entry.partition(b"\t")
        if name and not kind.startswith(SUBMODULE.encode()) and not os.path.lexists(os.fsencode(NEW) + b"/" + name):
            gone = os.fsencode(CHECKOUT) + b"/" + name
            os.unlink(gone)
            # A folder left empty goes too, as git has it: a test may make it itself. This ends at the first that holds more.
            with contextlib.suppress(OSError):
                os.removedirs(os.path.dirname(gone))
    must(["rsync", "-rlpc", f"{NEW}/", f"{CHECKOUT}/"], stdin=subprocess.DEVNULL)
    must(["git", "add", "-A"], stdin=subprocess.DEVNULL)
    must(["git", "commit", "-q", "--allow-empty", "--no-verify", "-m", "job"], stdin=subprocess.DEVNULL)
    shutil.rmtree(NEW)


def apply(disk: int, length: int):
    """The checkout, which holds the image's main, takes the job's difference against it, committed. A file it leaves
    alone keeps its time, so cargo builds nothing anew for it."""
    os.lseek(disk, PAGE, os.SEEK_SET)
    git = start(["git", "apply", "--index", "--whitespace=nowarn", "-"], stdin=subprocess.PIPE)
    with git.stdin:
        while length:
            piece = os.read(disk, min(length, 1 << 20))
            git.stdin.write(piece)
            length -= len(piece)
    if git.wait():
        raise RuntimeError("the difference does not apply to the main of the build server's image")
    must(["git", "commit", "-q", "--allow-empty", "--no-verify", "-m", "job"], stdin=subprocess.DEVNULL)


def set_back(kept: Path, taken: int):
    """No time in the folder `kept` lies after `taken`, when it was taken over. A job may have dated what it built into the
    future, where it would pass for fresh for good."""
    for place, _, names in os.walk(kept):
        for path in (place, *(os.path.join(place, name) for name in names)):
            if os.lstat(path).st_mtime_ns > taken:
                os.utime(path, ns=(taken, taken), follow_symlinks=False)


def date(times: dict[str, int]):
    """Each file of the checkout that the branch ever changed gets the time at which its content came."""
    for name, came in times.items():
        path, place = CHECKOUT / name, CHECKOUT
        # The nearest folder that stands. Behind a link lies another file, with a time of its own.
        for part in Path(name).parts:
            if (place / part).is_symlink() or not (place / part).is_dir():
                break
            place /= part
        if place == path.parent and os.path.lexists(path):
            os.utime(path, ns=(came, came), follow_symlinks=False)
        else:
            # The file is gone. A build script may watch its folder, which a fresh checkout has with the image's time.
            os.utime(place, ns=(max(came, place.stat().st_mtime_ns),) * 2)


def told(disk: int, at: int, length: int) -> dict[str, int]:
    """The times of the files, as the server wrote them behind the job's files."""
    said = os.pread(disk, length, at)
    while len(said) < length:
        piece = os.pread(disk, length - len(said), at + len(said))
        if not piece:
            raise RuntimeError("the build server's order ends before its times")
        said += piece
    return json.loads(said)


def hang(disk: int, at: int, folder: dict):
    """The branch's build folder over the image's, which stays below it, and the times by which cargo builds what changed
    since that folder was built, and nothing else."""
    if folder["taken"] is None:
        subprocess.run(["mkfs.ext4", "-q", FOLDER], check=True)
    KEPT.mkdir()
    subprocess.run(["mount", "-o", "nosuid,nodev,noatime,discard", FOLDER, str(KEPT)], check=True)
    if folder["taken"] is not None:
        set_back(KEPT, folder["taken"])
    target = CHECKOUT / "target"
    if target.is_symlink():
        raise RuntimeError("the job's files make a link of the build folder")
    for part in (KEPT / "up", KEPT / "work", target):
        part.mkdir(exist_ok=True)
        os.chown(part, DEV.pw_uid, DEV.pw_gid)
    options = f"nosuid,nodev,lowerdir={target},upperdir={KEPT}/up,workdir={KEPT}/work"
    subprocess.run(["mount", "-t", "overlay", "overlay", "-o", options, str(target)], check=True)
    date(told(disk, at, folder["times"]))


def shell_code(code: int) -> int:
    return code if code >= 0 else 128 - code


def make_own(command: list[str], port: int) -> int:
    """Makes anew what the repository builds outside git, from the job's files in place of `main`'s."""
    if not OWN.exists():
        return 0
    made = start(
        ["bash", "-euo", "pipefail", str(OWN), *command],
        stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
    )
    log = made.communicate()[0]
    if made.returncode:
        os.write(port, log[-PAGE:])
    if made.returncode == LACKING:
        raise RuntimeError("the build server's image lacks what these files need")
    return shell_code(made.returncode)


def work(command: list[str], port: int) -> int:
    try:
        job = start(command, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    except OSError as error:
        os.write(port, f"{command[0]}: {error.strerror}\n".encode())
        return 127
    log = job.stdout.fileno()
    os.set_blocking(log, False)
    while True:
        # What it started may outlive the command and hold its output open: read until it is quiet.
        over = job.poll() is not None
        try:
            piece = os.read(log, PAGE)
        except BlockingIOError:
            if over:
                break
            time.sleep(0.05)
            continue
        if not piece:
            break
        while piece:
            piece = piece[os.write(port, piece):]
    return shell_code(job.wait())


def out_of_memory() -> bool:
    """Whether Linux killed a program here for want of memory."""
    counts = dict(line.split() for line in Path("/proc/vmstat").read_text().splitlines())
    return counts["oom_kill"] != "0"


def main():
    disk = os.open(DISK, os.O_RDONLY)
    order = json.loads(os.read(disk, PAGE).rstrip(b"\0"))
    port = os.open(PORT, os.O_WRONLY)
    try:
        code = 0
        # A machine that only tries its image gets no files.
        if order["files"]:
            if order.get("kind") == "diff":
                apply(disk, order["files"])
            else:
                unpack(disk, order["files"])
                bring_in()
            if order.get("folder"):
                hang(disk, PAGE + order["files"], order["folder"])
            code = make_own(order["command"], port)
        code = code or work(order["command"], port)
        # Such an end says nothing of the code, so the job has none.
        if out_of_memory():
            raise RuntimeError("the build server's machine ran out of memory")
    except Exception as error:
        os.write(port, f"{error}\n".encode())
        os._exit(1)
    subprocess.run(["pkill", "-KILL", "-u", "dev"])
    if order.get("folder"):
        # The machine is cut off at its last line.
        os.sync()
    os.write(port, f"\n{order['word']} {code}\n".encode())


if __name__ == "__main__":
    main()
