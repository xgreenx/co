# Runs a command of a job and marks in its output what co-run reads of its tests.
# report.sh <mark> <kind> <command>…
#   job: starts its test programs by this script again, which CO_REPORT and CO_MARK hand on. builds: the same, and after a
#     failure it asks cargo whether a package is missing.
#   junit, jest: one test program of the settings, whose words name the file of its report as `<mark>file`.
#   nextest, cargo, forge, playwright: one test program. What it reports of its tests goes between the marks as it is.
# report.sh <mark> turn <report> <code>: the same of a forge that ended already.
set -u
mark=$1 kind=$2
shift 2
if [ "$kind" = job ] || [ "$kind" = builds ]; then
  export CO_REPORT=$BASH_EXECUTION_STRING CO_MARK=$mark
  "$@"
  code=$?
  [ "$code" != 0 ] && [ "$kind" = builds ] || exit "$code"
  manifest=() before=
  for word in "$@"; do
    [ "$before" != --manifest-path ] || manifest=("--manifest-path=$word")
    case $word in --manifest-path=*) manifest=("$word") ;; esac
    before=$word
  done
  # An older bash takes an empty list for an unset one, hence the `+`.
  asks() { cargo "$@" ${manifest[@]+"${manifest[@]}"} 2> /dev/null; }
  # A manifest that does not read is a fault of the commit.
  if asks metadata --offline --format-version 1 --no-deps > /dev/null; then
    # So is a lock file that is behind it. Cargo writes a new one here, and the next command has to find the commit's.
    lock=$(asks locate-project --workspace --message-format plain)
    lock=${lock%.toml}.lock own=$(mktemp)
    cp "$lock" "$own" 2> /dev/null || own=
    asks metadata --offline --format-version 1 --filter-platform "$(rustc -vV | sed -n 's/^host: //p')" > /dev/null ||
      printf '\n%s\n' "$mark lacks"
    if [ "$own" ]; then mv "$own" "$lock"; else rm -f "$lock"; fi
  fi
  exit "$code"
fi
# The tests may start such a job themselves.
unset CO_REPORT CO_MARK
sends() {
  # What the program printed last may have no end of line.
  echo
  if [ -s "$1" ]; then
    # co-run takes no larger one either.
    if [ "$(wc -c < "$1")" -gt 16000000 ]; then
      echo "$mark report too-large"
    else
      gzip -c "$1" | base64 | tr -d '\n' | fold -w 10000 | sed "s/^/$mark report /"
      echo
    fi
  fi
  echo "$mark ended $2"
}
# What was printed before it may have no end of line.
printf '\n%s\n' "$mark starts $kind"
if [ "$kind" = turn ]; then
  sends "$1" "$2"
  exit
fi
place=$(mktemp -d)
report=$place/report
case $kind in
  nextest)
    # A project's own setting wins over this one.
    printf '[profile.default.junit]\npath = "%s"\nstore-failure-output = false\n' "$report" > "$place/nextest.toml"
    set -- "${@:1:3}" --tool-config-file "co:$place/nextest.toml" "${@:4}"
    ;;
  junit | jest)
    words=()
    for word in "$@"; do words+=("${word//${mark}file/$report}"); done
    set -- "${words[@]}"
    ;;
  playwright)
    export PLAYWRIGHT_JSON_OUTPUT_NAME=$report
    words=() named='' before=''
    for word in "$@"; do
      case $before$word in --reporter?*) word=$word,json named=1 ;; esac
      words+=("$word")
      case $word in --reporter) before=$word ;; *) before='' ;; esac
    done
    [ "$named" ] || words+=(--reporter=list,json)
    set -- "${words[@]}"
    ;;
esac
"$@"
code=$?
sends "$report" "$code"
rm -r "$place"
exit "$code"
