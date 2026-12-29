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
  # The names of the built tests whose digest is asked for, a line each.
  named='
import base64, hashlib, json, sys
asked = base64.b64decode(sys.argv[1])
asked = {asked[at:at + 3] for at in range(0, len(asked), 3)}
told = sys.stdin.read()
if sys.argv[2] == "nextest":
    names = {name for suite in json.loads(told)["rust-suites"].values() for name in suite["testcases"]}
else:
    names = {line[:-len(": test")] for line in told.splitlines() if line.endswith(": test")}
built = {name: hashlib.sha256(name.encode()).digest()[:3] for name in sorted(names)}
for name, digest in built.items():
    if digest in asked:
        print(name)
missing = len(asked.difference(built.values()))
if missing:
    print(
        f"{missing} of the {len(asked)} tests that this run keeps to are not built here by that name and do not run:"
        " code for another system, or a test that a macro names",
        file=sys.stderr,
    )
'
  if [ "$#" = 0 ]; then
    built=$("${own[@]}" -- --list) || exit
    names=$(python3 -Ic "$named" "$digests" cargo <<< "$built") || exit
  else
    built=$(cargo nextest list --message-format json "${@:6}") || exit
    names=$(python3 -Ic "$named" "$digests" nextest <<< "$built") || exit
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
