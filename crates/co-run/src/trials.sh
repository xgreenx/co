# Tests a change as it is, then once with each of its trials, and says of each trial whether a test fell.
# trials.sh <the way up to the top folder> <first, or again where the change passed already> <how many trials>
# <nextest.sh's own call, with nothing for its digests>…
set -u -o pipefail
root=$1 first=$2 many=$3
shift 3
before=("${@:1:5}") after=("${@:7}")
# No test sees what is laid for the trials.
laid=$(mktemp -d)
mv "$root/.co-trials" "$laid/trials" || exit
laid=$laid/trials
early=("${after[@]:0:after[0]+1}")
for word in "${after[@]:after[0]+1}"; do
  [ "$word" != --no-fail-fast ] || word=--fail-fast
  early+=("$word")
  # nextest.sh hands the words from here on to the list of the tests too.
  [ "$word" != --no-tests=pass ] || [ ! -e "$laid/likely.toml" ] || early+=("--tool-config-file=co:$laid/likely.toml")
done
if [ "$first" = first ]; then
  # No line of a test reads as an answer.
  "${before[@]}" "$(cat "$laid/tests")" "${after[@]}" 2>&1 | sed 's/^trials: / &/' || exit
fi
# The log of a trial is read for what fell in it, so no mark of a report stands there.
unset CO_REPORT
echo "trials: $many"
limit=()
# Without one of its rules a program may never end. macOS has no such program.
command -v timeout > /dev/null && limit=(timeout 300)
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
  began=$SECONDS
  ${limit[@]+"${limit[@]}"} "${before[@]}" "$(cat "$laid/$n.tests")" "${early[@]}" > "$laid/log" 2>&1
  code=$?
  echo "$n took $((SECONDS - began))s:$(took)"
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
