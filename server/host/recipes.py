"""The repositories that this server has a recipe for: `guest/repositories/` holds those of public ones, `guest/private/` those of
private ones, which only root, the user `job` and the group `private` read.

usage: recipes.py. Takes away what lies here of a repository that has no recipe in its place any more: images, packs, notes.
"""
import re
from dataclasses import dataclass
from pathlib import Path

GUEST = Path(__file__).resolve().parent.parent / "guest"
STORE = Path("/var/lib/build-server")
NAME = re.compile(r"[A-Za-z0-9-]{1,39}/[A-Za-z0-9_-][A-Za-z0-9._-]{0,99}")


@dataclass(frozen=True)
class Kind:
    """One of the two sorts of repositories: where its recipes and its images lie."""

    recipes: str
    images: str

    def folder(self) -> Path:
        return STORE / self.images

    def names(self) -> list[str]:
        """Each repository of this kind, as its recipe spells it."""
        top = GUEST / self.recipes
        return sorted(str(path.relative_to(top)).removesuffix(".env") for path in top.glob("*/*.env"))

    def named(self, repository: str) -> str | None:
        """The recipe's own spelling of `repository`, since GitHub reads a name in any case; None without a recipe."""
        return next((name for name in self.names() if name.lower() == repository.lower()), None)

    def files(self, repository: str) -> list[Path]:
        """The files of its recipe, and of no other's: `ada/loom` is no part of `ada/loom.rs`."""
        top = GUEST / self.recipes
        ends = ("env", "sh", "build.sh", "root.sh", "job.sh")
        return [path for end in ends if (path := top / f"{repository}.{end}").exists()]


PUBLIC = Kind("repositories", "images")
PRIVATE = Kind("private", "private")


def strays(kind: Kind) -> list[Path]:
    """What lies among the images of `kind` and belongs to none of its repositories."""
    ends = r"(\.\d+)?\.(qcow2|commit|recipe|full|state|pack|new|part|lock)"
    known = kind.names()
    return [
        path for path in sorted(kind.folder().glob("*/*"))
        if not any(re.fullmatch(re.escape(name) + ends, str(path.relative_to(kind.folder()))) for name in known)
    ]


if __name__ == "__main__":
    for each in (PUBLIC, PRIVATE):
        for path in strays(each):
            path.unlink()
            print(f"gone: {path}")
