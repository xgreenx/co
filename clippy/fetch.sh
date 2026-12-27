#!/bin/sh
# Brings clippy's source for the compiler version `$1` into `<version>/source`: that of the compiler's own commit, which
# git checks by its hash.
set -eu
cd "$(dirname "$0")/$1"
commit=$(cat commit)
[ "$(git -C source rev-parse HEAD 2>/dev/null || true)" != "$commit" ] || exit 0
rm -rf source
git init --quiet source
cd source
git sparse-checkout set --no-cone /src/tools/clippy/
# A minute without data ends it.
git -c http.lowSpeedLimit=1 -c http.lowSpeedTime=60 fetch --quiet --depth 1 --filter=blob:none https://github.com/rust-lang/rust "$commit"
git -c http.lowSpeedLimit=1 -c http.lowSpeedTime=60 checkout --quiet --detach FETCH_HEAD
