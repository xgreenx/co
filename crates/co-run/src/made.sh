# Makes what a command needs of the files below a folder, then starts it: <folder> <lines that make it>... -- <command>
# No package that is fetched here runs a script of its own.
top=$1
shift
while [ "$1" != -- ]; do
  echo "== $1"
  (cd "$top" && npm_config_ignore_scripts=true pnpm_config_ignore_scripts=true /bin/bash -euo pipefail -c "$1") || exit
  shift
done
shift
echo "== $*"
exec "$@"
