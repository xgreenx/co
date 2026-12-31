#!/bin/bash
# Builds a `co` on the build server and keeps it with its clippys in ~/programs/<commit>, where the runs that this `co` sends start
# it. `co` sends this text over ssh, and has systemd start it within the memory limit of a run.
#
# usage: install <commit of xgreenx/co>, with the files of that commit as a tar on its input
#
# It says nothing that matters but the reason of a failure, in its last lines.
set -euo pipefail
co=$1 programs=$HOME/programs answers=$HOME/answers folder=$HOME/work/xgreenx/co/program
mkdir -p "$programs" "$answers" "$HOME/checkout" "$folder"
exec 9> "$folder.lock"
flock 9
# Another call may have brought it while this one waited. Its files are read all the same: who sends them breaks off otherwise.
[ ! -x "$programs/$co/co" ] || { cat > /dev/null; exit 0; }
rm -rf "$folder.new"
mkdir "$folder.new"
tar -xf - -C "$folder.new"
# By content, without times: a file that is equal there stays as old as it was, and nothing is built anew for it. What a build brought
# stays too: it brings the source of a clippy once.
rsync -rlpc --delete --force --exclude=/.git --exclude=/target --exclude='/clippy/*/target' --exclude='/clippy/*/source' "$folder.new/" "$folder/"
rm -rf "$folder.new"

# The fence of a run: one path for the build, a /tmp of its own, and no way to the programs, the answers, the limits or systemd.
bwrap --dev-bind / / --bind "$folder" "$HOME/checkout" --tmpfs /tmp --proc /proc --ro-bind /sys /sys --tmpfs /run/user \
  --ro-bind "$programs" "$programs" --ro-bind "$answers" "$answers" \
  --unsetenv XDG_RUNTIME_DIR --unsetenv DBUS_SESSION_BUS_ADDRESS --unshare-pid --die-with-parent \
  --chdir "$HOME/checkout" --setenv PATH "$HOME/.cargo/bin:$PATH" -- \
  timeout --kill-after=10 1800 bash -ec 'umask 022
    rustup toolchain install --profile minimal
    bash clippy/build.sh
    cargo build --release --locked -p co-cli --bin co' < /dev/null 9>&-

# Under its own name only once it is whole; a run that goes on keeps the files that it has open.
new=$programs/$co.new
rm -rf "$new"
mkdir "$new"
cp "$folder/target/release/co" "$new/co"
# What was built of a clippy that this version lacks may stand there still.
for commit in "$folder"/clippy/*/commit; do
  version=${commit%/commit}
  cp "$version/target/release/co-clippy" "$new/co-clippy-${version##*/}"
done
sha256sum "$new"/co-clippy-* | sed 's/ .*//' | sha256sum | cut -c1-16 > "$new/clippy"
# A folder without its `co` stands there where somebody cleaned files: `mv` would lay the new one into it.
rm -rf "${programs:?}/$co"
mv "$new" "$programs/$co"
