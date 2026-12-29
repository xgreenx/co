#!/bin/bash
# Runs a command on the build server over the files of a tar, and prints what it says.
#
# usage: send.sh, and on its input:
#   a line with the number of words, then the words, each ended by a zero byte: <owner>/<name> <branch> <command> [its words]
#   a line with the size of the tar in bytes, then the tar
# The input stays open as long as the run is wanted: when it ends, the command there ends too, and so does this script.
#
# It prints:
#   waits 1                      each minute while another run has the folder
#   started 1 <word>             the files are there and the command begins; <word> is new for each run and unknown to it
#   …                            what the command says, on both of its outputs
#   ended <word> <code> <secs>   the last line; this script ends with the same code. In place of the code stands `memory` or
#                                `time` where that limit ended the run, and this script ends with 253 or 252
# Or, in place of `started`, `refused: <why>`: this order cannot run there, now or later.
# Without `refused` or `ended` the run was lost, and the exit code is 255.
#
# BUILD_SERVER is the folder that holds the server's `address`, its `known_hosts` and `run-key`. The caller has searched the
# files for keys. What the command writes stays there.
set -euo pipefail
words=()
read -r count
while [ "${#words[@]}" -lt "$count" ]; do
  IFS= read -r -d '' word
  words+=("$word")
done
set -- "${words[@]}"
repository=$1 branch=$2
shift 2
read -r size
exec 4<&0 < /dev/null
: "${BUILD_SERVER:?names no folder}"
tmp=$(mktemp -d)
told='' wanted=''
over() { # tells the code of a run that was refused or ended, and 255 of a lost one
  local code=$?
  trap '' TERM
  # shellcheck disable=SC2046
  kill $wanted $(jobs -p) 2> /dev/null || true
  rm -rf "$tmp"
  [ -n "$told" ] || code=255
  exit "$code"
}
refused() { echo "refused: $*"; told=1; exit 2; }
trap over EXIT
trap 'exit 255' TERM
# A connection that broke shows where it is written to.
trap '' PIPE
mkdir "$tmp/files"
head -c "$size" <&4 > "$tmp/tar"
[ "$(($(wc -c < "$tmp/tar")))" = "$size" ] || { echo "the input ended before the files were read" >&2; exit 255; }
# Its input ends: this script does too. The number could be another process's by then, so the time of its start counts as well.
began=$(ps -o lstart= -p $$)
{ while read -r _ <&4; do :; done; [ "$(ps -o lstart= -p $$)" != "$began" ] || kill $$; } > /dev/null 2>&1 &
wanted=$!
disown "$wanted"
tar -xf "$tmp/tar" -C "$tmp/files"
rm "$tmp/tar"
(cd "$tmp/files" && find . \( -type f -o -type l \) -print0) | while IFS= read -r -d '' name; do printf '%s\0' "${name#./}"; done > "$tmp/names"

# The branch's folder there: its name, with a word of its own where a sign had to go.
line=$(printf %s "$branch" | LC_ALL=C tr -c 'A-Za-z0-9._-' _)
[ "$line" = "$branch" ] || line=$line-$(printf %s "$branch" | shasum -a 256 | cut -c1-8)
case $line in .*) line=_$line ;; esac

ssh=(env -i PATH=/usr/bin:/bin ssh -F /dev/null -T -a -x -i "$BUILD_SERVER/run-key" -o IdentitiesOnly=yes -o BatchMode=yes
  -o ConnectTimeout=10 -o StrictHostKeyChecking=yes -o "UserKnownHostsFile=$BUILD_SERVER/known_hosts"
  -o HostKeyAlias=build-server -o HostKeyAlgorithms=ssh-ed25519 -o ServerAliveInterval=15 -o ServerAliveCountMax=4)
server="dev@$(cat "$BUILD_SERVER/address")"

mkfifo "$tmp/to" "$tmp/from"
"${ssh[@]}" "$server" build-run < "$tmp/to" > "$tmp/from" 4<&- &
run=$!
# While this one lives it holds the input open; the server ends the command when it closes.
exec 5> "$tmp/to" 6< "$tmp/from"
{ echo $(($# + 2)); printf '%s\0' "$repository" "$line" "$@"; } >&5 || true
bring() { # By content, without times: a file that is equal there stays as old as it was, and nothing is built anew for it.
  # A folder that is a file or a link now gives way.
  rsync -rlpcz --force -e "${ssh[*]}" "$tmp/files/" "$server:$1/" && rsync -c -e "${ssh[*]}" "$tmp/names" "$server:$1.names"
}
word=$(od -An -N16 -tx1 /dev/urandom | tr -d ' \n')
started=
# `wait` hears that this script is to end; a program in front would keep it from that.
while IFS= read -r said <&6; do
  case $said in
    "folder /home/dev/work/"*)
      bring "${said#folder }" 4<&- 5>&- 6<&- >&2 &
      wait $! || { echo "the files did not reach the build server" >&2; exit 255; }
      echo go >&5 || true
      ;;
    "waits 1") echo "$said" ;;
    "refused: "*) refused "${said#refused: }" ;;
    begins) started=1; break ;;
    *) printf '%s\n' "$said" >&2 ;;
  esac
done
[ -n "$started" ] || exit 255
echo "started 1 $word"
SECONDS=0
cat <&6 4<&- 5>&- &
wait $! || true
code=0
wait "$run" || code=$?
[ "$code" != 255 ] || exit 255
case $code in 253) end="memory" ;; 252) end="time" ;; *) end=$code ;; esac
# What was printed before it may have no end of line.
printf '\nended %s %s %s\n' "$word" "$end" "$SECONDS"
told=1
exit "$code"
