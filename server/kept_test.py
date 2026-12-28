"""The build folder of a branch: which files count as new in it, and who gets it.

python3 -I server/kept_test.py
"""
import io
import json
import os
import re
import socket
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from types import SimpleNamespace
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent / "host"))
import base  # noqa: E402
import folders  # noqa: E402
import door  # noqa: E402
import job  # noqa: E402
import kept  # noqa: E402


class Listed(unittest.TestCase):
    """The changed files are read from what git itself lists."""

    def setUp(self):
        place = tempfile.TemporaryDirectory()
        self.addCleanup(place.cleanup)
        self.place = Path(place.name)
        self.git("init", "-q")
        for name, text in {"a b/c d.rs": "one\n", "gone.rs": "gone\n", "mode.sh": "x\n", "same.rs": "same\n"}.items():
            self.write(name, text)
        self.git("add", "-A")
        self.git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "main")

    def git(self, *words) -> bytes:
        env = {"PATH": os.environ["PATH"], "GIT_CONFIG_GLOBAL": "/dev/null", "GIT_CONFIG_SYSTEM": "/dev/null"}
        return subprocess.run(["git", "-C", str(self.place), *words], check=True, stdout=subprocess.PIPE, env=env).stdout

    def write(self, name: str, text: str):
        path = self.place / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def listed(self, *words) -> bytes:
        self.git("add", "-A")
        return self.git("diff", "--cached", "--raw", "-z", *words, "--no-renames", "HEAD")

    def test_each_changed_file_has_its_own_mode_and_content(self):
        """Breaks: read a name up to its first space; or go by the content alone, so that a changed mode is no change."""
        self.write("a b/c d.rs", "two\n")
        self.write("ta\tb.rs", "new\n")
        (self.place / "gone.rs").unlink()
        (self.place / "mode.sh").chmod(0o755)
        held = lambda name: self.git("hash-object", name).decode().strip()
        self.assertEqual(kept.changed(self.listed("--no-abbrev")), {
            "a b/c d.rs": f"100644 {held('a b/c d.rs')}",
            "ta\tb.rs": f"100644 {held('ta' + chr(9) + 'b.rs')}",
            "gone.rs": "000000 " + "0" * 40,
            "mode.sh": f"100755 {held('mode.sh')}",
        })
        self.assertEqual(kept.changed(b""), {})

    def test_what_is_not_git_s_whole_list_is_not_guessed(self):
        """Breaks: take a short hash, which two contents may share, or none for a file that is there; or a list that broke off."""
        self.write("same.rs", "other\n")
        whole = self.listed("--no-abbrev")
        # git says no hash of a file that it was not told of.
        self.git("reset", "-q")
        edit = self.git("diff", "--raw", "-z", "--no-abbrev")
        self.assertIn(b"0" * 40, edit)
        for listed in (edit, self.listed("--abbrev=7"), whole[:-1], whole[:whole.index(b"\0") + 1], b"\xff\0a\0"):
            with self.assertRaises(kept.Unread):
                kept.changed(listed)


class Times(unittest.TestCase):
    """What the next job counts as new."""

    def times(self, *jobs):
        before = {}
        for now, files in enumerate(jobs, 1):
            before = kept.came(before, files, now)
        return {path: came.at for path, came in before.items()}

    def test_a_content_keeps_the_time_it_came(self):
        """Break: give each job's files the time of that job."""
        self.assertEqual(self.times({"a": "1"}, {"a": "1", "b": "2"}, {"a": "1", "b": "2"}), {"a": 1, "b": 2})

    def test_another_content_is_new(self):
        """Break: go by the path alone."""
        self.assertEqual(self.times({"a": "1"}, {"a": "2"}, {"a": "1"}), {"a": 3})

    def test_of_two_jobs_side_by_side_the_list_goes_with_its_own_folder(self):
        """Break: keep one list for the branch: the text of the job whose folder is not kept then has a time before the
        other's build, and passes for built."""
        first = kept.came({}, {"a": "1"}, 1)
        kept.came({}, {"a": "2"}, 2)
        # The first one's folder, taken over at 3, is the one the next job finds.
        self.assertEqual(kept.came(first, {"a": "2"}, 4)["a"].at, 4)

    def test_a_file_that_is_main_s_again_is_new_once(self):
        """Breaks: forget the path, so that what was made of the branch's text stands for main's; or count it as new each time."""
        self.assertEqual(self.times({"a": "1"}, {}), {"a": 2})
        self.assertEqual(self.times({"a": "1"}, {}, {}), {"a": 2})


class Store(unittest.TestCase):
    """What a job gets back of what an earlier one handed in, over the socket."""

    def setUp(self):
        place = tempfile.TemporaryDirectory()
        self.addCleanup(place.cleanup)
        self.place = Path(place.name)
        (self.place / "store").mkdir()
        self.folders = folders.Folders(self.place / "store")
        free = mock.patch.object(folders, "FREE", 0)
        free.start()
        self.addCleanup(free.stop)

    def call(self, what: dict, disk: Path | None = None) -> tuple[dict, bytes | None]:
        ours, theirs = socket.socketpair()
        answers = threading.Thread(target=folders.answer, args=(self.folders, theirs))
        with ours, mock.patch("builtins.print"):
            answers.start()
            held = os.open(disk, os.O_RDONLY) if disk else None
            folders.say(ours, what, held)
            if held is not None:
                os.close(held)
            said, came = folders.hear(ours)
            answers.join()
        if came is None:
            return said, None
        with os.fdopen(came, "rb") as file:
            return said, file.read()

    def hand_in(self, branch: str, content: bytes, taken=1, found=None) -> str:
        disk = self.place / "disk"
        disk.write_bytes(content)
        state = {"image": "co.1.qcow2", "head": "a" * 40, "taken": taken, "files": {"a": ["1", 5]}}
        return self.call({"take": self.key(branch), "state": state, "found": found}, disk)[0]["did"]

    def key(self, branch: str, who="ada") -> str:
        return folders.key("Ada/loom", branch, "tests", who)

    def test_a_branch_gets_back_its_last_folder_alone(self):
        """Breaks: leave the branch or who asked out of the key; or keep the first folder in place of the last."""
        self.hand_in("one", b"first", taken=1)
        self.hand_in("one", b"last", taken=2, found=1)
        said, disk = self.call({"of": self.key("one")})
        self.assertEqual((said["state"]["taken"], said["state"]["files"], disk), (2, {"a": ["1", 5]}, b"last"))
        for other in (self.key("two"), self.key("one", who="grace")):
            self.assertEqual(self.call({"of": other}), ({"state": None}, None))
        self.assertEqual(len(list((self.place / "store").glob("*.disk"))), 1)

    def test_of_two_jobs_side_by_side_the_folder_that_holds_more_stays(self):
        """Breaks: let the last one in win, or the first; or go by size after a job alone, which may have built less."""
        long, short = b"x" * (1 << 20), b"x"
        self.hand_in("long first", long, taken=1)
        self.assertIn("not kept", self.hand_in("long first", short, taken=2))
        self.hand_in("short first", short, taken=1)
        self.hand_in("short first", long, taken=2)
        for branch in ("long first", "short first"):
            self.assertEqual(self.call({"of": self.key(branch)})[1], long)
        self.hand_in("long first", short, taken=3, found=1)
        self.assertEqual(self.call({"of": self.key("long first")})[1], short)
        self.assertEqual(len(list((self.place / "store").glob("*.disk"))), 2)

    def test_the_folder_of_the_largest_build_is_kept(self):
        """Break: let go of what 4.7 GB of a build take, the folder with the most to save."""
        takes = SimpleNamespace(st_blocks=47 * 10**8 // 512)
        with mock.patch.object(folders.os, "fstat", return_value=takes), mock.patch.object(folders, "copy", lambda _, to: to.write_bytes(b"x")):
            self.assertEqual(self.folders.take(self.key("one"), folders.State("image", "head", 1, {}), 0, None), "kept, 4.7 GB")

    def test_a_folder_past_the_quota_leaves_the_one_before(self):
        """Break: take any size."""
        self.hand_in("one", b"small")
        with mock.patch.object(folders, "LARGEST", 0):
            self.assertIn("not kept", self.hand_in("one", b"large"))
        self.assertEqual(self.call({"of": self.key("one")})[1], b"small")

    def test_a_folder_without_room_leaves_the_one_before(self):
        """Breaks: fill the disk that each job writes to; or leave the half of a copy that failed."""
        self.hand_in("one", b"first")
        with mock.patch.object(folders, "FREE", float("inf")):
            self.assertIn("not kept", self.hand_in("one", b"second"))

        def breaks(_, to: Path):
            to.write_bytes(b"half")
            raise OSError("no space")

        with mock.patch.object(folders, "copy", breaks), self.assertRaises(ValueError):
            self.hand_in("one", b"third")
        self.assertEqual(self.call({"of": self.key("one")})[1], b"first")
        self.assertEqual(len(list((self.place / "store").glob("*.disk"))), 1)

    def test_the_one_used_longest_ago_goes_first(self):
        """Break: go by when a folder was handed in."""
        with mock.patch.object(folders, "UNUSED", float("inf")), mock.patch.object(folders, "STANDING", 2):
            for age, branch in enumerate(["one", "two"]):
                self.hand_in(branch, b"x")
                os.utime(self.folders.said(self.key(branch)), (1e9 + age, 1e9 + age))
            self.call({"of": self.key("one")})
            self.hand_in("three", b"x")
        self.assertEqual([self.call({"of": self.key(b)})[1] for b in ("one", "two", "three")], [b"x", None, b"x"])

    def test_two_days_without_a_job_end_a_folder(self):
        """Break: let the room alone decide."""
        self.hand_in("one", b"x")
        os.utime(self.folders.said(self.key("one")), (1e9, 1e9))
        self.hand_in("two", b"x")
        self.assertIsNone(self.call({"of": self.key("one")})[1])

    def test_a_start_begins_with_no_folder(self):
        """Break: keep what stands there; after a power cut a disk may lack a part and nothing tells."""
        self.hand_in("one", b"x")
        self.folders = folders.Folders(self.place / "store")
        self.assertEqual(self.call({"of": self.key("one")}), ({"state": None}, None))
        self.assertEqual(list((self.place / "store").iterdir()), [])

    def test_holes_stay_holes(self):
        """Break: copy a disk byte for byte: each folder then takes the disk's whole size."""
        disk = self.place / "sparse"
        with disk.open("wb") as file:
            file.seek(1 << 30)
            file.write(b"end")
        with disk.open("rb") as file:
            folders.copy(file.fileno(), self.place / "copy")
        self.assertEqual((self.place / "copy").stat().st_size, disk.stat().st_size)
        self.assertLess((self.place / "copy").stat().st_blocks * 512, 1 << 26)


class Jobs(unittest.TestCase):
    """What the machine of a job gets, and what stays of it. A stand-in for the machine writes the folder."""

    def setUp(self):
        place = tempfile.TemporaryDirectory()
        self.addCleanup(place.cleanup)
        self.place = Path(place.name)
        (self.place / "store").mkdir()
        self.image("1")
        for patch in (
            mock.patch.object(folders, "FREE", 0),
            mock.patch.object(job, "FOLDER", 1 << 12),
            mock.patch.object(job, "IMAGES", self.place / "images"),
            mock.patch.object(job, "FOLDERS", str(self.place / "socket")),
            mock.patch.object(job, "Machine", lambda *_: mock.Mock(run=self.runs)),
            mock.patch.object(job, "used", lambda: ""),
            mock.patch("builtins.print"),
        ):
            patch.start()
            self.addCleanup(patch.stop)
        self.service = socket.socket(socket.AF_UNIX)
        self.addCleanup(self.service.close)
        self.service.bind(str(self.place / "socket"))
        self.service.listen()
        kept_folders = folders.Folders(self.place / "store")

        def serve():
            while True:
                try:
                    call, _ = self.service.accept()
                except OSError:
                    return
                folders.answer(kept_folders, call)

        threading.Thread(target=serve, daemon=True).start()
        self.code = 0

    def image(self, name: str):
        """A newer image of the repository, made from the commit of that digit."""
        images = self.place / "images" / "ada"
        images.mkdir(parents=True, exist_ok=True)
        (images / f"loom.{name}.qcow2").touch()
        (images / f"loom.{name}.commit").write_text(name * 40)
        (images / "loom.qcow2").unlink(missing_ok=True)
        (images / "loom.qcow2").symlink_to(f"loom.{name}.qcow2")

    def runs(self, image, command, pieces, write, gone, kind, folder):
        self.got = {"image": image.name, "kind": kind, "files": b"".join(pieces), "folder": folder}
        if folder:
            self.got["held"] = folder.disk.read_bytes().rstrip(b"\0")
            folder.disk.write_bytes(command[0].encode())
        return self.code

    def job(self, says: str, files: dict[str, str] | None, head="a" * 40, repository="ada/loom", answer="tar", **folder) -> bytes:
        """What the caller hears of a job that writes `says` into its folder, where `files` differ from main."""
        listed = b"".join(f":100644 100644 {'0' * 40} {of} M\0{path}\0".encode() for path, of in (files or {}).items())
        order = {"repository": repository, "commit": "c" * 40, "command": [says], "send": "tar",
                 "folder": {"branch": "one", "kind": "tests", "who": "ada", "head": head, **folder}}
        line = answer if files is None else f"{answer.split()[0]} {len(listed)}{answer[len(answer.split()[0]):]}"
        came = json.dumps(order).encode() + b"\n" + line.encode() + b"\n" + listed + b"the files"
        ours, theirs = socket.socketpair()
        with ours, theirs, mock.patch("sys.stdin", mock.Mock(buffer=io.BytesIO(came))), mock.patch("sys.stdout", theirs):
            self.got = None
            job.main()
            theirs.close()
            heard = b""
            while piece := ours.recv(1 << 16):
                heard += piece
        return heard

    def test_a_job_builds_on_what_the_last_one_of_its_branch_left(self):
        """Breaks: hand in nothing; or give a content the time of each job that has it."""
        self.assertTrue(self.job("first", {"x.rs": "1" * 40}).startswith(b"base " + b"1" * 40 + b" built none\n"))
        first = self.got["folder"]
        self.assertEqual((self.got["held"], first.taken, self.got["files"]), (b"", None, b"the files"))
        heard = self.job("second", {"x.rs": "1" * 40, "y.rs": "2" * 40}, head="b" * 40)
        self.assertTrue(heard.startswith(b"base " + b"1" * 40 + b" built " + b"a" * 40 + b"\n"), heard)
        second = self.got["folder"]
        self.assertEqual((self.got["held"], second.times["x.rs"]), (b"first", first.times["x.rs"]))
        self.assertLess(first.times["x.rs"], second.taken)
        self.assertLess(second.taken, second.times["y.rs"])

    def test_nobody_else_gets_it(self):
        """Break: leave any of the words, or the repository, out of the folder's name."""
        self.job("first", {})
        for other in ({"branch": "two"}, {"kind": "lints"}, {"who": "grace"}):
            self.job("other", {}, **other)
            self.assertEqual(self.got["held"], b"", other)

    def test_a_new_line_of_history_begins_an_empty_folder(self):
        """Break: read the word and go on with the old one."""
        self.job("first", {"x.rs": "1" * 40})
        self.job("second", {"x.rs": "1" * 40}, answer="diff anew")
        self.assertEqual((self.got["held"], self.got["folder"].taken, self.got["kind"]), (b"", None, "diff"))

    def test_a_folder_that_no_job_can_go_on_with_makes_room(self):
        """Break: say that the job found none: the old one, which holds more, then stays for good."""
        self.job("x" * 20000, {})
        self.job("other line", {}, answer="diff anew")
        self.job("x" * 20000, {})
        self.assertEqual(self.got["held"], b"other line")
        self.image("2")
        self.image("3")
        self.job("other image", {})
        self.job("next", {})
        self.assertEqual(self.got["held"], b"other image")

    def test_a_folder_stays_over_its_own_image_while_that_is_one_of_two(self):
        """Breaks: hang it over the newest image; count one that is still tried; or go on with the third newest, which goes
        while a job starts."""
        self.job("first", {})
        self.image("2")
        self.assertTrue(self.job("second", {}).startswith(b"base " + b"1" * 40))
        self.assertEqual((self.got["image"], self.got["held"]), ("loom.1.qcow2", b"first"))
        (self.place / "images" / "ada" / "loom.3.qcow2").touch()
        self.job("third", {})
        self.assertEqual((self.got["image"], self.got["held"]), ("loom.1.qcow2", b"second"))
        self.image("3")
        self.assertTrue(self.job("fourth", {}).startswith(b"base " + b"3" * 40 + b" built none\n"))
        self.assertEqual((self.got["image"], self.got["held"]), ("loom.3.qcow2", b""))

    def test_an_image_that_a_job_chose_stays_when_the_next_one_comes(self):
        """Break: keep two. The older of them goes before the job's machine opened it."""
        images = self.place / "images" / "eve"
        images.mkdir(parents=True)

        def prepared(command, made, *_):
            made.touch()
            return re.match(b"(.*)", b"a" * 40)

        with (
            mock.patch.object(base, "STORE", self.place), mock.patch.object(base, "prepared", prepared),
            mock.patch.object(base, "state", side_effect="1234"), mock.patch.object(base.time, "time", side_effect=[1, 2, 3, 4]),
        ):
            for stand in (["1"], ["1", "2"], ["1", "2", "3"], ["2", "3", "4"]):
                base.main("eve/loom")
                self.assertEqual(sorted(image.name for image in images.glob("loom.*.qcow2")), [f"loom.{n}.qcow2" for n in stand])

    def test_a_command_cut_off_leaves_the_folder_before(self):
        """Break: hand in whatever the machine wrote."""
        self.job("first", {})
        self.code = job.TIMED_OUT
        self.job("cut", {})
        self.code = 1
        self.job("failed", {})
        self.assertEqual(self.got["held"], b"first")
        self.job("last", {})
        self.assertEqual(self.got["held"], b"failed")

    def test_a_folder_goes_whose_machine_broke_off(self):
        """Break: keep it: each later job of the branch would break off too."""
        self.job("first", {})
        self.code = job.BROKE
        self.job("broken", {})
        self.assertEqual(self.got["held"], b"first")
        self.code = 0
        self.assertIn(b" built none\n", self.job("next", {}))
        self.assertEqual(self.got["held"], b"")

    def test_a_folder_stays_when_the_caller_hangs_up(self):
        """Break: take the machine that is cut off then for one that broke off."""
        self.job("first", {})
        self.code = job.BROKE
        with mock.patch.object(job.select, "poll", lambda: mock.Mock(poll=lambda _: [(1, 16)])):
            self.job("left", {})
        self.code = 0
        self.job("next", {})
        self.assertEqual(self.got["held"], b"first")

    def test_the_door_reads_the_end_of_a_job_with_a_folder(self):
        """Break: take `base` with one commit alone for the line before the start."""
        for self.code in (0, 3):
            heard = self.job("first", {})
            self.assertEqual(door.code(heard[:200], heard[-100:]), self.code, heard)

    def test_a_job_without_a_list_builds_from_main_alone(self):
        """Break: hang a folder whose files nobody told."""
        self.job("first", {})
        self.assertIn(b"\nended ", self.job("second", None))
        self.assertIsNone(self.got["folder"])

    def test_a_project_without_a_recipe_has_none(self):
        """Break: give one to a repository that no recipe names."""
        with mock.patch.object(job, "stranger", lambda *_: self.place / "images" / "ada" / "loom.1.qcow2"):
            self.assertTrue(self.job("first", {}, repository="eve/loom").startswith(b"base none\n"))
        self.assertIsNone(self.got["folder"])

    def test_an_order_that_names_no_whole_folder_is_refused(self):
        """Break: take a word that is missing for an empty one: two branches then share a folder."""
        for wrong in ({"branch": ""}, {"kind": None}, {"head": "main"}):
            self.assertEqual(self.job("first", {}, **wrong), b"refused: no such folder\n", wrong)
        self.assertIsNone(self.got)


if __name__ == "__main__":
    unittest.main()
