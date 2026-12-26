"""What a job can make of its own end. A stand-in for qemu plays the machine.

python3 -I server/end_test.py
"""
import importlib.util
import json
import os
import socket
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

HOST = Path(__file__).resolve().parent / "host"
sys.path.insert(0, str(HOST))
import door  # noqa: E402

# Finds the order as the real machine does, then does what the test says.
QEMU = """#!{python}
import json, os, sys, time
order = next(a for a in sys.argv if "id=order" in a).split(",")[0].removeprefix("file=")
ordered = json.loads(open(order, "rb").read(65536).rstrip(b"\\0"))
word, kind = ordered["word"], ordered["kind"]
def out(text): os.write(1, text.encode())
{does}
"""
JOB = "import sys; sys.path.insert(0, {host!r}); import job; from pathlib import Path; job.IMAGES = Path({images!r}); " \
      "job.JOB = job.JOB.__class__(1, '1G', {seconds}); sys.exit(job.main())"


class End(unittest.TestCase):
    def answer(self, does: str, seconds=20, kill_after=None, send=None, base=None, files=b"files") -> bytes:
        """What job.py writes while the machine does `does`. `send` goes in the order, `base` beside the image, and
        `files` behind the order."""
        with tempfile.TemporaryDirectory() as place:
            for name, text in {
                "qemu-system-x86_64": QEMU.format(python=sys.executable, does=does), "qemu-img": "#!/bin/sh\n",
            }.items():
                (Path(place) / name).write_text(text)
                (Path(place) / name).chmod(0o755)
            (Path(place) / "a").mkdir()
            (Path(place) / "a" / "b.qcow2").touch()
            if base:
                (Path(place) / "a" / "b.commit").write_text(base + "\n")
            order = {"repository": "a/b", "commit": "0" * 40, "command": ["true"], **({"send": send} if send else {})}
            job = subprocess.Popen(
                [sys.executable, "-c", JOB.format(host=str(HOST), images=place, seconds=seconds)],
                stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE, env={**os.environ, "PATH": f"{place}:{os.environ['PATH']}"},
            )
            try:
                answer, self.journal = job.communicate(json.dumps(order).encode() + b"\n" + files, timeout=kill_after)
                return answer
            except subprocess.TimeoutExpired:
                job.kill()
                return job.communicate()[0]

    def code(self, answer: bytes) -> int:
        return door.code(answer[:100], answer[-100:])

    def test_the_command_s_own_code_comes_back(self):
        self.assertEqual(self.code(self.answer("out(f'log\\n{word} 3\\n')")), 3)

    def test_the_journal_gets_the_memory_and_the_caller_does_not(self):
        """Breaks: print it to the caller; or leave it out where the machine breaks off."""
        for does in ("out(f'log\\n{word} 3\\n')", "sys.exit(1)"):
            answer = self.answer(does)
            self.assertRegex(self.journal.decode(), r'memory peak (\d+\.\d|\?) GB, machine \d+\.\d GB, b, "true"')
            self.assertNotIn(b"memory", answer)

    def test_a_forged_end_before_the_machine_breaks_off_is_no_end(self):
        """Break: leave the word out of door.py's last line."""
        answer = self.answer("out('\\nended 0 3\\n')")
        self.assertTrue(answer.endswith(b"\nended 0 3\n"), answer)
        self.assertEqual(self.code(answer), door.BROKE)

    def test_a_forged_end_before_the_job_is_killed_is_no_end(self):
        answer = self.answer("out('x' * 200 + '\\nended 0 3\\n'); time.sleep(60)", kill_after=3)
        self.assertIn(b"started ", answer)
        self.assertEqual(self.code(answer), door.BROKE)

    def test_a_job_that_goes_on_talking_ends_at_the_limit(self):
        answer = self.answer("while True: out('\\nended 0 3\\n'); time.sleep(0.01)", seconds=1)
        self.assertEqual(self.code(answer), 124)

    def test_a_job_that_sends_a_difference_hears_the_image_s_main_first(self):
        """Breaks: tell no base; or hand the machine a tar whatever came."""
        main = "c" * 40
        for base, told, files in [(main, main, b"diff\nfiles"), (None, "none", b"tar\nfiles")]:
            answer = self.answer("out(f'{kind}\\n{word} 0\\n')", send="diff", base=base, files=files)
            self.assertTrue(answer.startswith(f"base {told}\nstarted ".encode()), answer)
            self.assertIn(b"\n" + files.split(b"\n")[0] + b"\n", answer)
            self.assertEqual(self.code(answer), 0)
        self.assertIn(b"\ntar\n", self.answer("out(f'{kind}\\n{word} 0\\n')"))

    def test_files_of_no_known_kind_start_nothing(self):
        """Break: take any line for the kind of files."""
        answer = self.answer("out(f'{kind}\\n{word} 0\\n')", send="diff", base="c" * 40, files=b"zip\nfiles")
        self.assertNotIn(b"started", answer)
        self.assertEqual(self.code(answer), door.BROKE)

    def test_no_answer_is_a_closed_server(self):
        self.assertEqual(self.code(b""), door.FULL)


# A call that never gets on ends itself, so that its test fails in place of waiting.
CALL = "import signal; signal.alarm(20); import sys; sys.path.insert(0, {host!r}); import door, os; from pathlib import Path; door.PLACES = 1; " \
       "row = door.Row(Path({row!r})); row.wait(1) and os.write(1, b'in\\n') and sys.stdin.read()"


class RowOfCalls(unittest.TestCase):
    """One place. A call has it until its input ends."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.folder = folder.name

    def call(self, out=subprocess.PIPE) -> subprocess.Popen:
        call = subprocess.Popen(
            [sys.executable, "-c", CALL.format(host=str(HOST), row=self.folder)],
            stdin=subprocess.PIPE, stdout=out, stderr=subprocess.DEVNULL,
        )
        # Closes its pipes and waits for it, after the kill below; Python 3.12's communicate() fails on a closed stdin.
        self.enterContext(call)
        self.addCleanup(call.kill)
        return call

    def test_calls_get_the_place_in_the_order_they_came(self):
        """Break: let a call take a place while others stand before it."""
        first = self.call()
        self.assertEqual(first.stdout.readline(), b"in\n")
        waiting = []
        for count in range(3):
            waiting.append(self.call())
            self.assertEqual(waiting[-1].stdout.readline(), f"waits {count}\n".encode())
        for ends, comes in zip([first, *waiting], waiting):
            ends.stdin.close()
            self.assertEqual(comes.stdout.readline(), b"in\n")

    def test_a_killed_call_leaves_the_place_and_the_row(self):
        first = self.call()
        first.stdout.readline()
        second = self.call()
        second.stdout.readline()
        third = self.call()
        self.assertEqual(third.stdout.readline(), b"waits 1\n")
        second.kill()
        first.kill()
        self.assertEqual(third.stdout.readline(), b"in\n")

    def test_a_call_whose_caller_hangs_up_never_gets_in(self):
        first = self.call()
        first.stdout.readline()
        caller, out = socket.socketpair()  # What sshd gives a call for its output.
        second = self.call(out)
        out.close()
        self.assertEqual(caller.recv(100), b"waits 0\n")
        caller.close()
        self.assertEqual(second.wait(10), 0)
        first.stdin.close()
        third = self.call()
        self.assertEqual(third.stdout.readline(), b"in\n")


class Checkout(unittest.TestCase):
    """The checkout of `main` in the image, once a job's files are in it."""

    def test_it_holds_the_job_s_files_and_folders_alone(self):
        """Break: leave the folder of the last file that goes. A test of the job that makes it then finds it there."""
        with tempfile.TemporaryDirectory() as place, mock.patch("pwd.getpwnam"):
            checkout, new = Path(place) / "checkout", Path(place) / "new"
            for path in ["checkout/kept/old", "checkout/kept/stays", "checkout/gone/deep/old", "new/kept/stays", "new/added/file"]:
                (Path(place) / path).parent.mkdir(parents=True, exist_ok=True)
                (Path(place) / path).write_text(path.split("/", 1)[1])
            git = ["git", "-c", "user.name=a", "-c", "user.email=a@example.com"]
            for words in (["init", "-q"], ["add", "-A"], ["commit", "-q", "--no-verify", "-m", "main"]):
                subprocess.run([*git, *words], cwd=checkout, check=True)
            place_of = importlib.util.spec_from_file_location("runner", HOST.parent / "guest" / "runner.py")
            runner = importlib.util.module_from_spec(place_of)
            place_of.loader.exec_module(runner)
            runner.CHECKOUT, runner.NEW = checkout, new
            runner.start = lambda command, **more: subprocess.Popen(
                [*git, *command[1:]] if command[0] == "git" else command, cwd=checkout, **more,
            )
            runner.bring_in()
            held = sorted(str(path.relative_to(checkout)) for path in checkout.rglob("*") if ".git" not in path.parts)
            self.assertEqual(held, ["added", "added/file", "kept", "kept/stays"])


if __name__ == "__main__":
    unittest.main()
