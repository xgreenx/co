# Tests a change as it is, then once with each of its trials, and says of each trial whether a test fell.
# trials.sh <the way up to the top folder> <first, or again where the change passed already> <how many trials>
# <nextest.sh's own call, with nothing for its digests>…
set -u -o pipefail
root=$1 first=$2 many=$3
shift 3
before=("${@:1:5}") after=("${@:7}")
early=("${after[@]}")
for ((at = after[0] + 1; at < ${#after[@]}; at++)); do
  [ "${early[at]}" != --no-fail-fast ] || early[at]=--fail-fast
done
# The words of nextest, none where the project or the machine has it not.
next=("${early[@]:after[0]+1}")
[ "${#next[@]}" = 0 ] || cargo nextest --version > /dev/null 2>&1 || next=()
# No test sees what is laid for the trials.
laid=$(mktemp -d)
mv "$root/.co-trials" "$laid/trials" || exit
laid=$laid/trials
if [ "$first" = first ]; then
  # No line of a test reads as an answer.
  "${before[@]}" "$(cat "$laid/tests")" "${after[@]}" 2>&1 | sed 's/^trials: / &/' || exit
fi
echo "trials: $many"
# Runs a command for what is left of the five minutes of a trial: without one of its rules a program may never end. macOS has
# no such program.
limited() {
  local left=$((300 - SECONDS + began))
  ((left > 0)) || return 124
  if command -v timeout > /dev/null; then timeout "$left" "$@"; else "$@"; fi
}
# The times that cargo and nextest tell in the log.
took() {
  sed -nE -e 's/^ *Finished .* in (.*)$/ build \1/p' -e 's/^ *Summary \[ *([^]]*)\].*/ tests \1/p' "$laid/log" | tr -d '\n'
}
patched() { git -C "$root" apply --whitespace=nowarn "$@"; }
for ((n = 1; n <= many; n++)); do
  # The machine ends the job after half an hour, and with it what is told here. A trial has five minutes of that, and what
  # came before this script the rest.
  ((SECONDS < 1400)) || break
  if ! patched "$laid/$n.patch"; then
    echo "$n unsure its patch does not apply there"
    continue
  fi
  began=$SECONDS code=0
  : > "$laid/log"
  # The likely tests alone first. Only one that falls, or that never ends, is an answer.
  if [ -e "$laid/$n.likely" ] && [ "${#next[@]}" != 0 ]; then
    limited "${next[@]:0:3}" -E "$(cat "$laid/$n.likely")" "${next[@]:3}" > "$laid/log" 2>&1
    code=$?
  fi
  spent=$(took)
  if [ "$code" != 100 ] && [ "$code" != 124 ]; then
    limited "${before[@]}" "$(cat "$laid/$n.tests")" "${early[@]}" > "$laid/log" 2>&1
    code=$?
    spent="$spent$(took)"
  fi
  echo "$n took $((SECONDS - began))s:$spent"
  test=$(sed -nE -e 's/^ *(FAIL|LEAK-FAIL|TIMEOUT|ABORT|SIG[A-Z]+) +\[[^]]*\] +(\([^)]*\) +)?[^ ]+ ([^ ]+)$/\3/p' \
    -e 's/^test ([^ ]+)( - should panic)? \.\.\. FAILED$/\1/p' "$laid/log" | tail -n 1)
  unbuilt=$(grep -m 1 -oE '^[0-9]+ of the [0-9]+ tests that this run keeps to' "$laid/log" | cut -d ' ' -f 1)
  error=$(grep -m 1 -E '^error(\[E[0-9]+\])?: ' "$laid/log")
  # nextest ends with 100 for a test that fell, and cargo with 101 for that and for code that does not compile.
  case $code in
    0) echo "$n held ${unbuilt:-0}" ;;
    100) echo "$n fell $test" ;;
    # One that fell in time is told, though another never ended.
    124) echo "$n ${test:+fell }${test:-endless}" ;;
    *)
      if [ "$test" ]; then
        echo "$n fell $test"
      elif [ "$error" ]; then
        echo "$n unbuilt $error"
      else
        echo "$n unsure $(grep -v '^ *$' "$laid/log" | tail -n 1)"
      fi
      ;;
  esac
  # On files that hold a trial still, the next one would tell of both.
  patched -R "$laid/$n.patch" || break
done
