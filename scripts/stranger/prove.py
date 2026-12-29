#!/usr/bin/env python3
"""Goes a stranger's way on a Mac: from the program alone and an empty folder to a reviewed change on the main branch.

    prove.py <program>    exits 0 when the change is on the main branch, else 1 at the first step that failed

The program and all it starts run under `sandbox.sb`, with a new home, no network, no `gh` and nothing of the user's own
home. `co start` alone runs outside, since it refuses whom a sandbox holds; the member that it becomes is inside. Two
members do the work: a developer takes the first task's row, commits, opens the change and merges it, a reviewer gives
the verdict. The developer's own verdict must not count. It prints how long each step took, in the summary of a GitHub job
too.

co keeps its state below the home that the user database names, so the user may have no company yet.
"""

from __future__ import annotations

import contextlib
import os
import pwd
import shlex
import shutil
import socket
import subprocess
import sys
import tempfile
import time
from collections.abc import Callable, Iterator
from pathlib import Path

PROFILE = Path(__file__).resolve().with_name("sandbox.sb")
# The user's home, as co finds it whatever $HOME says, and the folders co makes there.
USER = Path(pwd.getpwuid(os.getuid()).pw_dir).resolve()
KEPT = ".cache/co", ".local/state/co"
# Where people install what macOS lacks. A stranger may have neither.
INSTALLED = "/opt/homebrew", "/usr/local"
# Where a stranger's commands are found.
PATH = "/usr/bin:/bin:/usr/sbin:/sbin"
# One command, and the work of both members.
CALL, WORK = 120, 300
# How many seconds a merge without the reviewer's verdict is tried for. A merge waits for the change's check too, so the
# first refusal may be of that.
REFUSED = 10
TASK, ROW, CHANGE = "T-0001", "First", "C-0001"

# Nobody may be there to end a member after the proof, so its waits end with the home.
WAITS = 'waits() { [ -e %s ] || exit 1; sleep "$1"; }\n'
# Each member's own commands. `co start` may give a member no variable, so the paths stand in the text. A file in the
# home tells the other one to go on.
DEVELOPER = """
{co} take {task} {row}
git worktree add -b first-change {home}/developer main
cd {home}/developer
echo 'Our first change.' > first.txt
git add first.txt
git commit -m 'The first change'
git rev-parse HEAD > {home}/head.new
echo 'Our first change.' | {co} change open {task} --body-file -
{co} verdict {task} {change} approve --sha "$(cat {home}/head.new)" || echo 'an author has no verdict'
for _ in $(seq {refused}); do
  if {co} change merge {change}; then
    echo 'the change was merged without a verdict of its reviewer' >&2
    exit 1
  fi
  waits 1
done
mv {home}/head.new {home}/opened
until [ -e {home}/reviewed ]; do waits 0.2; done
# Until its check has passed.
until {co} change merge {change}; do waits 1; done
"""
REVIEWER = """
until [ -e {home}/opened ]; do waits 0.2; done
head=$(cat {home}/opened)
git show --stat "$head"
{co} verdict {task} {change} approve --sha "$head"
touch {home}/reviewed
"""


class Failed(Exception):
    """A step did not do what a stranger needs of it."""


class Stranger:
    """A new home on this Mac with the program in it, and the sandbox that holds all it starts."""

    def __init__(self, home: Path, program: Path) -> None:
        self.home = home
        self.company = home / "company"
        self.co = home / "co"
        self.daemon: subprocess.Popen[bytes] | None = None
        self.company.mkdir()
        shutil.copy(program, self.co)
        self.co.chmod(0o755)
        (home / "tmp").mkdir()

    def held(self, *argv: str | Path) -> list[str]:
        """The command as the sandbox holds it."""
        given = ["-D", f"HOME={self.home}", "-D", f"USER={USER}"]
        return ["/usr/bin/sandbox-exec", *given, "-f", str(PROFILE), *map(str, argv)]

    def begin(self, *argv: str | Path, log: str) -> subprocess.Popen[bytes]:
        """Starts a command in the company's folder. What it prints goes to a file of the home."""
        env = {
            "HOME": str(self.home),
            "PATH": PATH,
            "TMPDIR": str(self.home / "tmp"),
            "LANG": "en_US.UTF-8",
        }
        with (self.home / log).open("ab") as out:
            return subprocess.Popen(
                argv, cwd=self.company, env=env, stdin=subprocess.DEVNULL, stdout=out, stderr=out, start_new_session=True
            )

    def run(self, *argv: str | Path) -> str:
        """Runs a command to its end and gives what it printed."""
        log = self.home / "command.log"
        log.unlink(missing_ok=True)
        said = shlex.join(["co" if part == self.co else str(part) for part in argv])
        process = self.begin(*self.held(*argv), log=log.name)
        try:
            code = process.wait(CALL)
        except subprocess.TimeoutExpired:
            process.kill()
            raise Failed(f"`{said}` did not end within {CALL} seconds:\n{self.read(log.name)}") from None
        if code != 0:
            raise Failed(f"`{said}` ended with {code}:\n{self.read(log.name)}")
        return self.read(log.name)

    def refused(self, *argv: str | Path) -> None:
        """Fails unless this Mac runs the command and the sandbox does not."""
        if subprocess.run([str(part) for part in argv], stdin=subprocess.DEVNULL, capture_output=True, timeout=CALL).returncode:
            raise Failed(f"`{argv[0]}` fails without the sandbox too, so it proves nothing of it")
        try:
            self.run(*argv)
        except Failed:
            return
        raise Failed(f"the sandbox let `{shlex.join(map(str, argv))}` through")

    def read(self, log: str) -> str:
        path = self.home / log
        return path.read_text(errors="replace").strip() if path.exists() else ""

    # The steps, in their order.

    def closed(self) -> None:
        with socket.create_server(("127.0.0.1", 0)) as server:
            self.refused("/usr/bin/nc", "-z", "-w", "5", "127.0.0.1", str(server.getsockname()[1]))
        if gh := shutil.which("gh"):
            self.refused(gh, "--version")
        with tempfile.NamedTemporaryFile(prefix="stranger-", dir=USER) as file:
            self.refused("/bin/cat", file.name)
            self.refused("/usr/bin/touch", file.name)
        for folder in filter(os.path.isdir, INSTALLED):
            self.refused("/bin/ls", folder)
        for name, value in ("user.name", "A Stranger"), ("user.email", "stranger@example.com"):
            self.run("git", "config", "--global", name, value)

    def starts(self) -> None:
        print(self.run(self.co, "--version"))

    def makes_a_company(self) -> None:
        self.run(self.co, "init")
        self.run("git", "rev-parse", "--verify", "main^{commit}")
        # The first program has no settings beside it.
        self.co = self.company / "bin" / "co"

    def serves_the_first_task(self) -> None:
        self.daemon = self.begin(*self.held(self.co, "daemon"), log="daemon.log")
        until = time.monotonic() + CALL
        while True:
            try:
                listed = self.run(self.co, "task", "list")
                break
            except Failed:
                if self.daemon.poll() is not None or time.monotonic() > until:
                    raise
                time.sleep(0.2)
        if TASK not in listed:
            raise Failed(f"`co task list` names no {TASK}:\n{listed}")

    def launches_two_members(self) -> None:
        words = {"home": self.home, "co": self.co, "task": TASK, "row": ROW, "change": CHANGE, "refused": REFUSED}
        for role, work in ("reviewer", REVIEWER), ("developer", DEVELOPER):
            log, ended = self.home / f"{role}.log", self.home / f"{role}.ended"
            script = self.home / f"{role}.sh"
            script.write_text(
                f"exec > {log} 2>&1\ntrap 'echo $? > {ended}.new; mv {ended}.new {ended}' EXIT\n"
                + WAITS % self.co
                + "set -eux\n"
                + work.format(**words)
            )
            # It may stay until its member ends, or leave the member to the daemon.
            self.begin(self.co, "start", role, "--", *self.held("/bin/sh", script), log=f"start-{role}.log")

    def merges_a_reviewed_change(self) -> None:
        until = time.monotonic() + WORK
        waits = {"developer", "reviewer"}
        while waits:
            for role in sorted(waits):
                if code := self.read(f"{role}.ended"):
                    waits.remove(role)
                    if code != "0":
                        raise Failed(f"the {role} ended with {code}")
            if self.daemon is None or self.daemon.poll() is not None:
                raise Failed("the daemon ended")
            if time.monotonic() > until:
                raise Failed(f"no end of the {' and the '.join(sorted(waits))} within {WORK} seconds")
            time.sleep(0.2)
        head = self.read("opened")
        self.run("git", "merge-base", "--is-ancestor", head, "main")

    def logs(self) -> str:
        names = ["daemon", "start-developer", "developer", "start-reviewer", "reviewer"]
        return "\n".join(f"--- {name}\n{said}" for name in names if (said := self.read(f"{name}.log")))

    def end(self) -> None:
        """Ends the daemon, and with it the members that it launched."""
        if self.daemon is not None and self.daemon.poll() is None:
            self.daemon.terminate()
            try:
                self.daemon.wait(10)
            except subprocess.TimeoutExpired:
                self.daemon.kill()


def tell(line: str) -> None:
    print(line, flush=True)
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with Path(summary).open("a") as out:
            out.write(line + "\n")


@contextlib.contextmanager
def emptied_home() -> Iterator[Path]:
    """A folder in the user's home for one stranger, removed as far as it can be."""
    home = Path(tempfile.mkdtemp(prefix="stranger-", dir=USER))
    try:
        yield home
    finally:
        shutil.rmtree(home, ignore_errors=True)


def prove(program: Path) -> bool:
    """Goes every step with `program`, up to the first that fails."""
    kept = [USER / folder for folder in KEPT]
    if there := [str(folder) for folder in kept if folder.exists()]:
        tell(f"- **not begun:** this user has a company already, in {' and '.join(there)}")
        return False
    for folder in kept:
        folder.parent.mkdir(parents=True, exist_ok=True)
    # `co init` makes a company below the user's home alone.
    with emptied_home() as home:
        stranger = Stranger(home, program)
        steps: list[tuple[str, Callable[[], None]]] = [
            ("the sandbox has no network, no `gh`, nothing installed and no file of the user", stranger.closed),
            ("the program starts", stranger.starts),
            ("`co init` makes a company of an empty folder", stranger.makes_a_company),
            ("`co daemon` serves the first task", stranger.serves_the_first_task),
            ("`co start` launches two members", stranger.launches_two_members),
            ("a change is merged once it is reviewed", stranger.merges_a_reviewed_change),
        ]
        began = time.monotonic()
        try:
            for name, step in steps:
                since = time.monotonic()
                try:
                    step()
                except (Failed, OSError, subprocess.SubprocessError) as why:
                    tell(f"- **stopped after {(time.monotonic() - began) / 60:.1f} minutes:** {name}")
                    print(f"{why}\n{stranger.logs()}", flush=True)
                    return False
                tell(f"- {name}: {time.monotonic() - since:.1f} s")
        finally:
            stranger.end()
            for folder in kept:
                shutil.rmtree(folder, ignore_errors=True)
        tell(f"- **from an empty folder to a merged change:** {(time.monotonic() - began) / 60:.1f} minutes")
    return True


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    sys.exit(0 if prove(Path(sys.argv[1])) else 1)
