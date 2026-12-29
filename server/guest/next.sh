# Brings the checkout of a standing image to the newest main and builds it, as `dev`, in the checkout, with a network.
# git writes the files that differ and leaves all others their times, so cargo builds from those files on.
set -euo pipefail
here=$(dirname "$0")
# The machine of a job has no network, and its settings say so to cargo.
export CARGO_NET_OFFLINE=false GIT_TERMINAL_PROMPT=0
# A minute without data ends a fetch.
export GIT_HTTP_LOW_SPEED_LIMIT=1 GIT_HTTP_LOW_SPEED_TIME=60
# Nothing at the start of the machine waits for the network.
for try in $(seq 30); do
  ! git fetch -q origin main || break
  [ "$try" != 30 ] || { echo "main is out of reach" >&2; exit 1; }
  sleep 2
done
git merge -q --ff-only FETCH_HEAD
git submodule -q update --init --recursive
. "$here/build-tools.sh"
. "$here/build-checkout.sh"
