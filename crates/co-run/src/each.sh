# Runs several commands one after another, each to its end whatever became of those before it, and marks where each begins
# and how it ended.
# each.sh <mark> {<how many words> <word>…}…
set -u
mark=$1 number=0 failed=0
shift
while [ $# -gt 0 ]; do
  count=$1
  shift
  own=("${@:1:count}")
  shift "$count"
  number=$((number + 1))
  echo "$mark $number begins"
  began=$SECONDS
  "${own[@]}" < /dev/null 2>&1
  code=$?
  [ "$code" = 0 ] || failed=1
  # What it printed last may have no end of line.
  printf '\n%s\n' "$mark $number ended $code $((SECONDS - began))"
done
exit "$failed"
