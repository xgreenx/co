#!/bin/sh
# Laid by co.
# The main checkout's post-merge and post-rewrite hook: after a merge, a pull or a rebase on @MAIN@ there,
# `bin/co update --keep` turns to the pinned co in the background; where none is pinned the version stays, with the new
# settings. Every worktree shares .git/hooks, so a merge in a worktree or on another branch updates nothing.
[ "$(git rev-parse --absolute-git-dir)" = "$(git rev-parse --path-format=absolute --git-common-dir)" ] || exit 0
[ "$(git symbolic-ref -q --short HEAD)" = @MAIN@ ] || exit 0
# A GUI client or a launchd job runs git without the login PATH; the folders of programs that the settings name go first,
# so the toolchain build/co pins builds rather than another cargo on that PATH.
PATH="@PROGRAMS@$PATH"
export PATH
log="$HOME/@WORK@/co-update"
mkdir -p "$log"
root=$(git rev-parse --show-toplevel)
nohup "$root/bin/co" update --keep >> "$log/update.log" 2>&1 < /dev/null &
