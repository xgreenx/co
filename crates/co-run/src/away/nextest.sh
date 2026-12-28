# Runs a `cargo test` by nextest, and by itself on a machine or for a project without that.
# nextest.sh <texts, where the tests in the code's texts run too, or none> <the names of the tests to keep to, packed, or
# nothing> <number of words> <cargo test …> [<cargo nextest run …>]
set -u
texts=$1 packed=$2 count=$3
shift 3
own=("${@:1:count}")
shift "$count"
# An older bash takes an empty list for an unset one, hence the `+` below.
picked=()
if [ "$packed" ]; then
  names=$(set -o pipefail; printf %s "$packed" | base64 -d | gzip -d) || exit
  picked=(-- --exact)
  while read -r name; do
    picked+=("$name")
  done <<< "$names"
fi
if [ "$#" = 0 ] || ! cargo nextest --version > /dev/null 2>&1; then
  "${own[@]}" ${picked[@]+"${picked[@]}"}
  exit
fi
"$@" ${picked[@]+"${picked[@]}"}
code=$?
# 100: a test failed. By any other code nothing was built. None of the picked ones stands in a text.
if [ "$texts" = texts ] && [ ! "$packed" ] && { [ "$code" = 0 ] || [ "$code" = 100 ]; }; then
  # The words that pick tests pick among these too.
  "${own[@]:0:2}" --doc "${own[@]:2}" || code=$((code ? code : $?))
fi
exit "$code"
