#!/bin/sh
# Runs a command that downloads, up to three times: a server or the network may fail once.
#
#   sh .github/again.sh <command> [<word>...]    ends as the last try did
set -u
for pause in 15 45; do
  code=0
  "$@" || code=$?
  [ "$code" != 0 ] || exit 0
  echo "ended with $code, again in $pause seconds: $*" >&2
  sleep "$pause"
done
exec "$@"
