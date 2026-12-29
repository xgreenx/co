#!/bin/bash
# Makes a fresh Ubuntu 24.04 into the build server, and an old one equal to these files again. Run as root from the copied
# folder, with the queue's public key beside it as job.pub, and in `commits`, if you like, what these files are.
set -euo pipefail
cd "$(dirname "$0")"
[ "$(id -u)" = 0 ]
[ "$(. /etc/os-release; echo "$VERSION_ID")" = 24.04 ]
[ -e /dev/kvm ] || { echo "no /dev/kvm: this machine can't run virtual machines" >&2; exit 1; }
ssh-keygen -l -f job.pub > /dev/null
export DEBIAN_FRONTEND=noninteractive

apt-get update -q
apt-get install -yq --no-install-recommends \
  cloud-image-utils curl git gpgv nftables qemu-system-x86 qemu-utils ubuntu-cloudimage-keyring unattended-upgrades
apt-get upgrade -yq

id job > /dev/null 2>&1 || useradd --system --create-home --home-dir /var/empty/job --shell /bin/sh job
id base > /dev/null 2>&1 || useradd --system --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin base
# Whoever makes the images of other people's projects can write none of ours. `asks`: who may ask for one.
id stranger > /dev/null 2>&1 || useradd --system --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin stranger
getent group asks > /dev/null || groupadd --system asks
# What is private is the user `private`'s: its images, the mains they are made from, and their recipes. `job` finds by the recipes
# which repository is private; the jobs of all other repositories read none of it.
id private > /dev/null 2>&1 || useradd --system --user-group --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin private
usermod -a -G private job
install -d -m 0755 /var/lib/build-server
install -d -m 0750 -o private -g private /var/lib/build-server/private
# Whose turn it is to make an image in full.
getent group makers > /dev/null || groupadd --system makers
for maker in base private; do usermod -a -G makers "$maker"; done
touch /var/lib/build-server/turn
chown root:makers /var/lib/build-server/turn
chmod 0640 /var/lib/build-server/turn
install -d -m 0755 -o base -g base /var/lib/build-server/images
install -d -m 0755 -o stranger -g stranger /var/lib/build-server/strangers

rm -rf /usr/local/lib/build-server
install -d -m 0755 /usr/local/lib/build-server
cp -r host guest /usr/local/lib/build-server/
chmod -R u=rwX,go=rX /usr/local/lib/build-server
install -d /usr/local/lib/build-server/guest/private
chown -R root:private /usr/local/lib/build-server/guest/private
chmod -R u=rwX,g=rX,o= /usr/local/lib/build-server/guest/private

# Updates by themselves, with a restart when one needs it.
cat > /etc/apt/apt.conf.d/60-build-server <<'END'
APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
Unattended-Upgrade::Automatic-Reboot "true";
Unattended-Upgrade::Automatic-Reboot-Time "05:00";
END

install -m 0644 host/nftables.conf /etc/nftables.conf
nft -c -f /etc/nftables.conf
systemctl enable -q nftables
systemctl restart nftables

install -m 0644 job.pub /etc/ssh/job.pub
install -m 0644 host/sshd.conf /etc/ssh/sshd_config.d/00-build-server.conf
sshd -t
systemctl reload ssh 2> /dev/null || systemctl try-restart ssh

# The calls that wait for a place, as locks: host/door.py.
echo 'd /run/build-row 0700 job job' > /etc/tmpfiles.d/build-row.conf
systemd-tmpfiles --create /etc/tmpfiles.d/build-row.conf

# The build folders of branches, which an older version of these files kept.
systemctl disable -q --now build-folders.socket build-folders.service 2> /dev/null || true
rm -f /etc/systemd/system/build-folders.socket /etc/systemd/system/build-folders.service
rm -rf /var/lib/build-server/folders
install -m 0644 units/build* /etc/systemd/system/
# The units of private repositories are the same files under another name, each with what differs beside it.
for unit in job:private base:private-base; do
  own=/etc/systemd/system/build-${unit#*:}@.service
  install -m 0644 "units/build-${unit%:*}@.service" "$own"
  install -d "$own.d"
  install -m 0644 "units/private/${unit%:*}.conf" "$own.d/private.conf"
done
install -m 0644 units/build-base@.timer /etc/systemd/system/build-private-base@.timer
systemctl daemon-reload
# A new server takes no job before `systemctl enable --now build-job.socket`.
systemctl try-restart build-job.socket
systemctl enable -q --now build-stranger.socket
systemctl try-restart build-stranger.service
# A repository whose recipe is gone from its place leaves nothing behind, and no image that is being made comes after it.
systemctl list-units --all --plain --no-legend 'build-base@*' 'build-private-base@*' | cut -d' ' -f1 | while read -r unit; do
  recipes=repositories
  [[ $unit != build-private-base@* ]] || recipes=private
  name=${unit#*@}
  [ ! -e "guest/$recipes/$(systemd-escape --unescape "${name%.*}").env" ] || continue
  [[ $unit != *.timer ]] || systemctl disable -q "$unit"
  systemctl stop "$unit"
done
python3 -I /usr/local/lib/build-server/host/recipes.py
for kind in repositories:build-base private:build-private-base; do
  [ -d "guest/${kind%:*}" ] || continue
  (cd "guest/${kind%:*}" && find . -mindepth 2 -name '*.env' -printf '%P\n') | while read -r file; do
    unit=${kind#*:}@$(systemd-escape "${file%.env}")
    systemctl enable -q --now "$unit.timer"
    systemctl start --no-block "$unit.service"
  done
done
# The folder was emptied above, so these stand there only once every step before this one passed.
if [ -e commits ]; then install -m 0644 commits /usr/local/lib/build-server/commits; fi
echo "the build server is set up; journalctl -fu 'build-base@*' shows the images being made"
