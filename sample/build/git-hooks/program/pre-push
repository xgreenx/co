#!/bin/sh
# Laid by co.
# git's pre-push hook in each clone of a public repository of ours: nothing is sent while `co names` finds a word or an id
# of this company or a credential in it, fails, or is missing.
exec "$(dirname "$0")/../../../bin/co" names push "$1"
