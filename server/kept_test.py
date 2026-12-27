"""The build folder of a branch: which files count as new in it, and who gets it.

python3 -I server/kept_test.py
"""
import os
import socket
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent / "host"))
import folders  # noqa: E402
import kept  # noqa: E402


class Difference(unittest.TestCase):
    """The files are read from what git itself writes."""

    def setUp(self):
        place = tempfile.TemporaryDirectory()
        self.addCleanup(place.cleanup)
        self.place = Path(place.name)
        self.git("init", "-q")
        for name, text in {"a b/c d.rs": "one\n", "gone.rs": "gone\n", "mode.sh": "x\n", "same.rs": "same\n"}.items():
            self.write(name, text.encode())
        self.git("add", "-A")
        self.git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "main")

    def git(self, *words) -> bytes:
        env = {"PATH": os.environ["PATH"], "GIT_CONFIG_GLOBAL": "/dev/null", "GIT_CONFIG_SYSTEM": "/dev/null"}
        return subprocess.run(["git", "-C", str(self.place), *words], check=True, stdout=subprocess.PIPE, env=env).stdout

    def write(self, name: str, content: bytes):
        path = self.place / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content)

    def difference(self) -> bytes:
        self.git("add", "-A")
        return self.git("diff", "--cached", "--binary", "--full-index", "--no-renames", "HEAD")

    def test_each_changed_file_has_its_own_content(self):
        """Breaks: read a name up to its first space; or take a line of a file for a header."""
        self.write("a b/c d.rs", b"diff --git a/same.rs b/same.rs\nindex " + b"0" * 40 + b".." + b"1" * 40 + b"\n")
        self.write("new.bin", bytes(range(256)) * 9)
        (self.place / "gone.rs").unlink()
        (self.place / "mode.sh").chmod(0o755)
        found = kept.changed(self.difference())
        self.assertEqual(found, {
            "a b/c d.rs": self.git("hash-object", "a b/c d.rs").decode().strip(),
            "new.bin": self.git("hash-object", "new.bin").decode().strip(),
            "gone.rs": "0" * 40,
            "mode.sh": None,
        })

    def test_a_name_that_git_quotes_is_not_guessed(self):
        """Break: pass over a header that does not match."""
        self.write("ta\tb.rs", b"x\n")
        with self.assertRaises(kept.Unread):
            kept.changed(self.difference())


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

    def test_a_changed_mode_is_always_new(self):
        """Break: compare two files without a hash as equal."""
        self.assertEqual(self.times({"a": None}, {"a": None}), {"a": 2})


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

    def hand_in(self, branch: str, content: bytes, taken=1) -> str:
        disk = self.place / "disk"
        disk.write_bytes(content)
        state = {"image": "co.1.qcow2", "head": "a" * 40, "taken": taken, "files": {"a": ["1", 5]}}
        return self.call({"take": self.key(branch), "state": state}, disk)[0]["did"]

    def key(self, branch: str, who="ada") -> str:
        return folders.key("Ada/loom", branch, "tests", who)

    def test_a_branch_gets_back_its_last_folder_alone(self):
        """Breaks: leave the branch or who asked out of the key; or keep the first folder in place of the last."""
        self.hand_in("one", b"first", taken=1)
        self.hand_in("one", b"last", taken=2)
        said, disk = self.call({"of": self.key("one")})
        self.assertEqual((said["state"]["taken"], said["state"]["files"], disk), (2, {"a": ["1", 5]}, b"last"))
        for other in (self.key("two"), self.key("one", who="grace")):
            self.assertEqual(self.call({"of": other}), ({"state": None}, None))
        self.assertEqual(len(list((self.place / "store").glob("*.disk"))), 1)

    def test_a_folder_past_the_quota_leaves_the_one_before(self):
        """Break: take any size."""
        self.hand_in("one", b"small")
        with mock.patch.object(folders, "LARGEST", 0):
            self.assertIn("not kept", self.hand_in("one", b"large"))
        self.assertEqual(self.call({"of": self.key("one")})[1], b"small")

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

    def test_a_start_takes_away_what_a_stop_left(self):
        """Break: keep each disk; the room counts only those that a folder names."""
        self.hand_in("one", b"x")
        (self.place / "store" / "left.1.disk").touch()
        folders.Folders(self.place / "store")
        self.assertEqual(len(list((self.place / "store").glob("*.disk"))), 1)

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


if __name__ == "__main__":
    unittest.main()
