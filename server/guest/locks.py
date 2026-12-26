"""Names the packages that a project's files ask for: one word for the same files that name packages, another for others.

In a checkout: python3 -I locks.py prints the word of the files that git holds there.
"""
import hashlib
import os
import subprocess
import tarfile

NAMES = {
    "Cargo.lock", "Cargo.toml", "package-lock.json", "package.json", "rust-toolchain", "rust-toolchain.toml",
}


def names(path: str) -> bool:
    return path.rsplit("/", 1)[-1] in NAMES


def word(files: dict[str, bytes]) -> str:
    whole = hashlib.sha256()
    for path in sorted(files):
        for part in (os.fsencode(path), files[path]):
            whole.update(len(part).to_bytes(8, "big") + part)
    return whole.hexdigest()


def of_tar(tar) -> str:
    """The word of a commit's files as `git archive` gives them. Nothing is unpacked."""
    held = {}
    with tarfile.open(fileobj=tar, mode="r:") as entries:
        for entry in entries:
            if names(entry.name):
                if entry.issym():
                    held[entry.name] = os.fsencode(entry.linkname)
                elif entry.isfile():
                    held[entry.name] = entries.extractfile(entry).read()
    return word(held)


def of_checkout() -> str:
    held = {}
    for path in subprocess.run(["git", "ls-files", "-z"], check=True, stdout=subprocess.PIPE).stdout.split(b"\0"):
        path = os.fsdecode(path)
        if names(path):
            if os.path.islink(path):
                held[path] = os.fsencode(os.readlink(path))
            else:
                with open(path, "rb") as file:
                    held[path] = file.read()
    return word(held)


if __name__ == "__main__":
    print("packages", of_checkout())
