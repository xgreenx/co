"""A made-up project with a setting of its own, tried as its versions would. A stand-in for `gh` plays GitHub.

python3 -I trial/trial_test.py
"""

import contextlib
import io
import os
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
import trial  # noqa: E402

# 3.0 and v2/b are pre-releases, 2.0 went live, and 1.0 did before it. 3.0 has a setting of its own.
GH = """#!/bin/sh
echo "$*" >> "$0.asked"
case "$*" in
"release list --repo a/b "*)
  [ ! -e "$0.hangs" ] || exec sleep 20
  [ ! -e "$0.silent" ] || {{ echo "HTTP 502" >&2; exit 1; }}
  printf '%s' '[{{"tagName":"3.0","isPrerelease":true}},{{"tagName":"v2/b","isPrerelease":true}},'
  printf '%s' '{{"tagName":"2.0","isPrerelease":false}},{{"tagName":"1.0","isPrerelease":false}}]' ;;
"api repos/a/b/contents/trial.toml?ref=3.0 "*) echo 'brings = "{moved}"'; echo 'later = 1' ;;
"api repos/a/b/contents/{moved}?ref=3.0 "*) echo three ;;
"api repos/a/b/contents/{brings}?ref=v2%2Fb "*) echo two-b ;;
"api repos/a/b/contents/{brings}?ref=2.0 "*) echo two ;;
*) echo "gh: Not Found (HTTP 404)" >&2; exit 1 ;;
esac
"""
SETTING = """
brings = "tools/next.txt"
command = ["/bin/sh", "tools/try.sh", "one"]
refused = "Bring a version live first."
"""


class Project(unittest.TestCase):
    def setUp(self) -> None:
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.at = Path(folder.name).resolve()
        self.kept = self.at / "versions"
        (self.at / "tools").mkdir()
        self.setting(SETTING)
        self.gh("tools/next.txt")
        self.tries("exit 0")
        back = os.getcwd()
        self.addCleanup(os.chdir, back)
        os.chdir(self.at)
        env = {"PATH": f"{self.at / 'bin'}:{os.environ['PATH']}", "GITHUB_REPOSITORY": "a/b"}
        for patched in (mock.patch.dict(os.environ, env), mock.patch.object(trial, "sleep")):
            patched.start()
            self.addCleanup(patched.stop)

    def setting(self, text: str) -> None:
        (self.at / "trial.toml").write_text(text)

    def gh(self, brings: str, moved: str = "tools/moved.txt") -> None:
        """GitHub, where v2/b and 2.0 hold the file `brings`, and 3.0 holds it at `moved`, as its own setting says."""
        (self.at / "bin").mkdir(exist_ok=True)
        (self.at / "bin/gh").write_text(GH.format(brings=brings, moved=moved))
        (self.at / "bin/gh").chmod(0o755)

    def tries(self, does: str) -> None:
        """The project's command: it keeps its words, then does `does`."""
        (self.at / "tools/try.sh").write_text(f'echo "$@" > ran\n{does}\n')

    def run_it(self, do: str) -> tuple[int, str]:
        """How the script ends, and what it prints."""
        said = io.StringIO()
        with mock.patch.object(sys, "argv", ["trial.py", do, str(self.kept)]), contextlib.redirect_stdout(said):
            try:
                code = trial.main()
            except trial.Refused as error:
                return 1, str(error)
        return code, said.getvalue()

    def brought(self) -> dict[str, str]:
        return {str(path.relative_to(self.kept)): path.read_text().strip() for path in self.kept.rglob("*") if path.is_file()}

    def test_each_version_back_to_the_last_that_went_live_brings_its_file(self) -> None:
        """Breaks: stop at the first version; go on past the one that went live; ask 3.0 at this change's path alone; name
        a pre-release as the one that went live."""
        self.assertEqual(self.run_it("versions"), (0, ""))
        self.assertEqual(self.brought(), {"00/3.0": "three", "01/v2/b": "two-b", "02/2.0": "two"})
        self.assertEqual(trial.live(self.kept).read_text(), "2.0")

    def test_the_project_s_command_gets_the_files_after_its_own_words(self) -> None:
        """Break: run it without them, or in the order of their names."""
        self.run_it("versions")
        self.assertEqual(self.run_it("try"), (0, ""))
        files = " ".join(str(self.kept / name) for name in ("00/3.0", "01/v2/b", "02/2.0"))
        self.assertEqual((self.at / "ran").read_text(), f"one {files}\n")

    def test_a_command_that_fails_fails_the_change_and_says_what_to_do(self) -> None:
        """Break: take any end of the command for a pass."""
        self.tries("exit 3")
        self.run_it("versions")
        code, said = self.run_it("try")
        self.assertEqual(code, 1)
        self.assertIn("::error::A version that may serve would refuse this change. Bring a version live first.", said)

    def test_another_file_is_asked_for_by_its_own_path(self) -> None:
        """Break: name one project's file in the script."""
        self.setting(SETTING.replace("tools/next.txt", "other/answers.sh"))
        self.gh("other/answers.sh")
        self.assertEqual(self.run_it("versions"), (0, ""))
        self.assertEqual(self.brought()["02/2.0"], "two")

    def test_a_version_without_the_file_is_named_and_the_others_are_fetched(self) -> None:
        """Breaks: end at it; pass over it without a word."""
        self.setting(SETTING.replace("tools/next.txt", "tools/new.txt"))
        code, said = self.run_it("versions")
        self.assertEqual((code, self.brought()), (0, {"00/3.0": "three"}))
        for tag in ("v2/b", "2.0"):
            self.assertIn(f"::warning::{tag} may serve and has no tools/new.txt", said)

    def test_where_no_version_has_the_file_the_command_does_not_run(self) -> None:
        """Break: run it on nothing."""
        self.setting(SETTING.replace("tools/next.txt", "tools/new.txt"))
        gh = self.at / "bin/gh"
        gh.write_text(gh.read_text().replace("tools/moved.txt?ref=3.0", "tools/moved.txt?ref=0.9"))
        code, _ = self.run_it("versions")
        self.assertEqual((code, self.brought()), (0, {}))
        code, said = self.run_it("try")
        self.assertEqual((code, (self.at / "ran").exists()), (0, False))
        self.assertIn("No version that may serve brings a file", said)

    def test_without_a_setting_nothing_is_asked_or_run(self) -> None:
        """Break: ask GitHub before the setting is read."""
        (self.at / "trial.toml").unlink()
        for do in ("versions", "try"):
            self.assertEqual(self.run_it(do), (0, "No trial.toml stands here: nothing is tried.\n"))
        self.assertFalse((self.at / "bin/gh.asked").exists() or (self.at / "ran").exists())

    def test_a_try_without_the_step_before_it_fails(self) -> None:
        """Break: take a folder that is not there for one without a version."""
        code, said = self.run_it("try")
        self.assertEqual((code, (self.at / "ran").exists()), (1, False))
        self.assertIn("the step `versions` comes first", said)

    def test_github_is_asked_three_times_and_then_blamed(self) -> None:
        """Break: take no answer for no version."""
        (self.at / "bin/gh.silent").touch()
        with contextlib.redirect_stderr(io.StringIO()):
            code, said = self.run_it("versions")
        self.assertEqual(code, 1)
        self.assertIn("no fault of this change", said)
        self.assertEqual(len((self.at / "bin/gh.asked").read_text().splitlines()), 3)

    def test_a_call_that_github_never_answers_ends(self) -> None:
        """Break: ask without a deadline."""
        (self.at / "bin/gh.hangs").touch()
        began = time.monotonic()
        with contextlib.redirect_stderr(io.StringIO()), mock.patch.object(trial, "DEADLINE", 0.2, create=True):
            code, said = self.run_it("versions")
        self.assertEqual(code, 1)
        self.assertIn("no fault of this change", said)
        self.assertLess(time.monotonic() - began, 10)

    def test_a_setting_that_does_not_read_is_refused(self) -> None:
        """Break: pass over a key that nobody knows, a path out of the project, or a command without a word."""
        for text in (
            SETTING + 'then = "more"\n',
            SETTING.replace("tools/next.txt", "../next.txt"),
            SETTING.replace("tools/next.txt", "next.txt?ref=main"),
            SETTING.replace('["/bin/sh", "tools/try.sh", "one"]', "[]"),
            SETTING.replace('brings = "tools/next.txt"', ""),
            "brings =",
        ):
            with self.subTest(text):
                self.setting(text)
                code, said = self.run_it("versions")
                self.assertEqual(code, 1)
                self.assertIn("trial.toml", said)
                self.assertFalse(self.kept.exists())


if __name__ == "__main__":
    unittest.main()
