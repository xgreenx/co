#!/bin/sh
# co: the company's command line, the Rust binary that `co update` keeps for the main checkout at
# bin/co-current. A worktree's co runs the main checkout's binary, so a branch cannot change the code that
# writes the shared task store; with CO_STORE set (a test store) a checkout that has its own binary runs it.
# A script that names its test store in COMPANY_TASKS alone, which the binary does not read, would write to the shared
# store.
if [ -n "$COMPANY_TASKS" ] && [ -z "$CO_STORE" ]; then
  echo "co: COMPANY_TASKS names no store: put the test store's folder in CO_STORE" >&2
  exit 2
fi
# Takes the shims and the stand-ins of cargo and forge off PATH: co's git shim runs this file, so a git of this file that
# met it would never end, and the first build runs the real cargo.
without_shims() {
  set -f
  IFS=:
  kept=
  for folder in $PATH; do
    named=${folder%"${folder##*[!/]}"}
    case ${named##*/} in
    shims | builds) ;;
    *) kept=$kept${kept:+:}$folder ;;
    esac
  done
  unset IFS
  set +f
  PATH=$kept
}
# The folder that holds this file, read by the shell itself; `sh co` run inside it names no folder.
case $0 in
*/*) bin=${0%/*} ;;
*) bin=. ;;
esac
here=$(cd "$bin/.." && pwd -P)
root=$here
if [ -z "$CO_STORE" ] || [ ! -x "$here/bin/co-current" ]; then
  # The main checkout holds its git folder. A linked worktree's .git file names its git folder, whose commondir leads
  # to the main checkout's: read from both, a session's start runs no git. git answers for any other layout, with
  # GIT_DIR unset: git runs a helper or hook with GIT_DIR naming the calling repository, which would answer for that one.
  if [ -d "$here/.git" ]; then
    :
  elif { IFS= read -r line <"$here/.git" && gitdir=$(cd "$here" && cd "${line#gitdir: }" && pwd -P) &&
    IFS= read -r up <"$gitdir/commondir" && common=$(cd "$gitdir" && cd "$up" && pwd -P); } 2>/dev/null; then
    root=${common%/*}
  else
    common=$(without_shims; unset GIT_DIR GIT_COMMON_DIR GIT_WORK_TREE; git -C "$here" rev-parse --path-format=absolute --git-common-dir 2>/dev/null) &&
      root=${common%/*}
  fi
fi
binary=$root/bin/co-current
# `co roles` serves the role prompts of the checkout whose bin/co ran it.
export CO_CHECKOUT="$here"
if [ -x "$binary" ]; then
  exec "$binary" "$@"
fi
if [ "$1" = update ] && [ $# -eq 1 ]; then
  without_shims
  # The first binary: cargo builds the commit build/co pins. Its own `co update` then asks GitHub about that commit,
  # builds and names the binary that serves, and turns bin/co-current to it.
  pin=$(git -C "$root" show HEAD:build/co/Cargo.toml 2>/dev/null |
    sed -n 's|^co-cli = {.* git = "\(https://github\.com/[^"]*\)".* rev = "\([0-9a-f]\{40\}\)".*|\1 \2|p')
  [ -n "$pin" ] || { echo "co: build/co/Cargo.toml at HEAD of $root pins no commit of co" >&2; exit 1; }
  first=$HOME/@WORK@/co-update
  target=$first/target
  # Of two commits of one repository cargo takes the crates its target folder already holds for both.
  rm -rf "$target" || exit 1
  mkdir -p "$target" && git -C "$root" show HEAD:build/company.toml >"$target/company.toml" || exit 1
  (cd "$root/build/co" && CO_SETTINGS="$target/company.toml" CO_BUILD="$root/build" CARGO_TARGET_DIR="$target" \
    cargo install --git "${pin% *}" --rev "${pin#* }" --locked --force --root "$first/out" co-cli) || exit 1
  exec "$first/out/bin/co" update
fi
if [ "$1" = git ]; then
  without_shims
  echo "co: $binary is missing, so git runs a short list of reads alone and nothing was run; to go back to the program before, use the real git: $(command -v git)" >&2
fi
if [ -f "$root/build/co/Cargo.toml" ]; then
  echo "co: $binary is missing: build it once with \`$root/bin/co update\`" >&2
else
  echo "co: $binary is missing: put co's program there, as step 2 of https://github.com/xgreenx/co#set-up-a-company says" >&2
fi
exit 1
