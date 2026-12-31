# Runs a `cargo test` by nextest, and by itself on a machine or for a project without that.
# nextest.sh <texts, where the tests in the code's texts run too, or none> <the digests of the tests to keep to, or
# nothing> <number of words> <cargo test …> [<cargo nextest run --no-fail-fast --no-tests=fail …>]
set -u
texts=$1 digests=$2 count=$3
shift 3
own=("${@:1:count}")
shift "$count"
if [ "$#" = 0 ] || ! cargo nextest --version > /dev/null 2>&1; then
  set --
fi
# An older bash takes an empty list for an unset one, hence the `+` below.
picked=()
if [ "$digests" ]; then
  # This `co` prints the names of the built tests whose digest is asked for, a line each.
  if [ "$#" = 0 ]; then
    built=$("${own[@]}" -- --list) || exit
    names=$("$CO_PROGRAM" server picked "$digests" cargo <<< "$built") || exit
  else
    built=$(cargo nextest list --message-format json "${@:6}") || exit
    names=$("$CO_PROGRAM" server picked "$digests" nextest <<< "$built") || exit
  fi
  if [ ! "$names" ]; then
    echo "none of the tests that this run keeps to is built here" >&2
    exit 1
  fi
  picked=(-- --exact)
  while read -r name; do
    picked+=("$name")
  done <<< "$names"
fi
# Starts a test program of the kind <1>, whose tests are told by report.sh where whoever started this script gave it.
starts() {
  local kind=$1
  shift
  if [ "${CO_REPORT:-}" ]; then
    bash -c "$CO_REPORT" report "$CO_MARK" "$kind" "$@"
  else
    "$@"
  fi
}
if [ "$#" = 0 ]; then
  starts cargo "${own[@]}" ${picked[@]+"${picked[@]}"}
  exit
fi
starts nextest "$@" ${picked[@]+"${picked[@]}"}
code=$?
# 4: no test was picked, which cargo's own runner lets pass.
[ "$code" != 4 ] || code=0
# 100: a test failed. By any other code nothing was built. None of the picked ones stands in a text.
if [ "$texts" = texts ] && [ ! "$digests" ] && { [ "$code" = 0 ] || [ "$code" = 100 ]; }; then
  # The words that pick tests pick among these too.
  starts cargo "${own[@]:0:2}" --doc "${own[@]:2}" || code=$((code ? code : $?))
fi
exit "$code"
