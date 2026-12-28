"""What a job can make of its own end, with a stand-in for qemu as the machine, then the tests of kept_test.py.

python3 -I server/end_test.py
"""
import importlib.util
import json
import os
import socket
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

HOST = Path(__file__).resolve().parent / "host"
sys.path[:0] = [str(HOST), str(HOST.parent)]
import door  # noqa: E402
import kept_test  # noqa: E402
import machine  # noqa: E402
import stranger  # noqa: E402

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
            (Path(place) / "a" / "b.1.qcow2").touch()
            (Path(place) / "a" / "b.qcow2").symlink_to("b.1.qcow2")
            if base:
                (Path(place) / "a" / "b.1.commit").write_text(base + "\n")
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
            self.assertRegex(self.journal.decode(), r'memory peak (\d+\.\d|\?) GB, machine \d+\.\d GB, b.1, "true"')
            self.assertNotIn(b"memory", answer)

    def test_a_forged_end_before_the_machine_breaks_off_is_no_end(self):
        """Break: leave the word out of door.py's last line."""
        answer = self.answer("out('\\nended 0 3\\n')")
        self.assertTrue(answer.endswith(b"\nended 0 3\n"), answer)
        self.assertEqual(self.code(answer), door.BROKE)

    def test_a_forged_end_before_the_job_is_killed_is_no_end(self):
        answer = self.answer("out('x' * 200 + '\\nended 0 3\\n'); time.sleep(6)", kill_after=3)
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


class Strangers(unittest.TestCase):
    """What a job of a public project without a recipe asks for, and what is made of it."""

    def setUp(self):
        place = tempfile.TemporaryDirectory(dir="/tmp")
        self.addCleanup(place.cleanup)
        self.place = Path(place.name)
        for name in ("images/ours", "strangers", "recipes/ours", "bin"):
            (self.place / name).mkdir(parents=True)
        (self.place / "recipes/ours/tool.env").touch()
        for name, value in {
            "IMAGES": self.place / "strangers", "OURS": self.place / "images", "RECIPES": self.place / "recipes",
            "FREE": 0, "prepared": self.prepared,
        }.items():
            patch = mock.patch.object(stranger, name, value)
            patch.start()
            self.addCleanup(patch.stop)
        self.made = []
        self.fails = False

    def prepared(self, command, made, size, hear, tries, says):
        self.made.append((command[2:], size.seconds, size.threads))
        hear(b"\x1b[2Jlog")
        if self.fails:
            raise stranger.Unmade("the preparation ended with 1")
        made.write_text("an image")

    def ask(self, repository="ada/loom", packages="a" * 64, commit="c" * 40, **more) -> str | None:
        return stranger.answer(json.dumps({"repository": repository, "commit": commit, "packages": packages, **more}).encode())

    def standing(self) -> list[str]:
        return sorted(image.name for image in stranger.IMAGES.glob("*.qcow2"))

    def test_an_image_is_made_once_for_the_same_packages(self):
        """Breaks: make it anew for each commit; or keep one image whatever the packages."""
        self.assertEqual(self.ask(), "ada/loom: made")
        self.assertIsNone(self.ask(repository="Ada/Loom", commit="d" * 40))
        self.assertEqual(self.ask(packages="b" * 64), "ada/loom: made")
        self.assertEqual(self.made, [(["ada/loom", "c" * 40], 1200, 4)] * 2)
        self.assertEqual(self.standing(), [f"ada@loom@{word * 64}.qcow2" for word in "ab"])

    def test_what_is_no_ask_makes_nothing(self):
        """Break: leave a check of the ask to whoever sent it."""
        for odd in (
            {"repository": "../images"}, {"repository": "a/.."}, {"repository": "a/b/c"}, {"repository": "a/b\n"},
            {"repository": "a/" + "b" * 101}, {"repository": ["a/b"]}, {"commit": "main"}, {"commit": "--upload-pack=x"},
            {"packages": "../" + "a" * 61}, {"packages": None}, {"command": ["true"]},
        ):
            self.assertIsNone(self.ask(**odd), odd)
        for odd in (b"", b"[]", b"\xff", b"3", b"[" * 1000, b'{"repository":"a/b"}'):
            self.assertIsNone(stranger.answer(odd), odd)
        self.assertEqual(self.made, [])

    def test_our_own_repositories_have_none_among_them(self):
        """Break: look for the name as it is written."""
        (self.place / "images/ours/engine.qcow2").touch()
        for name in ("ours/tool", "Ours/Tool", "ours/engine"):
            self.assertIsNone(self.ask(repository=name), name)
        self.assertEqual(self.made, [])

    def test_a_day_has_a_number_of_images_and_failures_count(self):
        """Breaks: count what was made alone; or count for ever."""
        self.fails = True
        for number in range(stranger.IN_A_DAY):
            self.assertIn("ended with 1:  [2Jlog", self.ask(packages=f"{number:064x}"))
        self.assertIn("within a day", self.ask(packages=f"{0:064x}"))
        self.assertIn("were made within a day", self.ask())
        self.assertEqual(len(self.made), stranger.IN_A_DAY)
        with mock.patch.object(stranger.time, "time", return_value=time.time() + stranger.DAY + 60):
            self.fails = False
            self.assertEqual(self.ask(packages=f"{0:064x}"), "ada/loom: made")

    def test_the_image_used_longest_ago_goes_first(self):
        """Breaks: take the oldest one; or let one more stand."""
        for number in range(stranger.STANDING):
            self.ask(packages=f"{number:064x}")
            image = stranger.IMAGES / f"ada@loom@{number:064x}.qcow2"
            os.utime(image, (number, number))
        self.assertIsNone(self.ask(packages=f"{0:064x}"))
        self.ask()
        standing = self.standing()
        self.assertEqual(len(standing), stranger.STANDING)
        self.assertIn(f"ada@loom@{0:064x}.qcow2", standing)
        self.assertNotIn(f"ada@loom@{1:064x}.qcow2", standing)

    def test_a_full_disk_makes_none(self):
        with mock.patch.object(stranger, "FREE", 10**18):
            self.assertIn("too little room", self.ask())
        self.assertEqual(self.made, [])

    def test_a_job_says_which_packages_it_needs_and_runs_once_they_are_there(self):
        """Breaks: start from an image of other packages; ask for none; run nothing once it is there; name the packages of
        files that an archive leaves out; or say that an image is asked for where nobody hears it."""
        checkout = self.place / "checkout"
        checkout.mkdir()
        git = ["git", "-c", "user.name=a", "-c", "user.email=a@example.com"]
        (checkout / "Cargo.toml").write_text("[package]\n")
        (checkout / "Cargo.lock").symlink_to("Cargo.toml")
        (checkout / "code.rs").write_text("fn f() {}\n")
        (checkout / ".gitattributes").write_text("tests export-ignore\n")
        (checkout / "tests").mkdir()
        (checkout / "tests" / "Cargo.toml").write_text("[package]\n")
        for words in (["init", "-q"], ["add", "-A"], ["commit", "-q", "--no-verify", "-m", "one"]):
            subprocess.run([*git, *words], cwd=checkout, check=True)
        tar = subprocess.run(["git", "archive", "--format=tar", "HEAD"], cwd=checkout, check=True, stdout=subprocess.PIPE).stdout
        # The word that the image says of itself is the one of the job's files.
        said = subprocess.run(
            [sys.executable, "-I", HOST.parent / "guest" / "locks.py"], cwd=checkout, check=True, stdout=subprocess.PIPE,
        ).stdout.decode().split()
        asks = socket.socket(socket.AF_UNIX, socket.SOCK_DGRAM)
        self.addCleanup(asks.close)
        asks.settimeout(10)
        asks.bind(str(self.place / "asks"))
        for name, text in {
            "qemu-system-x86_64": QEMU.format(python=sys.executable, does="out(f'{ordered[\"files\"]}\\n{word} 0\\n')"),
            "qemu-img": "#!/bin/sh\n",
        }.items():
            (self.place / "bin" / name).write_text(text)
            (self.place / "bin" / name).chmod(0o755)
        start = "import sys; sys.path.insert(0, {host!r}); import job, stranger; from pathlib import Path; " \
                "job.IMAGES = Path({place!r}) / 'images'; job.ASKS = {place!r} + '/asks'; " \
                "stranger.IMAGES = Path({place!r}) / 'strangers'; sys.exit(job.main())"

        def answer(send, files) -> bytes:
            order = {"repository": "Ada/loom.rs", "commit": "0" * 40, "command": ["true"], "send": send}
            done = subprocess.run(
                [sys.executable, "-c", start.format(host=str(HOST), place=str(self.place))],
                input=json.dumps(order).encode() + b"\n" + files, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                env={**os.environ, "PATH": f"{self.place / 'bin'}:{os.environ['PATH']}"},
            )
            self.journal = done.stderr
            return done.stdout

        self.assertIn(b"base none\nrefused: this project has no image here yet", answer("diff", b"tar\n" + tar))
        asked = stranger.Asked.read(asks.recv(stranger.LONGEST))
        self.assertEqual((asked.repository, asked.commit), ("Ada/loom.rs", "0" * 40))
        self.assertEqual(said, ["packages", asked.packages])
        asked.failed.touch()
        self.assertIn(b"refused: no image could be made", answer("tar", tar))
        asked.failed.unlink()
        asked.image.touch()
        ran = answer("tar", tar)
        self.assertIn(f"\n{len(tar)}\n".encode(), ran)
        self.assertEqual(door.code(ran[:100], ran[-100:]), 0)
        self.assertEqual(stranger.Asked.read(asks.recv(stranger.LONGEST)), asked)
        self.assertIn(b"refused: a difference needs an image", answer("diff", b"diff\nfiles"))
        self.assertIn(b"refused: the files are no whole tar", answer("tar", b"no tar"))
        (self.place / "asks").unlink()
        self.assertEqual(door.code(*[answer("tar", tar)] * 2), 0)
        self.assertIn(b"FileNotFoundError", self.journal)
        asked.image.unlink()
        self.assertIn(b"refused: this project has no image here, and none can be asked for", answer("tar", tar))
        self.assertIn(b"FileNotFoundError", self.journal)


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

    @staticmethod
    def runner(checkout: Path):
        """The program in the machine, over the folder `checkout`."""
        place_of = importlib.util.spec_from_file_location("runner", HOST.parent / "guest" / "runner.py")
        runner = importlib.util.module_from_spec(place_of)
        with mock.patch("pwd.getpwnam"):
            place_of.loader.exec_module(runner)
        runner.CHECKOUT = checkout
        return runner

    def test_it_holds_the_job_s_files_and_folders_alone(self):
        """Break: leave the folder of the last file that goes. A test of the job that makes it then finds it there."""
        with tempfile.TemporaryDirectory() as place:
            checkout, new = Path(place) / "checkout", Path(place) / "new"
            for path in ["checkout/kept/old", "checkout/kept/stays", "checkout/gone/deep/old", "new/kept/stays", "new/added/file"]:
                (Path(place) / path).parent.mkdir(parents=True, exist_ok=True)
                (Path(place) / path).write_text(path.split("/", 1)[1])
            git = ["git", "-c", "user.name=a", "-c", "user.email=a@example.com"]
            for words in (["init", "-q"], ["add", "-A"], ["commit", "-q", "--no-verify", "-m", "main"]):
                subprocess.run([*git, *words], cwd=checkout, check=True)
            runner = self.runner(checkout)
            runner.NEW = new
            runner.start = lambda command, **more: subprocess.Popen(
                [*git, *command[1:]] if command[0] == "git" else command, cwd=checkout, **more,
            )
            runner.bring_in()
            held = sorted(str(path.relative_to(checkout)) for path in checkout.rglob("*") if ".git" not in path.parts)
            self.assertEqual(held, ["added", "added/file", "kept", "kept/stays"])

    def test_nothing_in_a_kept_folder_is_younger_than_its_takeover(self):
        """Break: leave a file, a link or a folder that a job dated into the future: it would pass for fresh for good."""
        with tempfile.TemporaryDirectory() as place:
            kept = Path(place)
            (kept / "deep").mkdir()
            (kept / "deep" / "old").touch()
            (kept / "deep" / "new").touch()
            (kept / "link").symlink_to("nowhere")
            for path, at in [("deep/old", 5), ("deep/new", 90), ("link", 90), ("deep", 90), (".", 90)]:
                os.utime(kept / path, (at, at), follow_symlinks=False)
            self.runner(kept).set_back(kept, 10 * 10**9)
            times = {path: os.lstat(kept / path).st_mtime for path in ("deep/old", "deep/new", "link", "deep", ".")}
            self.assertEqual(times, {"deep/old": 5, "deep/new": 10, "link": 10, "deep": 10, ".": 10})

    def test_a_file_has_the_time_its_content_came(self):
        """Breaks: leave a file of the branch the time of the checkout; or, of one that is gone, tell nobody who watches its
        folder; or make that folder older than it is."""
        with tempfile.TemporaryDirectory() as place:
            checkout = Path(place)
            (checkout / "data" / "more").mkdir(parents=True)
            (checkout / "young").mkdir()
            for path in ("changed", "main", "data/stays"):
                (checkout / path).touch()
            held = ["changed", "main", "data/stays", "data/more", "data", "young"]
            for path in held:
                os.utime(checkout / path, (50, 50) if path == "young" else (5, 5))
            self.runner(checkout).date({
                name: at * 10**9
                for name, at in {"changed": 20, "data/gone": 30, "data/more/deep/gone": 40, "young/gone": 30, "main/gone": 5}.items()
            })
            times = {path: (checkout / path).stat().st_mtime for path in held}
            self.assertEqual(
                times, {"changed": 20, "main": 5, "data/stays": 5, "data/more": 40, "data": 30, "young": 50},
            )

    def test_a_path_that_is_no_file_any_more_dates_no_other_one(self):
        """Breaks: follow a link that the branch put in place of a folder, to a file with a time of its own; or take a folder
        in place of a file for the file. The server's list has no order."""
        came = {"other/x": 60, "linked/x": 40, "linked": 40, "folder/gone": 60, "folder": 40}
        for names in (list(came), list(reversed(came))):
            with self.subTest(names), tempfile.TemporaryDirectory() as place:
                checkout = Path(place)
                for path in ("other", "folder"):
                    (checkout / path).mkdir()
                (checkout / "other" / "x").touch()
                (checkout / "linked").symlink_to("other")
                for path in ("other", "folder", "linked", "."):
                    os.utime(checkout / path, (5, 5), follow_symlinks=False)
                self.runner(checkout).date({name: came[name] * 10**9 for name in names})
                times = {path: os.lstat(checkout / path).st_mtime for path in ("other/x", "other", "linked", "folder", ".")}
                self.assertEqual(times, {"other/x": 60, "other": 5, "linked": 40, "folder": 60, ".": 40})

    def test_the_machine_reads_the_times_that_the_server_wrote(self):
        """Breaks: leave them out behind the files; or wait for more than the disk holds."""
        times = {"crates/a/src/lib.rs": 7, "gone": 8}
        with tempfile.TemporaryDirectory() as place:
            hung = machine.Folder(Path(place) / "folder", 5, times)
            order = machine.Machine(Path(place), machine.JOB, []).input_disk(["true"], [b"the ", b"files"], "tar", hung)
            told = json.loads(order.read_bytes()[: machine.PAGE].rstrip(b"\0"))
            runner = self.runner(Path(place))
            with order.open("rb") as disk:
                at = machine.PAGE + told["files"]
                self.assertEqual(runner.told(disk.fileno(), at, told["folder"]["times"]), times)
                with self.assertRaises(RuntimeError):
                    runner.told(disk.fileno(), at, machine.PAGE)


def load_tests(loader, tests, _):
    tests.addTests(loader.loadTestsFromModule(kept_test))
    return tests


if __name__ == "__main__":
    unittest.main()
