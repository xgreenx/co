#!/usr/bin/env python3
"""Writes the licence texts of all code inside the `co` program to standard output.

    licences.py <target triple>

The crates are those cargo links for that target, by each Cargo.lock, into the program and into every clippy that it
carries, whose sources clippy/fetch.sh brought before. For each it takes every licence file
of its package and every comment in its sources that holds a copyright line, and the notices of Rust's own library from
the toolchain. crates.toml holds the licences a crate may name and the crates without a licence file. Exits 1 when a
crate names another licence, a text is missing or a line of crates.toml fits no crate.
"""

import collections
import dataclasses
import html.parser
import json
import re
import subprocess
import sys
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent
LICENCE = re.compile(r"licen[cs]e|copying|copyright|notice", re.I)
# Words of the grants themselves: a notice, a list or a licence's bare name holds none of them.
GRANT = re.compile(
    r"permission is hereby granted|permission to use, copy, modify, and/or distribute this software"
    r"|terms and conditions for use, reproduction|this is free and unencumbered software"
    r"|boost software license|redistribution and use in source and binary forms|unicode license|cc0 1\.0 universal"
    r"|freely, subject to the following restrictions",
    re.I,
)
SOURCES = {".c", ".cc", ".cpp", ".h", ".hpp", ".m", ".metal", ".rs", ".s", ".S"}
NOT_BUILT = {"benches", "examples", "tests"}
COPYRIGHT = re.compile(r"copyright\s*(?:\(c\)|©|\d{4})|\(c\)\s*\d{4}", re.I)
COMMENT = re.compile(r"\s*//")
RULE = "=" * 100


class Missing(Exception):
    """A text the file has to hold and that was not found."""


@dataclasses.dataclass(frozen=True)
class Crate:
    name: str
    version: str
    license: str
    repository: str
    authors: tuple[str, ...]
    folder: Path

    def __str__(self) -> str:
        return f"{self.name} {self.version}"

    def files(self) -> list[Path]:
        return sorted(f for f in self.folder.rglob("*") if f.is_file())

    def texts(self) -> list[str]:
        """The licence files of the package, those beside others' code in it included."""
        found = [f for f in self.files() if LICENCE.search(f.name) and f.suffix not in SOURCES]
        return [text for f in found if (text := f.read_text(errors="replace").strip())]

    def notices(self) -> list[str]:
        """The comments in the sources that hold a copyright line, each once."""
        found: dict[str, None] = {}
        for file in self.files():
            if file.suffix in SOURCES and not NOT_BUILT & set(file.relative_to(self.folder).parts):
                found.update(dict.fromkeys(comments(file.read_text(errors="replace"))))
        return list(found)

    def mit(self) -> str:
        """The standard MIT text, for a crate that allows MIT and ships no text."""
        if "MIT" not in self.license:
            raise Missing(f"{self}: crates.toml says MIT, its Cargo.toml says {self.license}")
        holders = ", ".join(self.authors) or f"the authors of {self.name}, {self.repository}"
        return f"MIT License\n\nCopyright (c) {holders}\n\n{(HERE / 'mit.txt').read_text().strip()}"


def comments(source: str) -> list[str]:
    """The blocks of whole comment lines that hold a copyright line, and such a line that stands elsewhere."""
    blocks: list[list[str]] = [[]]
    inside = False
    for line in source.splitlines():
        inside = inside or line.lstrip().startswith("/*")
        if inside or COMMENT.match(line):
            blocks[-1].append(line.rstrip())
        else:
            blocks += [[line.strip()], []] if COPYRIGHT.search(line) else [[]]
        inside = inside and "*/" not in line
    texts = ("\n".join(block) for block in blocks)
    return [text for text in texts if COPYRIGHT.search(text)]


class Text(html.parser.HTMLParser):
    """The text of an HTML page."""

    def __init__(self) -> None:
        super().__init__()
        self.parts: list[str] = []
        self.hidden = False

    def handle_starttag(self, tag: str, attrs: list[tuple[str, str | None]]) -> None:
        self.hidden = self.hidden or tag in ("script", "style")

    def handle_endtag(self, tag: str) -> None:
        self.hidden = self.hidden and tag not in ("script", "style")

    def handle_data(self, data: str) -> None:
        if not self.hidden:
            self.parts.append(data)

    @classmethod
    def of(cls, page: str) -> str:
        text = cls()
        text.feed(page)
        text.close()
        return re.sub(r"\n\s*\n+", "\n\n", "".join(text.parts)).strip()


def run(*command: str) -> str:
    return subprocess.run(command, check=True, stdout=subprocess.PIPE, text=True).stdout


def linked(manifest: Path, package: str, target: str) -> list[Crate]:
    """The crates of others inside what `package` of `manifest` builds."""
    of = ("--locked", "--manifest-path", str(manifest))
    tree = run("cargo", "tree", *of, "-p", package, "-e", "normal,no-proc-macro", "--target", target,
               "--prefix", "none", "--no-dedupe", "-f", "{p}")
    names = {tuple(line.split(" ")[:2]) for line in tree.splitlines() if line}
    packages = json.loads(run("cargo", "metadata", *of, "--format-version", "1", "--filter-platform", target))
    return [
        Crate(p["name"], p["version"], p["license"] or "", p["repository"] or "", tuple(p["authors"]),
              Path(p["manifest_path"]).parent)
        for p in packages["packages"]
        if p["source"] and (p["name"], "v" + p["version"]) in names
    ]


def crates(target: str) -> list[Crate]:
    """The crates of others inside the program."""
    root = HERE.parent
    found = set(linked(root / "Cargo.toml", "co-cli", target))
    for manifest in sorted(root.glob("clippy/*/Cargo.toml")):
        found.update(linked(manifest, "co-clippy", target))
        # Its own crates share the texts at its root.
        folder = manifest.parent / "source/src/tools/clippy"
        with (folder / "Cargo.toml").open("rb") as file:
            clippy = tomllib.load(file)["package"]
        found.add(Crate(clippy["name"], clippy["version"], clippy["license"], clippy["repository"], (), folder))
    return sorted(found, key=str)


def texts(found: list[Crate]) -> dict[Crate, list[str]]:
    """Each crate's licence texts."""
    with (HERE / "crates.toml").open("rb") as file:
        table = tomllib.load(file)
    accepted: set[str] = set(table["accepted"])
    same_as: dict[str, str] = table["same_as"]
    mit: set[str] = set(table["mit"]["crates"])
    from_repository: dict[str, str] = table["from_repository"]
    by_name = {crate.name: crate for crate in found}
    result: dict[Crate, list[str]] = {}
    strange = [crate for crate in found if crate.license not in accepted]
    errors = [f"{crate} ({crate.repository}): crates.toml accepts no licence '{crate.license}'" for crate in strange]
    for crate in found:
        own, key = crate.texts(), str(crate)
        covered = any(GRANT.search(re.sub(r"\s+", " ", text)) for text in own)
        listed = key in same_as or key in mit or key in from_repository
        same_as_name = same_as.pop(key, None)
        file_name = from_repository.pop(key, None)
        by_mit = key in mit
        mit.discard(key)
        if covered and listed:
            errors.append(f"{crate}: its package holds a licence text, so its line in crates.toml goes")
        elif covered:
            result[crate] = own
        elif file_name:
            result[crate] = [*own, (HERE / file_name).read_text().strip()]
        elif by_mit:
            result[crate] = [*own, crate.mit()]
        elif same_as_name:
            other = by_name.get(same_as_name)
            if other and other.repository == crate.repository and other.texts():
                result[crate] = [*own, *other.texts()]
            else:
                errors.append(f"{crate}: {same_as_name} is no crate of its repository with a licence text")
        else:
            errors.append(f"{crate} ({crate.license}, {crate.repository}): no text of a licence in its package")
    unused = {*same_as, *mit, *from_repository, *(accepted - {crate.license for crate in found})}
    errors += [f"{key}: in crates.toml, but not in the program" for key in sorted(unused)]
    if errors:
        raise Missing("\n".join(errors))
    return result


def section(title: str, text: str) -> str:
    return f"{RULE}\n{title}\n{RULE}\n\n{text}\n"


def page(target: str) -> str:
    found = crates(target)
    if not found:
        raise Missing(f"cargo names no crate for {target}")
    users: dict[str, list[Crate]] = collections.defaultdict(list)
    for crate, own in texts(found).items():
        for text in dict.fromkeys(own):
            users[text].append(crate)
    library = Path(run("rustc", "--print", "sysroot").strip()) / "share/doc/rust/COPYRIGHT-library.html"
    if not library.is_file():
        raise Missing(f"the toolchain holds no {library}")
    mit = (HERE / "mit.txt").read_text().strip()
    parts = [
        f"The `co` program for {target} contains the code of others listed here, under these licences.\n",
        section("Crates", "\n".join(f"{c}  {c.license}  {c.repository}".rstrip() for c in found)),
        *(section("Licence of " + ", ".join(map(str, by)), text) for text, by in users.items()),
        *(section(f"Notices in the sources of {c}", "\n\n".join(n)) for c in found if (n := c.notices())),
        section("The MIT License, for notices above that name it without its text", mit),
        section("Rust's standard library", Text.of(library.read_text())),
    ]
    return "\n".join(parts)


def main() -> int:
    if len(sys.argv) != 2:
        print(__doc__, file=sys.stderr)
        return 2
    try:
        sys.stdout.write(page(sys.argv[1]))
    except Missing as error:
        print(f"licences: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
