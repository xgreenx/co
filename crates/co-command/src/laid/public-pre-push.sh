#!/bin/sh
# Laid by co.
# git's pre-push hook in each clone of a public repository of ours: nothing is sent while `build/names.sh`
# finds a word or an id of this company or a credential in it, or fails itself.
exec "$(dirname "$0")/../../names.sh" push "$1"
