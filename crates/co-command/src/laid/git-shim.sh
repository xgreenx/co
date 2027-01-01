#!/bin/sh
# co shim: git with the https and file transports, so no ext:: address runs a command, and with traces that hide
# credentials. A read of the list below goes straight to the real git, which is the first on PATH without this mark. Any
# other call goes to `co git`, which refuses it or runs it, by ssh too where a project of the company has its origin by it;
# without `co` it does not run. A SessionStart hook puts this
# folder first on PATH.
GIT_ALLOW_PROTOCOL=https:file
export GIT_ALLOW_PROTOCOL
unset GIT_TRACE_REDACT

# reads <git's words>: whether they are a read, of options that start no program and write no file in any command here.
# Before the command stand only the folder it runs in, as a `cd` before it would say, and the word that leaves replaced
# objects out.
# Any other letters written together, such as `-nO`, may hold one that does.
reads() {
  while :; do
    case "${1-}" in
    -C) [ $# -gt 2 ] && shift 2 || return 1 ;;
    --no-replace-objects) shift ;;
    *) break ;;
    esac
  done
  case "${1-}" in
  blame | cat-file | diff | for-each-ref | grep | log | ls-files | ls-tree | merge-base | rev-list | rev-parse | show | status) ;;
  *) return 1 ;;
  esac
  shift
  for word do
    case "$word" in
    --) return 0 ;;
    -[0-9] | -[0-9][0-9] | -[0-9][0-9][0-9] | -[nU][0-9] | -[nU][0-9][0-9] | -[ABC][0-9] | -[ABC][0-9][0-9]) ;;
    -A | -B | -E | -F | -L | -M | -b | -c | -d | -e | -h | -i | -l | -m | -n | -o | -p | -q | -r | -s | -t | -v | -w | -z) ;;
    -iE | -lE | -ln | -nE | -niE | -sb | -uall | -uno) ;;
    --all | --branch | --branches | --cached | --check | --count | --decorate | --exclude-standard | --first-parent | --follow | --graph | \
      --ignore-case | --is-ancestor | --left-right | --merges | --name-only | --name-status | --no-color | --no-merges | \
      --no-patch | --not | --numstat | --oneline | --others | --patch | --porcelain | --quiet | --remotes | --reverse | \
      --short | --shortstat | --staged | --stat | --tags | --verify) ;;
    --abbrev-ref | --absolute-git-dir | --git-common-dir | --git-dir | --git-path | --is-inside-work-tree | --show-toplevel) ;;
    --after=* | --author=* | --before=* | --date=* | --diff-filter=* | --format=* | --grep=* | --max-count=* | \
      --path-format=* | --pretty=* | --short=* | --since=* | --sort=* | --until=* | --untracked-files=*) ;;
    -*) return 1 ;;
    esac
  done
}

reads "$@" || exec "${0%/*}/../co" git -- "$@"

set -f
IFS=:
for folder in $PATH; do
  # This file again, under any name of its folder.
  [ "$folder/git" -ef "$0" ] && continue
  folder=${folder%"${folder##*[!/]}"}
  mark=
  if [ "${folder##*/}" = shims ] && [ -f "$folder/git" ]; then { read -r mark; read -r mark; } <"$folder/git"; fi
  case "$mark" in "# co shim"*) continue ;; esac
  # The system's git on macOS is a stub, which looks up the one of the developer tools at each start.
  if [ "$folder" = /usr/bin ]; then
    tools=/var/db/xcode_select_link
    [ -L "$tools" ] || tools=/Applications/Xcode.app/Contents/Developer
    [ -f "$tools/usr/bin/git" ] && folder=$tools/usr/bin
  fi
  if [ -f "$folder/git" ] && [ -x "$folder/git" ]; then exec "$folder/git" "$@"; fi
done
echo "co: no git on PATH besides its shim" >&2
exit 127
