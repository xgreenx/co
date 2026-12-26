"""A made-up repository of `co` with an origin beside it, whose next number is cut. A stand-in for `gh` plays GitHub.

python3 -I changes/number_test.py
"""

import contextlib
import io
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
# `changes.py` refuses a folder beside it.
sys.dont_write_bytecode = True
import number  # noqa: E402

# It answers from the files beside it and keeps the arguments of the request that it opens.
GH = """#!/bin/sh
case "$1 $2" in
"release list") cat "$0.releases" ;;
"pr list") cat "$0.open" ;;
"pr create") [ ! -e "$0.refuses" ] || { echo "no place is free" >&2; exit 1; }
  printf '%s\\n' "$@" > "$0.opened"; echo https://github.com/acme/co/pull/8 ;;
*) exit 1 ;;
esac
"""

# The request of a number, and two that are none: one of a change, and one from a copy of the repository.
OPEN = {"url": "https://github.com/acme/co/pull/7", "headRefName": "version-0.3.1", "isCrossRepository": False}
OTHERS = [
    {"url": "https://github.com/acme/co/pull/6", "headRefName": "a-change", "isCrossRepository": False},
    {"url": "https://github.com/acme/co/pull/5", "headRefName": "version-9.9.9", "isCrossRepository": True},
]


class Numbers(unittest.TestCase):
    def setUp(self) -> None:
        folder = Path(self.enterContext(tempfile.TemporaryDirectory())).resolve()
        self.origin, self.clone, self.gh = folder / "origin.git", folder / "clone", folder / "bin" / "gh"
        self.gh.parent.mkdir()
        self.gh.write_text(GH)
        self.gh.chmod(0o755)
        self.answers("open", [])
        people = {f"GIT_{who}_{what}": "t@t" for who in ("AUTHOR", "COMMITTER") for what in ("NAME", "EMAIL")}
        alone = {"GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}
        path = f"{self.gh.parent}{os.pathsep}{os.environ['PATH']}"
        self.enterContext(mock.patch.dict(os.environ, {**people, **alone, "PATH": path}))
        self.enterContext(mock.patch.object(number, "HERE", self.clone / "changes"))
        self.git("init", "--quiet", "--bare", "--initial-branch=main", str(self.origin), at=folder)
        self.git("clone", "--quiet", str(self.origin), str(self.clone), at=folder)
        self.write("CHANGELOG.md", "# Changes\n\n## 0.3.0\n\n**Changed**\n\n- One.\n")
        self.write("crates/co-cli/Cargo.toml", '[package]\nname = "co-cli"\nversion = "0.3.0"\n')
        self.write("Cargo.lock", '[[package]]\nname = "a"\nversion = "0.3.0"\n\n[[package]]\nname = "co-cli"\nversion = "0.3.0"\n')
        for script in ("changes.py", "number.py"):
            self.write(f"changes/{script}", (HERE / script).read_text())
        self.state()
        self.git("tag", "0.3.0")
        self.git("push", "--quiet", "origin", "0.3.0")

    def git(self, *args: str, at: Path | None = None) -> str:
        done = subprocess.run(("git", *args), cwd=at or self.clone, check=True, capture_output=True, text=True)
        return done.stdout.strip()

    def write(self, file: str, text: str) -> None:
        path = self.clone / file
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(text)

    def state(self) -> str:
        """Pushes the files as a state of main and answers its commit."""
        self.git("add", ".")
        self.git("commit", "--quiet", "-m", "a state")
        self.git("push", "--quiet", "origin", "HEAD:main")
        return self.git("rev-parse", "HEAD")

    def answers(self, name: str, answer: list[dict[str, object]]) -> None:
        self.gh.with_name(f"gh.{name}").write_text(json.dumps(answer))

    def released(self, *states: tuple[str, bool]) -> None:
        """GitHub's releases, the newest first: each tag, and whether it is a pre-release."""
        self.answers("releases", [{"tagName": tag, "isPrerelease": pre, "isDraft": False} for tag, pre in states])

    def noted(self, note: str) -> str:
        """A state of main with `note`, which served, and open requests that are no number's."""
        self.answers("open", OTHERS)
        self.write(f"changes/{note}", "- Two.\n")
        commit = self.state()
        self.released((f"main-{commit[:8]}", False), ("0.3.0", False))
        return commit

    def notes(self, branch: str) -> list[str]:
        """The notes that `branch` holds."""
        held = self.git("ls-tree", "--name-only", branch, "changes/", at=self.origin).splitlines()
        return [file for file in held if file.endswith(".md")]

    def cut(self) -> str:
        """What the script prints."""
        with contextlib.redirect_stdout(io.StringIO()) as said:
            number.main([])
        return said.getvalue().strip()

    def looked(self) -> tuple[str, str]:
        """What a look alone prints, on standard output and on standard error."""
        with contextlib.redirect_stdout(io.StringIO()) as said, contextlib.redirect_stderr(io.StringIO()) as why:
            number.main(["due"])
        return said.getvalue(), why.getvalue()

    def not_due(self) -> str:
        with contextlib.redirect_stderr(io.StringIO()) as why:
            number.main([])
        self.assertEqual(self.git("branch", "--list", "version-*", at=self.origin), "")
        self.assertFalse(self.gh.with_name("gh.opened").exists())
        return why.getvalue()

    def test_a_note_brings_the_next_number(self) -> None:
        """Breaks: grow the last number for a note that asks something; move the number of another package too."""
        for note, following in (("a.changed.md", "0.3.1"), ("a.do.md", "0.4.0")):
            with self.subTest(note):
                self.noted(note)

                self.assertEqual(self.cut(), "https://github.com/acme/co/pull/8")

                branch = f"version-{following}"
                self.assertEqual(
                    self.git("diff", "--name-only", f"main...{branch}", at=self.origin).splitlines(),
                    ["CHANGELOG.md", "Cargo.lock", f"changes/{note}", "crates/co-cli/Cargo.toml"],
                )
                self.assertIn(f"## {following}\n", self.git("show", f"{branch}:CHANGELOG.md", at=self.origin))
                self.assertIn("- Two.", self.git("show", f"{branch}:CHANGELOG.md", at=self.origin))
                lock = self.git("show", f"{branch}:Cargo.lock", at=self.origin)
                self.assertIn('name = "a"\nversion = "0.3.0"', lock)
                self.assertIn(f'name = "co-cli"\nversion = "{following}"', lock)
                message = self.git("log", "-1", "--format=%B", branch, at=self.origin)
                self.assertTrue(message.startswith(f"chore: version {following}\n"), message)
                self.assertIn("Signed-off-by: ", message)
                opened = self.gh.with_name("gh.opened").read_text().splitlines()
                self.assertIn("--draft", opened)
                self.assertEqual(self.git("worktree", "list").count("\n"), 0, "its checkout is gone")
                (self.clone / "changes" / note).unlink()

    def test_the_newest_state_that_served_is_numbered(self) -> None:
        """Break: tell the notes of the newest state, which nobody has tried."""
        served = self.noted("a.changed.md")
        self.write("changes/b.do.md", "- Three.\n")
        untried = self.state()
        self.released((f"main-{untried[:8]}", True), (f"main-{served[:8]}", False), ("0.3.0", False))

        self.cut()

        self.assertIn("- Two.", self.git("show", "version-0.3.1:CHANGELOG.md", at=self.origin))
        self.assertNotIn("- Three.", self.git("show", "version-0.3.1:CHANGELOG.md", at=self.origin))
        self.assertEqual(self.notes("version-0.3.1"), ["changes/b.do.md"])

    def test_a_note_edited_since_waits_for_the_next_number(self) -> None:
        """Break: cut the number from the state that served, and it conflicts with main from the start."""
        self.write("changes/edited.do.md", "- An early text.\n")
        self.write("changes/renamed.changed.md", "- A text that moves.\n")
        self.noted("a.changed.md")
        self.write("changes/edited.do.md", "- A later text.\n")
        self.git("mv", "changes/renamed.changed.md", "changes/moved.changed.md")
        main = self.state()

        self.cut()

        self.assertEqual(self.git("rev-parse", "version-0.3.1^", at=self.origin), main)
        log = self.git("show", "version-0.3.1:CHANGELOG.md", at=self.origin)
        self.assertIn("- Two.", log)
        self.assertNotIn("text", log)
        self.assertEqual(self.notes("version-0.3.1"), ["changes/edited.do.md", "changes/moved.changed.md"])
        self.assertEqual(self.git("show", "version-0.3.1:changes/edited.do.md", at=self.origin), "- A later text.")

    def test_a_look_alone_opens_nothing(self) -> None:
        """Breaks: cut what it names; print why no number is due where a caller reads the number."""
        served = self.noted("a.changed.md")
        self.assertEqual(self.looked(), (f"co 0.3.1 is due, from main at {served[:8]}\n", ""))
        self.assertEqual(self.git("branch", "--list", "version-*", at=self.origin), "")
        self.assertFalse(self.gh.with_name("gh.opened").exists())

        self.answers("open", [OPEN])
        self.assertEqual(self.looked(), ("", "https://github.com/acme/co/pull/7 is open\n"))

    def test_a_request_that_was_refused_is_opened_by_the_next_call(self) -> None:
        """Break: cut the number again, and its push is refused, for the branch is there with another commit."""
        served = self.noted("a.changed.md")
        refuses = self.gh.with_name("gh.refuses")
        refuses.touch()
        with self.assertRaisesRegex(number.Failed, "no place is free"):
            number.main([])
        left = self.git("rev-parse", "version-0.3.1", at=self.origin)
        self.noted("b.changed.md")
        refuses.unlink()

        self.assertEqual(self.cut(), "https://github.com/acme/co/pull/8")

        self.assertEqual(self.git("rev-parse", "version-0.3.1", at=self.origin), left)
        self.assertIn(f"`main` at {served[:8]} served", self.gh.with_name("gh.opened").read_text())

    def test_a_branch_that_names_no_state_is_not_opened(self) -> None:
        """Break: open a request whose text names a state that its notes are not of."""
        self.noted("a.changed.md")
        self.git("push", "--quiet", "origin", "HEAD:refs/heads/version-0.3.1")

        with self.assertRaisesRegex(number.Failed, "version-0.3.1 names no state"):
            number.main([])

        self.assertFalse(self.gh.with_name("gh.opened").exists())

    def test_nothing_is_cut_without_a_reason(self) -> None:
        with self.subTest("no state served"):
            self.released(("0.3.0", False))
            self.assertIn("no state of main has served", self.not_due())
        with self.subTest("no note"):
            commit = self.git("rev-parse", "HEAD")
            self.released((f"main-{commit[:8]}", False))
            self.assertIn("has no note", self.not_due())
        with self.subTest("each note edited since"):
            self.noted("a.do.md")
            self.write("changes/a.do.md", "- Another text.\n")
            self.state()
            self.assertIn("has no note", self.not_due())
        with self.subTest("an open request"):
            # The note makes the next number another one than the open request has.
            self.noted("a.do.md")
            self.answers("open", [*OTHERS, OPEN])
            self.assertIn("https://github.com/acme/co/pull/7 is open", self.not_due())
            self.answers("open", [])
        with self.subTest("a number on its way"):
            self.write("crates/co-cli/Cargo.toml", '[package]\nname = "co-cli"\nversion = "0.3.1"\n')
            self.state()
            self.assertIn("0.3.1 is on its way", self.not_due())

    def test_a_number_that_is_not_published_yet_waits(self) -> None:
        self.noted("a.changed.md")
        self.git("push", "--quiet", "--delete", "origin", "0.3.0")
        self.git("tag", "--delete", "0.3.0")

        self.assertIn("0.3.0 is not published yet", self.not_due())


if __name__ == "__main__":
    unittest.main()
