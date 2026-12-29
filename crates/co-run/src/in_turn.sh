# Runs a command of forge once as it is and once for each word, and has report.sh tell what became of the tests each time.
# in_turn.sh <option> <the word that changes nothing> <word>… -- <command>…
set -u
option=$1 words=()
shift
while [ "$1" != -- ]; do
  words+=("$1")
  shift
done
shift
report=$(mktemp)
ended() { bash -c "$CO_REPORT" report "$CO_MARK" turn "$report" "$1"; }
"$@" "$option" "${words[0]}" --json > "$report"
code=$?
# Without a report nothing was built, and no other word would tell more.
if [ "$(head -c 2 "$report")" != '{"' ]; then
  cat "$report"
  exit $((code ? code : 1))
fi
# What was printed before it may have no end of line.
printf '\n%s\n' "$CO_MARK turns ${#words[@]}"
ended "$code"
# Beside a test that fails anyway each word runs them all: the first failure could be that one.
others=()
[ "$code" != 0 ] || others=(--fail-fast)
# The machine ends the job after half an hour, what came before this script included, and with it what is told here.
end=1500
for ((n = 1; n < ${#words[@]}; n++)); do
  left=$((end - SECONDS))
  ((left > 0)) || break
  limit=()
  # A command without one of its checks may never end. macOS has no such program.
  command -v timeout > /dev/null && limit=(timeout $((left < 300 ? left : 300)))
  ${limit[@]+"${limit[@]}"} "$@" ${others[@]+"${others[@]}"} "$option" "${words[n]}" --json > "$report" 2> /dev/null
  ended "$?"
done
exit 0
