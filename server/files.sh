#!/bin/bash
# Lays the files of a git tree and of its submodules into an empty folder, with the bytes that the tree holds.
#
# usage: files.sh <clone> <tree> <folder>
# Exit code 2, with the reason on the error output: the clone lacks the tree or a submodule.
set -euo pipefail
clone=$1 tree=$2 files=$(cd "$3" && pwd -P)
[ -z "$(ls -A "$files")" ] || { echo "$files is not empty" >&2; exit 1; }
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
lacks() { echo "the clone lacks $*" >&2; exit 2; }

# The files are read by a git without a setting of this user's or the clone's, where a filter would name a program to start.
own_git() { env -i PATH=/usr/bin:/bin GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_SYSTEM=/dev/null GIT_INDEX_FILE="$tmp/index" \
  git --git-dir="$tmp/git" "$@"; }
own_git init -q --bare
# Each file goes with the bytes that the tree holds, whatever its .gitattributes say.
mkdir -p "$tmp/git/info"
echo '* -text -eol -crlf -ident -filter -working-tree-encoding' > "$tmp/git/info/attributes"

lay() { # lay <repository> <tree> <the folder below, empty or ended by a slash>: its submodules' files too
  local top=$1 below=$3 mode commit path modules=()
  (cd "$top" && cd "$(git rev-parse --git-common-dir)" && pwd -P) | sed 's|$|/objects|' > "$tmp/git/objects/info/alternates"
  rm -f "$tmp/index"
  own_git read-tree "$2" 2> /dev/null || lacks "the tree $2${below:+ of $below}"
  own_git --work-tree="$files" checkout-index -a --prefix="$below"
  own_git ls-files -sz > "$tmp/listed"
  while IFS= read -r -d '' path; do
    read -r mode commit _ <<< "${path%%$'\t'*}"
    path=${path#*$'\t'}
    [ "$mode" != 160000 ] || modules+=("$commit" "$path")
  done < "$tmp/listed"
  set -- ${modules[@]+"${modules[@]}"}
  while [ $# -gt 0 ]; do
    [ -e "$top/$2/.git" ] || lacks "the submodule $below$2"
    lay "$top/$2" "$1" "$below$2/"
    shift 2
  done
}
lay "$clone" "$tree" ""
