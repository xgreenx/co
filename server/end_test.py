"""What a job can make of its own end. A stand-in for qemu plays the machine.

python3 -I server/end_test.py
"""
import fcntl
import hashlib
import importlib.util
import io
import json
import os
import re
import socket
import subprocess
import sys
import tarfile
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

HOST = Path(__file__).resolve().parent / "host"
sys.path.insert(0, str(HOST))
import base  # noqa: E402
import door  # noqa: E402
import keep  # noqa: E402
import recipes  # noqa: E402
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
JOB = "import sys; sys.path.insert(0, {host!r}); import job, recipes; from pathlib import Path; " \
      "recipes.STORE = Path({store!r}); recipes.GUEST = Path({store!r}) / 'guest'; " \
      "job.JOB = job.JOB.__class__(1, '1G', {seconds}); sys.exit(job.main(recipes.{kind}))"


class End(unittest.TestCase):
    def answer(self, does: str, seconds=20, kill_after=None, send=None, base=None, files=b"files",
               kind="PUBLIC", image=True, **more) -> bytes:
        """What job.py writes while the machine does `does`. `send` goes in the order, `base` beside the image, and
        `files` behind the order. The repository is of `kind`, and stands without an image where `image` says so."""
        with tempfile.TemporaryDirectory() as place:
            for name, text in {
                "qemu-system-x86_64": QEMU.format(python=sys.executable, does=does), "qemu-img": "#!/bin/sh\n",
            }.items():
                (Path(place) / name).write_text(text)
                (Path(place) / name).chmod(0o755)
            of = getattr(recipes, kind)
            recipe, images = Path(place) / "guest" / of.recipes / "a", Path(place) / of.images / "a"
            recipe.mkdir(parents=True)
            (recipe / "b.env").touch()
            images.mkdir(parents=True)
            if image:
                (images / "b.1.qcow2").touch()
                (images / "b.qcow2").symlink_to("b.1.qcow2")
            if base:
                (images / "b.1.commit").write_text(base + "\n")
            order = {"repository": "a/b", "commit": "0" * 40, "command": ["true"], **({"send": send} if send else {}), **more}
            job = subprocess.Popen(
                [sys.executable, "-c", JOB.format(host=str(HOST), store=place, seconds=seconds, kind=kind)],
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

    def test_a_private_job_hears_which_main_lies_here_for_the_next_image(self):
        """Break: tell it nothing, so that the caller never brings one."""
        base, does = "c" * 40, "out(f'{kind}\\n{word} 0\\n')"
        answer = self.answer(does, send="diff", base=base, files=b"diff\nfiles", kind="PRIVATE", private=True)
        self.assertTrue(answer.startswith(f"base {base} main none\nstarted ".encode()), answer)
        self.assertEqual(door.code(answer[:200], answer[-100:]), 0)

    def test_each_unit_refuses_the_jobs_of_the_other(self):
        """Break: leave it to door.py alone."""
        for kind, more in [("PUBLIC", {"private": True}), ("PRIVATE", {}), ("PRIVATE", {"private": "yes"})]:
            answer = self.answer("out(f'{word} 0\\n')", kind=kind, **more)
            self.assertEqual(answer, b"refused: a private repository has a door of its own\n", (kind, more))

    def test_a_repository_with_a_recipe_waits_for_its_image(self):
        """Breaks: refuse it for good; or have stranger.py make an image of it."""
        for kind, more in [("PUBLIC", {}), ("PRIVATE", {"private": True})]:
            answer = self.answer("out(f'{word} 0\\n')", kind=kind, image=False, **more)
            self.assertEqual(answer, b"refused for now: the image of this repository is not made yet\n", kind)

    def test_files_of_no_known_kind_start_nothing(self):
        """Break: take any line for the kind of files."""
        answer = self.answer("out(f'{kind}\\n{word} 0\\n')", send="diff", base="c" * 40, files=b"zip\nfiles")
        self.assertNotIn(b"started", answer)
        self.assertEqual(self.code(answer), door.BROKE)

    def test_no_answer_is_a_closed_server(self):
        self.assertEqual(self.code(b""), door.FULL)


class Private(unittest.TestCase):
    """Which repository is private, who takes its calls, and how its `main` comes in."""

    def setUp(self):
        place = tempfile.TemporaryDirectory()
        self.addCleanup(place.cleanup)
        self.store = Path(place.name)
        for name in ("guest/private/ada/loom.env", "guest/private/ada/loom.sh", "guest/private/ada/loom.rs.env",
                     "guest/repositories/ada/engine.env", "guest/repositories/ada/engine.sh", "guest/tools.sh"):
            (self.store / name).parent.mkdir(parents=True, exist_ok=True)
            (self.store / name).write_text(name)
        for name in ("private/ada", "images/ada"):
            (self.store / name).mkdir(parents=True)
        for name, value in {"STORE": self.store, "GUEST": self.store / "guest"}.items():
            patch = mock.patch.object(recipes, name, value)
            patch.start()
            self.addCleanup(patch.stop)

    def bring(self, commit="a" * 40, before=None, repository="ada/loom", files=b"PACK and more") -> str:
        line = json.dumps({"repository": repository, "commit": commit, "private": True, "keeps": before}).encode()
        try:
            return keep.take(line, io.BytesIO(files + hashlib.sha1(files).digest()))
        except keep.Refused as why:
            return str(why)

    def test_the_door_asks_the_recipes_which_repository_is_private(self):
        """Breaks: take the caller's word alone, or the recipes' alone; or read the name as it is written."""
        def asked(repository, **more):
            try:
                return door.asked(json.dumps({"repository": repository, **more}).encode())
            except ValueError as why:
                return str(why)

        self.assertEqual(asked("Ada/Loom", private=True), "build-private.sock")
        self.assertEqual(asked("ada/loom", private=True, keeps=None), "build-keep.sock")
        self.assertIn("the call does not say so", asked("Ada/Loom"))
        self.assertIn("no recipe here", asked("ada/engine", private=True))
        self.assertIn("no recipe here", asked("eve/new", private=True, keeps=None))
        for public in ("ada/engine", "eve/new"):
            self.assertEqual(asked(public), "build-job.sock")
        for odd in (b"", b"[]", b"3", b"{", b"\xff"):
            self.assertEqual(door.asked(odd), "build-job.sock", odd)

    def test_a_main_takes_the_place_of_the_one_that_was_told(self):
        """Breaks: let any call replace it; name the file as the caller spells it; or take a repository without a recipe."""
        self.assertEqual(self.bring(), "a" * 40)
        self.assertEqual(self.bring("b" * 40), "another main came meanwhile")
        self.assertEqual(self.bring("b" * 40, before="a" * 40, repository="Ada/Loom"), "b" * 40)
        self.assertEqual(keep.held("ada/loom"), "b" * 40)
        self.assertEqual(sorted(path.name for path in (self.store / "private/ada").iterdir()), ["loom.lock", "loom.pack"])
        for name in ("ada/engine", "eve/new"):
            self.assertIn("no recipe here", self.bring(repository=name))
        for name in ("../loom", "ada/..", "ada/loom/x", "ada/loom\n"):
            self.assertEqual(self.bring(repository=name), "no such repository")

    def test_a_pack_that_breaks_off_leaves_the_one_before_it(self):
        """Breaks: keep what came of it; or take any file for a pack."""
        self.bring()
        line = json.dumps({"repository": "ada/loom", "commit": "b" * 40, "keeps": "a" * 40}).encode()
        for files, why in [(b"PACK and mo", "did not come whole"), (b"", "did not come whole"), (b"no pack", "are no pack")]:
            with self.assertRaisesRegex(keep.Refused, why):
                keep.take(line, io.BytesIO(files))
        with mock.patch.object(keep, "PACK_LIMIT", 10):
            self.assertIn("larger than", self.bring("b" * 40, before="a" * 40))
        self.assertEqual(keep.held("ada/loom"), "a" * 40)
        self.assertFalse((self.store / "private/ada/loom.part").exists())

    def test_an_image_gets_its_own_recipe_and_no_other(self):
        """Breaks: hand over the whole folder, whose names and texts a stranger's machine then holds."""
        self.bring()

        def names(*of) -> list[str]:
            with tarfile.open(fileobj=io.BytesIO(base.guest_files(*of)[0])) as tar:
                return tar.getnames()

        self.assertEqual(names(), ["tools.sh"])
        self.assertEqual(names(recipes.PUBLIC, "ada/engine"), ["tools.sh", "repositories/ada/engine.env", "repositories/ada/engine.sh"])
        private = ["tools.sh", "repositories/ada/loom.env", "repositories/ada/loom.sh", "main.pack"]
        self.assertEqual(names(recipes.PRIVATE, "ada/loom"), private)

    def test_a_private_repository_has_no_image_before_its_main_came(self):
        """Breaks: ask GitHub for it; or end the look with an error each three minutes."""
        with mock.patch.object(base, "prepared", side_effect=AssertionError("it is made")):
            self.assertIsNone(base.main("ada/loom"))
            self.bring()
            with mock.patch.object(base.subprocess, "run", side_effect=AssertionError("GitHub is asked")):
                self.assertEqual(base.state(recipes.PRIVATE, "ada/loom")[0], "a" * 40)

    def test_what_has_no_recipe_leaves(self):
        """Breaks: leave the image of a repository that became private; take the file of `loom.rs` for one of `loom`; or follow a
        link out of the images."""
        for name in ("images/ada/loom.qcow2", "images/ada/loom.17.qcow2", "images/ada/engine.17.commit", "private/ada/loom.pack",
                     "private/ada/loom.rs.17.qcow2", "private/ada/engine.pack", "private/ada/loom.py.17.qcow2"):
            (self.store / name).touch()
        link = self.store / "images/evil"
        link.symlink_to(self.store / "private/ada")
        gone = [str(path.relative_to(self.store)) for kind in (recipes.PUBLIC, recipes.PRIVATE) for path in recipes.strays(kind)]
        self.assertEqual(gone, ["images/ada/loom.17.qcow2", "images/ada/loom.qcow2", "private/ada/engine.pack", "private/ada/loom.py.17.qcow2"])
        with self.assertRaises(OSError):
            recipes.unlink(link / "engine.pack")
        recipes.unlink(self.store / "private/ada/engine.pack")
        self.assertFalse((self.store / "private/ada/engine.pack").exists())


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
            "FREE": 0, "prepared": self.prepared, "guest_files": lambda: [],
        }.items():
            patch = mock.patch.object(stranger, name, value)
            patch.start()
            self.addCleanup(patch.stop)
        self.made = []
        self.fails = False

    def prepared(self, command, made, size, hear, tries, says, files):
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
        start = "import sys; sys.path.insert(0, {host!r}); import job, recipes, stranger; from pathlib import Path; " \
                "recipes.STORE = Path({place!r}); recipes.GUEST = Path({place!r}) / 'guest'; job.ASKS = {place!r} + '/asks'; " \
                "stranger.IMAGES = Path({place!r}) / 'strangers'; sys.exit(job.main(recipes.PUBLIC))"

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


class Images(unittest.TestCase):
    """Which image a repository gets, and from what it is made. A stand-in makes them."""

    def setUp(self):
        place = tempfile.TemporaryDirectory()
        self.addCleanup(place.cleanup)
        self.store = Path(place.name)
        recipe = self.store / "guest/repositories/ada"
        for folder in (recipe, self.store / "images"):
            folder.mkdir(parents=True)
        (self.store / "turn").touch()
        self.builds = recipe / "engine.build.sh"
        self.builds.touch()
        self.main, self.files, self.day, self.fails, self.made = "a", "files", "monday", {}, []
        self.tried = []
        seconds = iter(range(100, 200))
        for name, value in {
            (recipes, "STORE"): self.store, (recipes, "GUEST"): self.store / "guest", (base, "prepared"): self.prepared,
            (base, "state"): lambda kind, repository: (self.main * 40, self.files, self.day),
        }.items():
            patch = mock.patch.object(*name, value)
            patch.start()
            self.addCleanup(patch.stop)
        clock = mock.patch.object(base.time, "time", lambda: next(seconds))
        clock.start()
        self.addCleanup(clock.stop)

    def prepared(self, command, made, size, hear, tries, says, files, start=None):
        way = "step" if start else "full"
        self.tried.append(way)
        if way in self.fails:
            made.write_text("a part")
            raise self.fails[way]
        made.write_text(f"{start.read_text()}+{self.main}" if start else self.main)
        self.made.append(way)
        return re.match(says, f"{self.main * 40} now".encode())

    def look_at_nothing_new(self):
        """A look at the same `main` tries nothing again."""
        before = len(self.tried)
        with mock.patch("builtins.print"):
            base.main("ada/engine")
        self.assertEqual(len(self.tried), before)

    def look(self, main=None) -> str:
        """What the image holds that a job gets after a look at `main`: that of the full making, then that of a step."""
        self.main = main or self.main
        with mock.patch("builtins.print"):
            base.main("ada/engine")
        image = (self.store / "images/ada/engine.qcow2").resolve()
        self.assertEqual(image.with_suffix(".commit").read_text(), self.main * 40 + "\n")
        return image.read_text()

    def test_each_step_starts_from_the_full_image(self):
        """Breaks: start a step from the one before it; take the full image away among the old ones; make anything where
        `main` stands still; or keep every image."""
        self.assertEqual([self.look(main) for main in "aabbcde"], ["a", "a", "a+b", "a+b", "a+c", "a+d", "a+e"])
        self.assertEqual(self.made, ["full", *["step"] * 4])
        held = sorted(path.read_text() for path in (self.store / "images/ada").glob("engine.*.qcow2"))
        self.assertEqual(held, ["a", "a+d", "a+e"])

    def test_a_new_recipe_or_a_repository_without_builds_gets_a_full_image(self):
        """Breaks: make a step over the image of another day or of other files; or one that builds nothing."""
        self.look()
        self.day = "tuesday"
        self.assertEqual(self.look(), "a")
        self.assertEqual(self.made, ["full", "full"])
        self.files = "otherfiles"
        self.assertEqual(self.look("b"), "b")
        self.builds.unlink()
        self.assertEqual(self.look("c"), "c")

    def test_a_step_that_fails_is_made_in_full_at_once(self):
        """Breaks: leave the image behind `main`; or start the next step from an older one."""
        self.look()
        self.fails = {"step": base.Unmade("1")}
        self.assertEqual(self.look("b"), "b")
        self.fails = {}
        self.assertEqual(self.look("c"), "b+c")

    def test_a_day_whose_full_making_fails_goes_on_by_steps(self):
        """Breaks: stop at the older image for the day; try in full again at each new `main`; or let a download that fails
        end the look."""
        self.look()
        self.day, self.fails = "tuesday", {"full": subprocess.CalledProcessError(22, ["curl"])}
        self.assertEqual([self.look(main) for main in "bbc"], ["a+b", "a+b", "a+c"])
        self.assertEqual(self.tried, ["full", "full", "step", "step"])
        self.fails = {"step": base.Unmade("1")}
        self.assertEqual(self.look("d"), "d")

    def test_no_step_starts_from_an_image_of_other_files(self):
        """Break: hold the files that were tried last for those of the image, though its making failed."""
        self.look()
        self.files, self.fails = "otherfiles", {"full": base.Unmade("1")}
        with self.assertRaises(SystemExit):
            self.look("b")
        self.assertEqual((self.store / "images/ada/engine.qcow2").read_text(), "a")
        self.look_at_nothing_new()
        self.fails = {}
        self.assertEqual(self.look("c"), "c")

    def test_a_step_waits_for_no_full_making_of_another_repository(self):
        """Break: take the turn for a step too."""
        self.look()
        with mock.patch.object(base.fcntl, "flock", side_effect=AssertionError("it waits")):
            self.assertEqual(self.look("b"), "a+b")

    def test_an_image_due_for_the_day_alone_waits_for_no_other(self):
        """Breaks: have it wait; take no step meanwhile; make a step where `main` stands still; or have one wait for the
        next look whose jobs get the new `main` by a full making alone."""
        self.look()
        self.day, waits = "tuesday", []

        def taken(turn, how):
            """The turn, while another image is being made."""
            if how & fcntl.LOCK_NB:
                raise BlockingIOError
            waits.append(self.main)

        with mock.patch.object(base.fcntl, "flock", taken):
            self.assertEqual(self.look("b"), "a+b")
            self.look_at_nothing_new()
            self.builds.unlink()
            self.look_at_nothing_new()
            self.assertEqual(waits, [])
            self.assertEqual(self.look("c"), "c")
            self.builds.touch()
            self.files = "otherfiles"
            self.assertEqual(self.look("d"), "d")
            self.assertEqual(waits, ["c", "d"])
        self.day = "wednesday"
        self.assertEqual(self.look(), "d")
        self.assertEqual(self.made, ["full", "step", "full", "full", "full"])

    def test_an_image_that_waited_is_of_the_day_it_is_made(self):
        """Break: keep the state from before the wait. The next look then makes the same image once more."""
        def flock(turn, how):
            self.main, self.day = "b", "tuesday"

        with mock.patch.object(base.fcntl, "flock", flock):
            self.assertEqual(self.look("a"), "b")
        self.look_at_nothing_new()

    def test_a_main_that_came_during_the_wait_gets_its_step(self):
        """Break: write down the `main` from after the wait as tried, of which no step was made."""
        self.look()
        self.day, self.fails = "tuesday", {"step": base.Unmade("1"), "full": base.Unmade("1")}
        self.main = "b"

        def flock(turn, how):
            if how & fcntl.LOCK_NB:
                raise BlockingIOError
            self.main = "c"

        with mock.patch.object(base.fcntl, "flock", flock), self.assertRaises(SystemExit):
            self.look()
        self.fails.pop("step")
        self.assertEqual(self.look(), "a+c")

    def test_a_step_that_fails_waits_for_its_full_making(self):
        """Breaks: leave the turn to the next look, which tries the same step again; or do so on a new day alone, where the
        full making has left the turn before the step."""
        self.look()
        self.fails, waited = {"step": base.Unmade("1")}, []

        def taken(turn, how):
            if how & fcntl.LOCK_NB:
                raise BlockingIOError
            waited.append(self.main)

        with mock.patch.object(base.fcntl, "flock", taken):
            self.assertEqual(self.look("b"), "b")
            self.day = "tuesday"
            self.assertEqual(self.look("c"), "c")
        self.assertEqual(waited, ["b", "c"])
        self.assertEqual(self.tried, ["full", *["step", "full"] * 2])


class NextMain(unittest.TestCase):
    """guest/next.sh, over a checkout of an older `main`."""

    def test_it_builds_over_the_files_that_main_left_alone(self):
        """Breaks: write a file anew that is the same, for which cargo builds what holds it; leave cargo without a network,
        so that a new package fails; build before the files are there; give up where the network is not up at the first
        try; or leave out a submodule."""
        with tempfile.TemporaryDirectory() as place:
            origin, checkout, part = Path(place) / "origin", Path(place) / "checkout", Path(place) / "part"
            origin.mkdir()
            part.mkdir()

            def git(*words, at=origin):
                own = ["git", "-c", "user.name=a", "-c", "user.email=a@example.com", "-c", "core.hooksPath=/dev/null"]
                own += ["-c", "protocol.file.allow=always"]
                subprocess.run([*own, *words], cwd=at, check=True, stdout=subprocess.DEVNULL)

            git("init", "-q", at=part)
            (part / "file").write_text("part")
            git("add", "file", at=part)
            git("commit", "-q", "-m", "part", at=part)
            git("init", "-q", "-b", "main")
            for name in ("same", "changed"):
                (origin / name).write_text("one")
            git("add", "-A")
            git("commit", "-q", "-m", "one")
            subprocess.run(["git", "clone", "-q", str(origin), str(checkout)], check=True)
            for name in ("same", "changed"):
                os.utime(checkout / name, (1, 1))
            (origin / "changed").write_text("two")
            git("submodule", "--quiet", "add", str(part), "part")
            git("commit", "-q", "-a", "-m", "two")
            own = Path(place) / "lib"
            own.mkdir()
            (own / "build-next.sh").write_bytes((HOST.parent / "guest" / "next.sh").read_bytes())
            (own / "build-tools.sh").write_text("tool() { cat changed; }\n")
            (own / "build-checkout.sh").write_text('echo "$(tool) $(cat part/file) $CARGO_NET_OFFLINE" > ../built\n')
            # The first fetch finds no network, and the wait after it takes no time.
            (own / "stand-ins").write_text(
                f'git() {{ [ "$1" != fetch ] || ! mkdir "{place}/asked" 2>/dev/null || return 1; command git "$@"; }}\n'
                "sleep() { :; }\n"
            )
            subprocess.run(
                ["bash", str(own / "build-next.sh")], cwd=checkout, check=True,
                env={
                    **os.environ, "CARGO_NET_OFFLINE": "true", "GIT_ALLOW_PROTOCOL": "file",
                    "BASH_ENV": str(own / "stand-ins"),
                },
            )
            self.assertEqual((Path(place) / "built").read_text(), "two part false\n")
            self.assertEqual((checkout / "same").stat().st_mtime, 1)
            self.assertNotEqual((checkout / "changed").stat().st_mtime, 1)


class BroughtMain(unittest.TestCase):
    """guest/main.sh, over the pack that the queue makes of one commit."""

    def test_a_checkout_stands_on_the_commit_and_keeps_the_files_that_are_the_same(self):
        """Breaks: write each file anew; keep a file that the new main lacks; or leave out `origin/main`, by which a test finds
        what a branch changed."""
        with tempfile.TemporaryDirectory() as place:
            origin, checkout = Path(place) / "origin", Path(place) / "checkout"

            def git(*words, at=origin, **more):
                own = ["git", "-c", "user.name=a", "-c", "user.email=a@example.com", "-c", "core.hooksPath=/dev/null", *words]
                return subprocess.run(own, cwd=at, check=True, stdout=subprocess.PIPE, **more).stdout

            def comes() -> str:
                """The newest commit of `origin`, brought into the checkout."""
                commit = git("rev-parse", "HEAD").decode().strip()
                listed = git("rev-list", "--objects", "--no-walk", commit).splitlines()
                files = git("pack-objects", "--quiet", "--stdout", input=b"".join(line.split()[0] + b"\n" for line in listed))
                (Path(place) / "main.pack").write_bytes(f"{commit}\n".encode() + files)
                subprocess.run(["bash", str(HOST.parent / "guest" / "main.sh"), "../main.pack"], cwd=checkout, check=True)
                return commit

            for folder in (origin, checkout):
                folder.mkdir()
                git("init", "-q", at=folder)
            for name in ("same", "changed", "gone"):
                (origin / name).write_text("one")
            git("add", "-A")
            git("commit", "-q", "-m", "one")
            comes()
            os.utime(checkout / "same", (1, 1))
            (origin / "changed").write_text("two")
            (origin / "gone").unlink()
            # A `main` that was written anew holds nothing of the one before.
            git("checkout", "-q", "--orphan", "anew")
            git("add", "-A")
            git("commit", "-q", "-m", "two")
            commit = comes()
            self.assertEqual({path.name: path.read_text() for path in checkout.iterdir() if path.is_file()}, {"same": "one", "changed": "two"})
            self.assertEqual((checkout / "same").stat().st_mtime, 1)
            git("commit", "-q", "--allow-empty", "-m", "job", at=checkout)
            self.assertEqual(git("merge-base", "HEAD", "origin/main", at=checkout).decode().strip(), commit)
            self.assertEqual(git("status", "--porcelain", at=checkout), b"")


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
