#!/usr/bin/env python3
"""Tries a change as the versions that may serve would try it before they install it, in any project with releases on
GitHub. Run in the project's folder, whose `trial.toml` says how; without one nothing is tried.

    trial.py versions <folder>  fetches into <folder> the file that each version brings, before the change's code runs,
                                and writes the tag of the version that went live last to <folder>.live
    trial.py try <folder>       runs the project's command on those files, and exits 1 where it fails

`trial.toml` has `brings`, the file's path in the project; `command`, the words that try the change, which the files
follow, the newest version's first; and, if you like, `refused`: what to do where one refuses it. A version that is no
pre-release went live: it may serve, and so may each newer one.
"""

import argparse
import json
import os
import re
import subprocess
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path
from time import sleep
from urllib.parse import quote

SETTING = Path("trial.toml")
PAUSES = (5, 20)
# How many seconds one call may take, its answer included.
DEADLINE = 30
LISTED = 100


class Refused(Exception):
    """A setting that does not read, or no answer of GitHub's."""


class NoFile(Exception):
    """GitHub has no such file."""


def a_path(brings: object) -> str:
    """`brings`, where it names a file in the project."""
    if isinstance(brings, str) and re.fullmatch(r"[\w.-]+(/[\w.-]+)*", brings, re.ASCII):
        if not {".", ".."} & set(brings.split("/")):
            return brings
    raise Refused(f"{SETTING}: `brings` is no path in the project: {brings!r}")


@dataclass(frozen=True)
class Setting:
    """What `trial.toml` says."""

    brings: str
    command: list[str]
    refused: str = ""

    def __post_init__(self) -> None:
        a_path(self.brings)
        words = self.command
        if not isinstance(words, list) or not words or not all(isinstance(word, str) and word for word in words):
            raise Refused(f"{SETTING}: `command` is a list of words, one at least")
        if not isinstance(self.refused, str):
            raise Refused(f"{SETTING}: `refused` is no text")

    @staticmethod
    def read() -> "Setting | None":
        """The setting of the project in this folder; none without the file."""
        try:
            text = SETTING.read_text()
        except FileNotFoundError:
            return None
        try:
            return Setting(**tomllib.loads(text))
        except (tomllib.TOMLDecodeError, TypeError) as error:
            raise Refused(f"{SETTING} does not read: {error}") from error


@dataclass(frozen=True)
class Release:
    """A version as `gh release list` names it."""

    tagName: str
    isPrerelease: bool


def ask(*words: str) -> str:
    """What `gh` answers, asked three times at most."""
    for pause in (*PAUSES, None):
        try:
            done = subprocess.run(["gh", *words], capture_output=True, text=True, timeout=DEADLINE)
        except subprocess.TimeoutExpired as error:
            print(error, file=sys.stderr)
        else:
            if done.returncode == 0:
                return done.stdout
            if "HTTP 404" in done.stderr:
                raise NoFile
            sys.stderr.write(done.stderr)
        if pause is not None:
            sleep(pause)
    raise Refused(
        f'GitHub did not answer "gh {" ".join(words[:2])}" in three tries. That is no fault of this change: run the job again.'
    )


def held(repository: str, tag: str, path: str) -> str:
    """The file at `path` as the version `tag` holds it."""
    asked = f"repos/{repository}/contents/{path}?ref={quote(tag, safe='')}"
    return ask("api", asked, "-H", "Accept: application/vnd.github.raw")


def brought(repository: str, tag: str, setting: Setting) -> str:
    """The file that the version `tag` brings: where its own setting names it, else where this change's does."""
    try:
        own = a_path(tomllib.loads(held(repository, tag, str(SETTING))).get("brings"))
        return held(repository, tag, own)
    except NoFile:
        return held(repository, tag, setting.brings)
    except tomllib.TOMLDecodeError as error:
        raise Refused(f"{SETTING} of {tag} does not read: {error}") from error


def live(folder: Path) -> Path:
    """The file beside `folder` that names the version that went live last."""
    return folder.with_name(f"{folder.name}.live")


def versions(setting: Setting, folder: Path) -> None:
    """Fetches what each version that may serve brings: the newest one's below `00`, by its tag, and so on; and names
    the one that went live last."""
    repository = os.environ["GITHUB_REPOSITORY"]
    listed = ask(
        "release", "list", "--repo", repository, "--exclude-drafts", "--limit", str(LISTED), "--json", "tagName,isPrerelease"
    )
    for at, release in enumerate(Release(**one) for one in json.loads(listed)):
        tag = release.tagName
        try:
            text = brought(repository, tag, setting)
            file = folder / f"{at:02}" / tag
            file.parent.mkdir(parents=True)
            file.write_text(text)
        except NoFile:
            print(f"::warning::{tag} may serve and has no {setting.brings}: this change is not tried as it would try it.")
        if not release.isPrerelease:
            live(folder).write_text(tag)
            return


def tries(setting: Setting, folder: Path) -> int:
    """Runs the project's command on the files in `folder`."""
    if not folder.is_dir():
        raise Refused(f"no folder {folder}: the step `versions` comes first")
    files = sorted(str(path) for path in folder.rglob("*") if path.is_file())
    if not files:
        print("No version that may serve brings a file to try this change by.")
        return 0
    try:
        code = subprocess.run([*setting.command, *files]).returncode
    except OSError as error:
        raise Refused(f"{SETTING}: `command` does not start: {error}") from error
    if code:
        print(f"::error::A version that may serve would refuse this change. {setting.refused}".rstrip())
    return 1 if code else 0


def main() -> int:
    parser = argparse.ArgumentParser(description="Tries a change as the versions that may serve would.")
    parser.add_argument("do", choices=["versions", "try"])
    parser.add_argument("folder", type=Path)
    args = parser.parse_args()
    setting = Setting.read()
    if setting is None:
        print(f"No {SETTING} stands here: nothing is tried.")
        return 0
    if args.do == "try":
        return tries(setting, args.folder.resolve())
    args.folder.mkdir()
    versions(setting, args.folder)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Refused as error:
        print(f"::error::{error}")
        sys.exit(1)
