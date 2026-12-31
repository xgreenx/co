# Runs a command once what it needs is made: <note> <what the note then says> <lines that make it>... -- <command>
umask 022
while [ "$1" != -- ]; do
  # The repository has none of the files that this one is made from.
  if [ -z "$1" ]; then echo "== not needed here: $3"; shift 3; continue; fi
  echo "== $3"
  rm -f "$1"
  bash -euo pipefail -c "$3" || exit
  # What git does not ignore goes before the next run, so it is made again then.
  if left=$(git -c core.excludesFile=/dev/null status --porcelain) && [ -z "$left" ]; then echo "$2" > "$1"; fi
  shift 3
done
shift
echo "== $*"
exec "$@"
