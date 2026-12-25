#!/bin/sh
# Laid by co.
# The main checkout's post-merge and post-rewrite hook: after a merge, a pull or a rebase on main there,
# `bin/co update` builds co's binary in the background. Every worktree shares .git/hooks, so a merge in a worktree or
# on another branch builds nothing.
[ "$(git rev-parse --absolute-git-dir)" = "$(git rev-parse --path-format=absolute --git-common-dir)" ] || exit 0
[ "$(git symbolic-ref -q --short HEAD)" = main ] || exit 0
# A GUI client or a launchd job runs git without the login PATH; rustup's cargo goes first, so the toolchain
# build/co pins builds rather than another cargo on that PATH.
PATH="$HOME/.cargo/bin:$PATH"
export PATH
log="$HOME/@WORK@/co-update"
mkdir -p "$log"
root=$(git rev-parse --show-toplevel)
# A company without `build/co` has no pin, so nothing to update.
[ -f "$root/build/co/Cargo.toml" ] || exit 0
# `co update` builds nothing where the pin names a release, which it fetches, or where the program of the pin stands, so
# it waits for no lane.
name=$("$root/bin/co" update name "$root" 2>/dev/null) || name=
if git show HEAD:build/co/Cargo.toml | grep -q '^\[package\.metadata\.co\]' || { [ -n "$name" ] && [ -x "$root/bin/$name" ]; }; then
  nohup "$root/bin/co" update >> "$log/update.log" 2>&1 < /dev/null &
  exit 0
fi
# In the lanes' quiet mode turn.py runs it with one job on the slow cores, after a lane's quiet run.
locks="$HOME/@WORK@/cargo-target"
mkdir -p "$locks"
nohup python3 -I "$root/build/lane/turn.py" "$locks" "$root/bin/co" update >> "$log/update.log" 2>&1 < /dev/null &
