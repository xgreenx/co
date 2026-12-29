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
PACK = Path("/home/dev/main.pack")
DEV = pwd.getpwnam("dev")
SUBMODULE = "160000"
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


def lay(disk: int, length: int):
    """The pack of a new `main`, beside the checkout for next.sh."""
    os.lseek(disk, PAGE, os.SEEK_SET)
    with open(PACK, "wb") as pack:
        while length:
            piece = os.read(disk, min(length, 1 << 20))
            pack.write(piece)
            length -= len(piece)
    os.chown(PACK, DEV.pw_uid, DEV.pw_gid)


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
        if order["files"] and order.get("kind") == "main":
            lay(disk, order["files"])
        elif order["files"]:
            if order.get("kind") == "diff":
                apply(disk, order["files"])
            else:
                unpack(disk, order["files"])
                bring_in()
            code = make_own(order["command"], port)
        code = code or work(order["command"], port)
        # Such an end says nothing of the code, so the job has none.
        if out_of_memory():
            raise RuntimeError("the build server's machine ran out of memory")
    except Exception as error:
        os.write(port, f"{error}\n".encode())
        os._exit(1)
    subprocess.run(["pkill", "-KILL", "-u", "dev"])
    os.write(port, f"\n{order['word']} {code}\n".encode())


if __name__ == "__main__":
    main()
