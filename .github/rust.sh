#!/bin/sh
# Prints the version of the compiler that rust-toolchain.toml names, which is also the name of our clippy's folder.
set -eu
version=$(sed -n 's/^channel = "\([0-9.]*\)"$/\1/p' "$(dirname "$0")/../rust-toolchain.toml")
[ -n "$version" ] || { echo "rust-toolchain.toml names no version" >&2; exit 1; }
echo "$version"
