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
# Whoever keeps the build folders of branches, and who may ask for one.
id folders > /dev/null 2>&1 || useradd --system --no-create-home --home-dir /nonexistent --shell /usr/sbin/nologin folders
getent group folder-asks > /dev/null || groupadd --system folder-asks
install -d -m 0755 /var/lib/build-server
install -d -m 0700 -o folders -g folders /var/lib/build-server/folders
install -d -m 0755 -o base -g base /var/lib/build-server/images
install -d -m 0755 -o stranger -g stranger /var/lib/build-server/strangers

rm -rf /usr/local/lib/build-server
install -d -m 0755 /usr/local/lib/build-server
cp -r host guest /usr/local/lib/build-server/
chmod -R u=rwX,go=rX /usr/local/lib/build-server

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

install -m 0644 units/* /etc/systemd/system/
systemctl daemon-reload
# A new server takes no job before `systemctl enable --now build-job.socket`.
systemctl try-restart build-job.socket
systemctl enable -q --now build-stranger.socket
systemctl try-restart build-stranger.service
systemctl enable -q --now build-folders.socket
systemctl try-restart build-folders.service
(cd guest/repositories && printf '%s\n' */*.env) | while read -r file; do
  unit=build-base@$(systemd-escape "${file%.env}")
  systemctl enable -q --now "$unit.timer"
  systemctl start --no-block "$unit.service"
done
# The folder was emptied above, so these stand there only once every step before this one passed.
if [ -e commits ]; then install -m 0644 commits /usr/local/lib/build-server/commits; fi
echo "the build server is set up; journalctl -fu 'build-base@*' shows the images being made"
