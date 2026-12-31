#!/bin/bash
# Builds each clippy of this folder with the compiler that it belongs to. What stands built already takes no time.
#
# usage: build.sh, with rustup and cargo on PATH
set -euo pipefail
cd "$(dirname "$0")"
for commit in */commit; do
  [ -e "$commit" ] || continue
  version=${commit%/commit}
  rustup toolchain install --profile minimal "$version" --component rustc-dev,llvm-tools
  sh fetch.sh "$version"
  (cd "$version" && cargo build --release --locked)
done
