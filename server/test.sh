#!/bin/bash
# What files.sh lays, what send.sh sends, what it makes of each end of a run, and what run.sh begins a folder with, with stand-ins
# for ssh, rsync, bwrap and systemd-run.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT
fails() { echo "FAILED: $*" >&2; exit 1; }
is() { [ "$2" = "$3" ] || fails "$1: $2, not $3"; }

mkdir "$tmp/bin" "$tmp/server" "$tmp/got"
echo 192.0.2.1 > "$tmp/server/address"
# The server: it says what it heard. The command `waits` runs until its caller is gone.
cat > "$tmp/bin/ssh" <<SSH
#!/bin/bash
words=()
read -r count
while [ "\${#words[@]}" -lt "\$count" ]; do IFS= read -r -d '' word; words+=("\$word"); done
[ "\${words[2]}" != never ] || { echo "refused: no such thing"; exit 2; }
echo "waits 1"
echo "folder /home/dev/work/ada/loom/main"
read -r go
[ "\${words[2]}" != early ] || exit 1
echo begins
printf '%s' "\$go"; printf ' <%s>' "\${words[@]}"
[ "\${words[2]}" != waits ] || { trap '' TERM; echo up > "$tmp/up"; read -r _ || true; echo > "$tmp/ended"; exit 9; }
[ "\${words[2]}" != breaks ] || exit 255
[ "\${words[2]}" != large ] || exit 253
[ "\${words[2]}" != slow ] || exit 252
exit 3
SSH
# The real rsync, with a folder here in place of the one there.
cat > "$tmp/bin/rsync" <<SYNC
#!/bin/bash
words=()
while [ \$# -gt 0 ]; do
  case \$1 in
    -e) shift ;;
    dev@*.names) words+=("$tmp/got/names") ;;
    dev@*) words+=("$tmp/got/files/") ;;
    *) words+=("\$1") ;;
  esac
  shift
done
exec "$(command -v rsync)" "\${words[@]}"
SYNC
chmod +x "$tmp"/bin/*
mkfifo "$tmp/up" "$tmp/ended"
# Open from the start: a process that ends would interrupt the opening of a pipe.
exec 5<> "$tmp/up" 6<> "$tmp/ended"
sed "s|PATH=/usr/bin:/bin ssh|PATH=$tmp/bin:/usr/bin:/bin ssh|" "$here/send.sh" > "$tmp/send.sh"

# A repository with a submodule, whose settings name a filter.
g() { git -c user.name=ada -c user.email=ada@localhost -c protocol.file.allow=always -c core.autocrlf=false "$@"; }
mkdir "$tmp/module" "$tmp/clone"
(cd "$tmp/module" && g init -q && echo inner > in.txt && g add . && g commit -qm module)
cd "$tmp/clone"
g init -q
g submodule --quiet add "$tmp/module" lib/module
printf 'a\r\nb\n' > ends.txt
echo plain > 'two words.txt'
ln -s ends.txt link
printf '* text=auto eol=crlf filter=starts\n' > .gitattributes
g add . 2> /dev/null
g commit -qm clone
for step in smudge clean; do git config "filter.starts.$step" "touch '$tmp/started'; cat"; done
tree=$(git rev-parse 'HEAD^{tree}')

lays() { rm -rf "$tmp/laid"; mkdir "$tmp/laid"; bash "$here/files.sh" "$tmp/clone" "$1" "$tmp/laid"; }
lays "$tree"
[ ! -e "$tmp/started" ] || fails "a filter of the clone started"
is "the module's file" "$(cat "$tmp/laid/lib/module/in.txt")" inner
is "the link" "$(readlink "$tmp/laid/link")" ends.txt
for file in ends.txt 'two words.txt' .gitattributes; do
  is "the bytes of $file" "$(git hash-object --no-filters "$tmp/laid/$file")" "$(git rev-parse "HEAD:$file")"
done
tar -cf "$tmp/tar" -C "$tmp/laid" .
lacks() { # lacks <tree> <reason>
  code=0
  said=$(lays "$1" 2>&1) || code=$?
  is "what is lacking" "$code $said" "2 the clone lacks $2"
}
lacks "${tree//[0-9]/a}" "the tree ${tree//[0-9]/a}"
mv lib/module/.git "$tmp/kept"
lacks "$tree" "the submodule lib/module"
mv "$tmp/kept" lib/module/.git
lays "$tree"

order() { echo $#; printf '%s\0' "$@"; echo $(($(wc -c < "$tmp/tar"))); cat "$tmp/tar"; }
mkdir "$tmp/tmp"
sends() { env -i TMPDIR="$tmp/tmp" PATH="$tmp/bin:/usr/bin:/bin" HOME=/var/empty BUILD_SERVER="$tmp/server" bash "$tmp/send.sh"; }
clear() { rm -rf "$tmp/got"; mkdir "$tmp/got"; }

# It ends with the command's code while its input stays open, and each word arrives as it is.
clear
# Two folders of the run before are a file and a link now.
mkdir -p "$tmp/got/files/two words.txt/a" "$tmp/got/files/link/a"
# The order is longer than a pipe holds, so it is written beside.
mkfifo "$tmp/order"
exec 7<> "$tmp/order" 8< "$tmp/order"
order ada/loom feature/x cargo "it's \$x | y" '' >&7 &
code=0
said=$(sends <&8 7>&- 8<&-) || code=$?
is "the code" "$code" 3
[[ $said =~ ^"waits 1"$'\n'"started 1 "([0-9a-f]{32})$'\n'"go <ada/loom> <feature_x-"[0-9a-f]{8}"> <cargo> <it's \$x | y> <>"$'\n'"ended "([0-9a-f]{32})" 3 "[0-9]+$ ]] ||
  fails "the words: $said"
is "the word at the end" "${BASH_REMATCH[2]}" "${BASH_REMATCH[1]}"
is "the files" "$(diff -r "$tmp/laid" "$tmp/got/files" 2>&1)" ""
is "the names" "$(tr '\0' '\n' < "$tmp/got/names" | LC_ALL=C sort)" \
  "$(cd "$tmp/laid" && find . \( -type f -o -type l \) | sed 's|^\./||' | LC_ALL=C sort)"

# Refused, lost before the command began, and lost while it ran.
ends() { # ends <code> <how the last line begins> <command>
  clear
  order ada/loom main "$3" >&7 &
  code=0
  said=$(sends <&8 7>&- 8<&- 2> /dev/null) || code=$?
  is "the code of $3" "$code" "$1"
  # The word differs each time.
  said=$(sed -E 's/^(ended|started 1) [0-9a-f]{32}/\1/' <<< "$said")
  [[ ${said##*$'\n'} == "$2"* ]] || fails "the last line of $3: $said"
}
ends 2 "refused: no such thing" never
ends 255 "waits 1" early
ends 255 "go <" breaks
ends 253 "ended memory " large
ends 252 "ended time " slow

# A tar names no file outside: what this script may read and its caller may not stays unread.
echo closed > "$tmp/closed"
python3 -I - "$tmp" <<'PYTHON'
import io, sys, tarfile
top = sys.argv[1]
for number, target in enumerate((f"{top}/closed", "../../closed")):
    with tarfile.open(f"{top}/bad{number}", "w") as tar:
        link = tarfile.TarInfo("taken")
        link.type, link.linkname = tarfile.LNKTYPE, target
        tar.addfile(link)
PYTHON
cp "$tmp/tar" "$tmp/good"
for bad in "$tmp"/bad?; do
  clear
  cp "$bad" "$tmp/tar"
  order ada/loom main cargo | sends > /dev/null 2>&1 && fails "a tar with a link outside passed"
  [ ! -e "$tmp/got/files/taken" ] || fails "a file outside went along"
done
cp "$tmp/good" "$tmp/tar"

# When its input ends, or it is killed, the command there ends.
clear
order ada/loom main waits >&7 &
sends <&8 7>&- 8<&- > /dev/null 2>&1 &
sender=$!
read -r -t 20 _ <&5 || fails "the command did not start"
exec 7>&- 8<&-
wait "$sender" && fails "a run whose caller left passed"
read -r -t 20 _ <&6 || fails "the command there outlived the input"
is "what it left" "$(ls "$tmp/tmp")" ""

clear
exec 7<> "$tmp/order" 8< "$tmp/order"
order ada/loom main waits >&7 &
env -i PATH="$tmp/bin:/usr/bin:/bin" HOME=/var/empty BUILD_SERVER="$tmp/server" bash "$tmp/send.sh" <&8 7>&- 8<&- > /dev/null 2>&1 &
sender=$!
read -r -t 20 _ <&5 || fails "the command did not start"
kill -9 "$sender"
read -r -t 20 _ <&6 || fails "the command there outlived its caller"
wait "$sender" 2> /dev/null || true
exec 7>&- 8<&-
# On the server a new folder begins with the one that was used last, of those in which nothing runs.
if command -v flock > /dev/null; then
  cat > "$tmp/bin/bwrap" <<'WRAP'
#!/bin/bash
echo "$*" > "${0%/*}/../fence"
while [ "$1" != timeout ]; do
  [ "$1 ${3:-}" != "--bind /home/dev/checkout" ] || cd "$2"
  # The program stands at its fixed path inside alone.
  [ "$1" != --ro-bind ] || [[ $3 != */reading/* ]] || own=$2
  shift
done
shift 3
[ "$1" = /usr/local/bin/build-repositories ] || { shift; exec "$own/co" "$@"; }
shift 2
exec "$@"
WRAP
  # It notes the limits it is asked for, and refuses while $tmp/limitless stands.
  cat > "$tmp/bin/systemd-run" <<WRAP
#!/bin/bash
[ ! -e "$tmp/limitless" ] || { echo "Failed to connect to bus" >&2; echo "No medium found" >&2; exit 1; }
limits=
while [[ \$1 == -* ]]; do [ "\$1" != -p ] || { limits+="\$2 "; shift; }; shift; done
echo "\$limits" > "$tmp/limits"
exec "\$@"
WRAP
  chmod +x "$tmp/bin/bwrap" "$tmp/bin/systemd-run"
  mkdir "$tmp/work"
  sed "s|/home/dev/work|$tmp/work|; s|/home/dev/programs|$tmp/programs|; s|/home/dev/answers|$tmp/answers|; s|/home/dev/reading|$tmp/reading|; s|flock -w 60|flock -w 0.1|; s|sleep 1$|sleep 0.01|; s|\"/sys/fs/cgroup.*memory.events\"|$tmp/events|" \
    "$here/run.sh" > "$tmp/run.sh"
  # runs <branch> <command>...: brings the files of $tmp/bring, as send.sh does, and prints what the command says. The third
  # time that it hears `waits 1`, the lock that this script holds goes.
  mkdir -p "$tmp/bring/real"
  echo built > "$tmp/bring/.gitignore"
  echo here > "$tmp/bring/real/file"
  runs() {
    local said waits=0
    rm -f "$tmp/asks" "$tmp/says"
    mkfifo "$tmp/asks" "$tmp/says"
    GIT_AUTHOR_NAME=ada GIT_AUTHOR_EMAIL=ada@localhost GIT_COMMITTER_NAME=ada GIT_COMMITTER_EMAIL=ada@localhost \
      PATH="$tmp/bin:$PATH" bash "$tmp/run.sh" < "$tmp/asks" > "$tmp/says" &
    exec 7> "$tmp/asks" 8< "$tmp/says"
    { echo $(($# + 1)); printf '%s\0' ada/loom "$@"; } >&7
    while read -r said <&8 && [ "$said" != begins ]; do
      case $said in
        "folder "*)
          rsync -rlc --force "$tmp/bring/" "${said#folder }/"
          (cd "$tmp/bring" && find . \( -type f -o -type l \) -print0 | sed -z 's|^\./||') > "${said#folder }.names"
          echo go >&7
          ;;
        "waits 1") waits=$((waits + 1)); [ "$waits" -lt 3 ] || flock -u 9 ;;
      esac
    done
    cat <&8
    exec 7>&- 8<&-
  }
  orders() { { echo $#; printf '%s\0' "$@"; } | PATH="$tmp/bin:$PATH" bash "$tmp/run.sh"; }
  adds() { runs "$1" bash -c "cat built 2> /dev/null; echo $1 >> built" | tr '\n' ' '; }
  is "what the first folder begins with" "$(adds main)" ""
  is "what a branch begins with" "$(adds one)" "main "
  is "what the next one begins with" "$(adds two)" "main one "
  is "what a branch finds again" "$(adds one)" "main one "
  is "what one begins with after that" "$(adds three)" "main one one "
  exec 9> "$tmp/work/ada/loom/three.lock"
  flock 9
  is "what one begins with while the newest is in use" "$(adds four)" "main one one "
  is "what stands there" "$(cd "$tmp/work/ada/loom" && LC_ALL=C ls -d -- */ | tr '\n' ' ')" \
    "four.made/ four/ main.made/ main/ one.made/ one/ three.made/ three/ two.made/ two/ "
  is "what a run finds that waited" "$(adds three)" "main one one three "
  exec 9>&-
  # What a run wrote goes, unless it is ignored; what is sent no more goes; and nothing goes through a link.
  mkdir "$tmp/bring/other"
  echo here > "$tmp/bring/other/file"
  runs one bash -c 'mkdir -p new/er; echo x > new/er/file; echo x > stray'
  rm -r "$tmp/bring/other"
  ln -s real "$tmp/bring/other"
  is "what stands in a folder" "$(runs one bash -c 'find . -path ./.git -prune -o ! -type d -print | LC_ALL=C sort' | tr '\n' ' ')" \
    "./.gitignore ./built ./other ./real/file "
  rm "$tmp/bring/other"
  mkdir "$tmp/bring/other"
  echo here > "$tmp/bring/other/file"
  is "a run whose folder was a link" "$(runs one cat other/file)" here
  # What a killed git left locked is free again.
  touch "$tmp/work/ada/loom/one/.git/"{index,HEAD,refs/heads/main}.lock
  echo more > "$tmp/bring/other/file"
  is "a run after a killed git" "$(runs one cat other/file)" more
  # Its files did not come: the folder may be broken, so none begins with it before a run began there again.
  { echo 3; printf '%s\0' ada/loom one true; } | PATH="$tmp/bin:$PATH" bash "$tmp/run.sh" > /dev/null 2>&1 && fails "a run without its files passed"
  is "what one begins with after a broken run" "$(adds five)" "main one one three three "
  is "what the broken one finds again" "$(adds one)" "main one one "
  is "what one begins with after that" "$(adds six)" "main one one one "
  is "the limits of a run" "$(cat "$tmp/limits")" "MemoryMax=40% MemorySwapMax=0 OOMPolicy=continue "
  fence=$(cat "$tmp/fence")
  [[ $fence == *"--ro-bind /sys /sys "* && $fence == *"--tmpfs /run/user "* ]] || fails "a run can change its limit: $fence"
  # ends <event>...: the code of a run that fails while these come to it
  ends() {
    local event code=0
    printf 'oom 1\noom_kill 1\n' > "$tmp/events"
    for event in "$@"; do echo "s/^$event 1/$event 2/"; done > "$tmp/come"
    runs one bash -c "sed -i -f '$tmp/come' '$tmp/events'; exit 137" > /dev/null
    wait $! || code=$?
    echo "$code"
  }
  is "a run that fails by itself" "$(ends)" 137
  is "a run that met its limit" "$(ends oom oom_kill)" 253
  is "a run that the others left no memory" "$(ends oom_kill)" 255
  # The orders of the lints. A `co` that says what it was asked stands for the real one.
  one=$(printf '1%.0s' {1..40}) two=$(printf '2%.0s' {1..40})
  code=0
  said=$(orders ada/loom main co-lints make "$one" "$two") || code=$?
  is "lints by a co that is not there" "$code $said" "2 refused: the server has no co of $one"
  code=0
  said=$(orders ada/loom main co-lints give "$one" "$two") || code=$?
  is "an answer that nobody made" "$code $said" "3 "
  mkdir -p "$tmp/programs/$one"
  echo abc > "$tmp/programs/$one/clippy"
  cat > "$tmp/programs/$one/co" <<'MAKES'
#!/bin/bash
echo "$*" > "$5"
cat built 2> /dev/null || true
echo lints >> built
MAKES
  chmod +x "$tmp/programs/$one/co"
  is "what the first lints begin with" "$(runs main co-lints make "$one" "$two" --part=30m)" ""
  is "where they lie" "$(cd "$tmp/work/.lints/ada.loom" && LC_ALL=C ls -d -- */ | tr '\n' ' ')" "main.made/ main/ "
  is "what the lints of a branch begin with" "$(runs seven co-lints make "$one" "$one" | tr '\n' ' ')" "lints "
  is "what a tests folder begins with after them" "$(adds seven)" "main one one one "
  is "a commit that was read before" "$(orders ada/loom main co-lints make "$one" "$two" --part=30m)" $'begins\nit was read before'
  # Four are read at a time. `runs` lets go what this script holds by 9 once it heard the third `waits 1`.
  locks=$tmp/work/.lints
  exec 9> "$locks/lock.1" 10> "$locks/lock.2" 11> "$locks/lock.3"
  for held in 9 10 11; do flock "$held"; done
  runs main co-lints make "$one" "$two" --part=2h > /dev/null
  ! flock -n "$locks/lock.1" true || fails "the fourth reading waited"
  exec 12> "$locks/lock.4"
  flock 12
  runs main co-lints make "$one" "$two" --part=3h > /dev/null
  flock -n "$locks/lock.1" true || fails "the fifth reading did not wait"
  exec 9>&- 10>&- 11>&- 12>&-
  # A feature that was turned on, and a limit that was raised, have the commit read again.
  for words in "--part=30m --feature=e2e" "--part=1h"; do
    read -ra words <<< "$words"
    code=0
    orders ada/loom main co-lints give "$one" "$two" "${words[@]}" || code=$?
    is "an answer by other words, ${words[*]}" "$code" 3
    runs main co-lints make "$one" "$two" "${words[@]}" > /dev/null
    said=$(orders ada/loom main co-lints give "$one" "$two" "${words[@]}")
    [[ $said == *" ${words[*]}"* ]] || fails "the answer by ${words[*]}: $said"
  done
  orders ada/loom main co-lints forget "$one" "$two" --part=1h
  code=0
  orders ada/loom main co-lints give "$one" "$two" --part=1h || code=$?
  is "an answer that was let go" "$code" 3
  said=$(orders ada/loom main co-lints give "$one" "$two" --part=30m)
  [[ $said == "callers make $tmp/reading/build "*" --in-a-fence --answers ada/loom@$two"* ]] || fails "the answer: $said"
  touch "$tmp/limitless"
  code=0
  said=$({ echo 3; printf '%s\0' ada/loom one true; } | PATH="$tmp/bin:$PATH" bash "$tmp/run.sh") || code=$?
  is "a run without a limit of its own" "$code $said" \
    "2 refused: a run gets no memory limit of its own: Failed to connect to bus No medium found"
fi
echo "the files, the words, the ends of a run and the folder it begins with"
