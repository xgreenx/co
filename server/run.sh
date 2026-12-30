#!/bin/bash
# One run on the build server, where it is /usr/local/bin/build-run: takes a folder, waits for its files, runs the command.
#
# usage: build-run, and on its input a line with the number of words, then the words, each ended by a zero byte:
#   <owner>/<name> <line of work> <command> [its words]
#
# /home/dev/work/<owner>/<name>/<line> is a git checkout that stays with all that was built in it. Beside it stand <line>.lock,
# since one run at a time works there; <line>.names, the files of the run, each ended by a zero byte; and <line>.made, for
# repositories.sh, where the file `begun` has the time of the last run and is missing while its files may be half there.
#
# It says `waits 1` each minute while another run has the folder and `folder <path>` once that is its own. The caller then brings the files
# and the names there by rsync, writes a line `go`, and keeps this one's input open: when that ends, the command and all that it
# started end too. After the line `begins` comes what the command says, on both of its outputs. `refused: <why>`: never here.
# Four commands are for our lints, and `co-lints` is the first word of each. <co> is the commit that the `co` comes from:
#   co-lints program <co>             builds that `co` and its clippy from the files, which are that commit's, and keeps both in
#                                     /home/dev/programs/<co>
#   co-lints make <co> <commit> [words of `co callers make`]   reads the files, which are that commit's, with it. The branch has a
#                                     folder of its own for this, so it goes beside its tests. One that was read already by
#                                     the same words is not read again: the run ends well before it takes files
#   co-lints give <co> <commit> [the same words]   prints what `make` wrote of the commit by them, and nothing else. It takes no folder and no files, and
#                                     exits with 3 where nothing was written
#   co-lints forget <co> <commit> [the same words]   lets that go, so the next `make` reads the commit anew
#
# It exits with the command's code. 253 says that the run met its memory limit, 252 that the time was over, and 255, as ssh's own,
# that the run was lost, as where the runs together took too much memory; a command's own 252, 253 and 255 become 254.
set -euo pipefail
# It starts itself anew under a memory limit of its own, so one run that takes too much ends no other. Two at their limit still fit
# into what the user may take; three may not. At a limit the kernel ends one process, and systemd leaves the others alone.
if [ "${1:-}" != limited ]; then
  export XDG_RUNTIME_DIR=${XDG_RUNTIME_DIR:-/run/user/$(id -u)}
  limited=(systemd-run --user --scope -q -p MemoryMax=40% -p MemorySwapMax=0 -p OOMPolicy=continue)
  why=$("${limited[@]}" true 2>&1 < /dev/null) || { echo "refused: a run gets no memory limit of its own: ${why//$'\n'/ }"; exit 2; }
  exec "${limited[@]}" "$BASH" "$0" limited
fi
words=()
read -r count
while [ "${#words[@]}" -lt "$count" ]; do
  IFS= read -r -d '' word
  words+=("$word")
done
set -- "${words[@]}"
repository=${1,,} line=$2
shift 2
[[ $repository =~ ^[a-z0-9-]+/[a-z0-9_-][a-z0-9._-]*$ && $line =~ ^[A-Za-z0-9_-][A-Za-z0-9._-]*$ ]] ||
  { echo "refused: no name of a repository or a line of work: $repository $line"; exit 2; }
all=/home/dev/work/$repository
programs=/home/dev/programs answers=/home/dev/answers lints=
if [ "$1" = co-lints ]; then
  lints=${2:-} co=${3:-} commit=${4:-${3:-}}
  [[ $co =~ ^[0-9a-f]{40}$ && $commit =~ ^[0-9a-f]{40}$ ]] || { echo "refused: co-lints takes full commits: $*"; exit 2; }
  # Other words read other code of the commit, or more of it, so each set of them has an answer of its own.
  asked=$(printf '%s\0' "${@:5}" | sha256sum | cut -c1-16)
  answer=$answers/$repository/$commit/$co-$(uname -s -m | tr 'A-Z ' 'a-z-')-$asked
  case "$lints $#" in
    "give "*) [ $# -ge 4 ] && [ -f "$answer" ] || exit 3; exec cat "$answer" ;;
    "forget "*) rm -f "$answer"; exit ;;
    "program 3") [ "$repository" = xgreenx/co ] || { echo "refused: $repository holds no co"; exit 2; } ;;
    "make "*) [ $# -ge 4 ] && [ -x "$programs/$co/co" ] || { echo "refused: the server has no co of $co"; exit 2; }
      [ ! -f "$answer" ] || { echo begins; echo "it was read before"; exit; }
      # Where `send.sh` brings files, copies share their blocks and old folders go. No owner's name holds a dot.
      all=/home/dev/work/.lints/${repository/\//.}
      shift 4 ;;
    *) echo "refused: no such order: co-lints $lints"; exit 2 ;;
  esac
fi
folder=$all/$line
mkdir -p "$all" "$programs" "$answers"
now() { echo "$((${EPOCHREALTIME/[.,]/} / 1000))"; }

exec 9> "$folder.lock"
touch "$folder.lock"
# Said each minute, since a caller that hears nothing takes the server for lost.
turn() { flock -n "$1" || { echo "waits 1"; until flock -w 60 "$1"; do echo "waits 1"; done; }; }
turn 9

began=$(now)
if [ ! -e "$folder/.git" ]; then
  # A new line of work begins with what the last run of its repository built, in the newest whole folder that no run has now.
  rm -rf "$folder" "$folder.made" "$folder.new"
  # The names hold no space and no sign of the shell.
  # shellcheck disable=SC2045
  for begun in $(ls -t "$all"/*.made/begun 2> /dev/null); do
    last=${begun%.made/begun}
    [ -e "$last/.git" ] && exec 7< "$last.lock" || continue
    # A run may have taken it since the list was made.
    if flock -s -n 7 && [ -e "$begun" ]; then
      cp -a "$last.made" "$folder.made"
      # Under its own name only once it is whole.
      cp -a --reflink=auto "$last" "$folder.new"
      mv "$folder.new" "$folder"
      break
    fi
  done
  exec 7<&-
  [ -e "$folder/.git" ] || git init -q -b main "$folder"
fi
mkdir -p "$folder.made"
rm -f "$folder.made/begun"
# A git that was killed leaves these, and no other works in this folder now.
rm -f "$folder/.git/"{index,HEAD,refs/heads/main}.lock
echo "took $(($(now) - began)) ms: the folder"
echo "folder $folder"
began=$(now)
read -r word && [ "$word" = go ] || { echo "the files did not come" >&2; exit 2; }
echo "took $(($(now) - began)) ms: its files"

cd "$folder"
# What the last run's files had and these lack goes; what was built stays.
replaced() { # whether a folder stands at this path now, or a link on the way to it: what is there is no file of the last run
  local at=$1
  [ ! -d "$at" ] || [ -L "$at" ] || return 0
  while [[ $at == */* ]]; do
    at=${at%/*}
    [ ! -L "$at" ] || return 0
  done
  return 1
}
git ls-files -z | sort -z | comm -z -23 - <(sort -z "$folder.names") |
  while IFS= read -r -d '' gone; do replaced "$gone" || printf '%s\0' "$gone"; done | xargs -0r rm -f --
git add -u
git --literal-pathspecs add -f --pathspec-from-file="$folder.names" --pathspec-file-nul
git diff --cached --quiet HEAD 2> /dev/null || git commit -q --allow-empty --no-verify -m "The files of a run"
# A file that an earlier run wrote is no part of this one, unless the repository ignores it, as it does what is built.
git clean -ffdq || true

# Every folder is built at one path, so what one has built counts in its copies. A /tmp of its own, in memory, and all of its
# processes go with the run. It can neither write its limits nor reach the systemd manager, which would start a program outside.
exec 3<&0
longest=${LONGEST:-1800}
memory() { # memory <event>: how often it came to this run: `oom_kill`, the kernel ended a process of it; `oom`, it met its own limit
  local group
  group=$(sed -n 's/^0:://p' /proc/self/cgroup)
  sed -n "s/^$1 //p" "/sys/fs/cgroup$group/memory.events" 2> /dev/null || true
}
within=() command=(/usr/local/bin/build-repositories "$repository" "$@")
case $lints in
  program) command=(/usr/local/bin/build-repositories "$repository" cargo build --release --locked -p co-cli --bin co) ;;
  make)
    # Cargo compiles a crate again where the build or the program before the compiler has another path. So the build lies at one
    # path for all branches, and the program at one for each clippy.
    clippy=$(cat "$programs/$co/clippy") fixed=/home/dev/reading
    mkdir -p "$folder.made/lints" "$fixed"
    touch "$programs/$co"
    rm -f "$folder.made/answer"
    within=(--tmpfs "$fixed" --bind "$folder.made/lints" "$fixed/build" --ro-bind "$programs/$co" "$fixed/$clippy"
      --clearenv --setenv HOME /home/dev --setenv LANG C.UTF-8 --setenv RUST_LOG "warn,co_callers=info"
      --setenv PATH /home/dev/.cargo/bin:/usr/local/bin:/usr/bin:/bin)
    # The newest forge, which some projects' build scripts start.
    for forge in $(printf '%s\n' /opt/foundry/*/bin | sort -V | tail -n 1); do
      [ ! -x "$forge/forge" ] || set -- "$@" "--starts=$forge"
    done
    command=("$fixed/$clippy/co" callers make "$fixed/build" "$(git rev-parse HEAD)" "$folder.made/answer"
      --in-a-fence --answers "$repository@$commit" "$@")
    ;;
esac
# At most this many builds for the lints at a time, of all repositories. A push needs two, its own commit and the one of main
# that it changes, and 125 GB hold four from nothing beside the tests.
readings=4
if [ "$lints" = make ]; then
  # Nothing tells which of them ends first, so all are tried each second.
  for ((tries = 0, at = 0; at == 0; tries++)); do
    for ((one = 1; one <= readings; one++)); do
      exec 6> "/home/dev/work/.lints/lock.$one"
      ! flock -n 6 || { at=$one; break; }
    done
    if [ "$at" = 0 ]; then
      [ $((tries % 60)) != 0 ] || echo "waits 1"
      sleep 1
    fi
  done
fi
kills=$(memory oom_kill) limits=$(memory oom)
touch "$folder.made/begun"
echo begins
SECONDS=0
bwrap --dev-bind / / --bind "$folder" /home/dev/checkout --tmpfs /tmp --proc /proc --ro-bind /sys /sys \
  --tmpfs /run/user --unsetenv XDG_RUNTIME_DIR --unsetenv DBUS_SESSION_BUS_ADDRESS --unshare-pid --die-with-parent \
  --ro-bind "$programs" "$programs" --ro-bind "$answers" "$answers" ${within[@]+"${within[@]}"} \
  --chdir /home/dev/checkout --setenv MADE "$folder.made" --setenv GIT_DISCOVERY_ACROSS_FILESYSTEM 1 \
  timeout --kill-after=10 "$longest" "${command[@]}" < /dev/null 2>&1 3<&- 6>&- &
run=$!
# `read` is no program of its own: one that outlived the run would hold the connection open.
{ while read -r _ <&3; do :; done; kill -KILL "$run"; } > /dev/null 2>&1 9>&- &
heard=$!
code=0
wait "$run" || code=$?
kill "$heard" 2> /dev/null || true

took=$SECONDS
# Under its own name only once it is whole; a run that goes on keeps the files that it has open.
if [ "$code$lints" = 0program ]; then
  new=$programs/$co.new
  rm -rf "$new"
  mkdir "$new"
  cp target/release/co "$new/co"
  for built in clippy/*/target/release/co-clippy; do
    version=${built#clippy/}
    cp "$built" "$new/co-clippy-${version%%/*}"
  done
  sha256sum "$new"/co-clippy-* | sed 's/ .*//' | sha256sum | cut -c1-16 > "$new/clippy"
  rm -rf "${programs:?}/$co"
  mv "$new" "$programs/$co"
elif [ "$code$lints" = 0make ] && [ -f "$folder.made/answer" ] && [ ! -L "$folder.made/answer" ]; then
  mkdir -p "${answer%/*}"
  # It may lie on another file system, and a reader takes it whole or not at all.
  cp "$folder.made/answer" "$answer.new"
  mv "$answer.new" "$answer"
fi
case $code in 252 | 253 | 255) code=254 ;; esac
if [ "$code" != 0 ] && [ "$(memory oom)" != "$limits" ]; then
  code=253
elif [ "$code" != 0 ] && [ "$(memory oom_kill)" != "$kills" ]; then
  code=255
elif [ "$code" != 0 ] && [ "$took" -ge "$longest" ]; then
  code=252
fi
exit "$code"
