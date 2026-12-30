#!/usr/bin/env python3
"""What the proof makes of a `co` that does its part, and of one that does not. A shell script plays `co`.

python3 -I scripts/stranger/prove_test.py    on a Mac, outside any sandbox
"""

import contextlib
import importlib.util
import io
import os
import subprocess
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("prove", HERE / "prove.py")
prove = importlib.util.module_from_spec(spec)
spec.loader.exec_module(prove)

# macOS's own `git` looks up the one of Xcode anew for each new home, which takes many seconds on a busy Mac. The proofs
# here take that one at once. With `xcrun_nocache` this look-up would be slow too.
FOUND = subprocess.run(
    ["/usr/bin/xcrun", "--find", "git"],
    env={name: value for name, value in os.environ.items() if name != "xcrun_nocache"},
    check=True,
    capture_output=True,
    text=True,
)
GIT = Path(FOUND.stdout.strip()).parent

PARTS = {
    "--version": "echo 'co, a stand-in'",
    "init": "git init -q -b main && git commit -q --allow-empty -m 'The company' && mkdir bin && cp \"$0\" bin/co",
    # Like co, it answers from the company's program alone, and once the daemon serves.
    "task": "[ \"$0\" = \"$home/company/bin/co\" ] && [ -e \"$home/serves\" ] && echo 'T-0001 The first task'",
    "daemon": 'touch "$home/serves"; exec sleep 600',
    # Like co, it refuses whom a sandbox holds: macOS starts no sandbox in one.
    "start": '/usr/bin/sandbox-exec -p "(version 1)(allow default)" /usr/bin/true || exit 3; export ROLE="$2"; shift 3; exec "$@"',
    "take": 'touch "$home/taken"',
    # Like co, it opens a change for a member of the task alone.
    "open": '[ -e "$home/taken" ]',
    "verdict": '[ "$ROLE" = reviewer ] && touch "$home/approved"',
    "merge": '[ -e "$home/approved" ] && git -C "$home/company" merge -q --ff-only first-change',
}


class Proof(unittest.TestCase):
    # What an earlier company of the user left in the home.
    kept: tuple[str, ...] = ()

    def goes(self, **other: str) -> tuple[bool, str]:
        """Whether the proof passes with a `co` whose parts are `PARTS` but for `other`, and what it prints."""
        cases = "\n".join(f"{name}) {does} ;;" for name, does in {**PARTS, **other}.items())
        text = f'#!/bin/sh\nhome=$HOME\n[ "$1" = change ] && shift\ncase "$1" in\n{cases}\n*) exit 2 ;;\nesac\n'
        with tempfile.TemporaryDirectory() as folder, contextlib.redirect_stdout(io.StringIO()) as said:
            program = Path(folder) / "co"
            program.write_text(text)
            # The job's summary is the proof's own.
            self.user = Path(folder).resolve() / "user"
            self.user.mkdir()
            for kept in self.kept:
                (self.user / kept).mkdir(parents=True)
            with (
                mock.patch.dict(os.environ),
                mock.patch.object(prove, "PATH", f"{GIT}:{prove.PATH}"),
                mock.patch.object(prove, "REFUSED", 1),
                mock.patch.object(prove, "USER", self.user),
            ):
                os.environ.pop("GITHUB_STEP_SUMMARY", None)
                passed = prove.prove(program)
        return passed, said.getvalue()

    def stops(self, step: str, why: str, **other: str) -> None:
        passed, said = self.goes(**other)
        self.assertFalse(passed, said)
        self.assertRegex(said, rf"stopped after .*{step}")
        self.assertIn(why, said)

    def test_a_reviewed_change_reaches_main(self) -> None:
        passed, said = self.goes()
        self.assertTrue(passed, said)
        self.assertIn("from an empty folder to a merged change", said)

    def test_a_command_that_is_missing_is_named(self) -> None:
        self.stops("makes a company", "`co init` ended with 2", init="exit 2")

    def test_a_merge_before_the_review_is_found(self) -> None:
        self.stops("once it is reviewed", "merged without a verdict of its reviewer",
                   merge='git -C "$home/company" merge -q --ff-only first-change')

    def test_a_verdict_of_the_author_that_counts_is_found(self) -> None:
        self.stops("once it is reviewed", "merged without a verdict of its reviewer", verdict='touch "$home/approved"')

    def test_a_merge_that_moves_nothing_is_found(self) -> None:
        self.stops("once it is reviewed", "merge-base", merge='[ -e "$home/approved" ]')

    def test_a_daemon_that_ends_is_found(self) -> None:
        # It ends once it answered, so that the proof is past the step that asks it first.
        self.stops(
            "once it is reviewed",
            "the daemon ended",
            daemon='touch "$home/serves"; until [ -e "$home/answered" ]; do sleep 0.1; done; echo gone',
            task=PARTS["task"] + ' && touch "$home/answered"',
        )

    def test_a_first_task_that_is_missing_is_found(self) -> None:
        self.stops("serves the first task", "names no T-0001", task="echo none")

    def test_a_user_with_a_company_is_left_alone(self) -> None:
        self.kept = (".local/state/co",)
        passed, said = self.goes()
        self.assertFalse(passed, said)
        self.assertRegex(said, "not begun.*has a company already")

    def test_no_member_outlives_the_proof(self) -> None:
        # The developer ends at once, and the reviewer waits for it.
        self.stops("once it is reviewed", "the developer ended with", open="exit 7")
        until = time.monotonic() + 10
        while subprocess.run(["pgrep", "-f", "/user/stranger-.*/reviewer.sh"], stdout=subprocess.DEVNULL).returncode == 0:
            self.assertLess(time.monotonic(), until, "the reviewer still waits")
            time.sleep(0.2)

    def test_an_open_sandbox_is_found(self) -> None:
        with tempfile.TemporaryDirectory() as folder:
            profile = Path(folder) / "open.sb"
            for rules, let in (
                ("", "the sandbox let `/usr/bin/nc"),
                ("(deny network*)(deny process-exec* (regex #\"/gh$\"))", "the sandbox let `/bin/cat"),
                (
                    "(deny network*)(deny process-exec* (regex #\"/gh$\"))"
                    '(deny file-read-data file-write* (subpath (param "USER")))'
                    '(allow file-read* file-write* (subpath (param "HOME")))',
                    "the sandbox let `/bin/ls",
                ),
            ):
                profile.write_text(f"(version 1)(allow default){rules}")
                with self.subTest(let), mock.patch.object(prove, "PROFILE", profile):
                    self.stops("no network", let)


if __name__ == "__main__":
    unittest.main()
