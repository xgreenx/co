# Runs a `cargo test` by nextest, and by itself on a machine without that.
# nextest.sh <texts, where the tests in the code's texts run too, or none> <number of words> <cargo test …> <cargo nextest run …>
set -u
texts=$1 count=$2
shift 2
own=("${@:1:count}")
shift "$count"
if ! cargo nextest --version > /dev/null 2>&1; then
  "${own[@]}"
  exit
fi
"$@"
code=$?
# 100: a test failed. By any other code nothing was built.
if [ "$texts" = texts ] && { [ "$code" = 0 ] || [ "$code" = 100 ]; }; then
  # The words that pick tests pick among these too.
  "${own[@]:0:2}" --doc "${own[@]:2}" || code=$((code ? code : $?))
fi
exit "$code"
