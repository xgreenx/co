#!/bin/sh
# Has cargo check the workspace that it starts in by the clippy of ours for the compiler version `$1`, and fails for what
# clippy warns of and for a free function that belongs on a type. The words after the version go to `cargo check`.
# `CO_CLIPPY` names another build of the clippy, and an empty `CO_REFUSES` lets everything pass that compiles.
set -eu
built="$(cd "$(dirname "$0")/$1" && pwd)/target/release/co-clippy"
export RUSTUP_TOOLCHAIN="$1" RUSTC_WORKSPACE_WRAPPER="${CO_CLIPPY:-$built}" CO_REFUSES="${CO_REFUSES-1}"
shift
[ -n "$CO_REFUSES" ] || unset CO_REFUSES
# The clippy links libraries of the compiler.
SYSROOT=$(rustc --print sysroot)
export SYSROOT DYLD_LIBRARY_PATH="$SYSROOT/lib" LD_LIBRARY_PATH="$SYSROOT/lib"
exec cargo check "$@"
