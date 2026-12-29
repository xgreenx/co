#!/bin/bash
# Makes a fresh Ubuntu into the machine of one repository: the tools, a checkout of its main at /home/dev/checkout, built.
# Runs once, as root. $1: <owner>/<name>. repositories/<owner>/<name>.sh runs as `dev` with the functions of tools.sh; the variables in the .env beside it
# hold for it and for each job; root installs the packages of Ubuntu that it writes into ~/packages; <name>.root.sh, where
# there is one, runs then as root; <name>.build.sh, where there is one, builds the checkout, here and in next.sh;
# <name>.job.sh as `dev` in each job, after its files came in, with the job's command as its words.
# With main.pack in its folder the checkout is made from that, without a clone.
# With a commit as $2 it is the machine of a repository without files of its own: any.sh prepares it at that commit, and
# nothing of the repository runs while there is a network.
set -euo pipefail
cd /root/build
own=repositories/$1
[ -z "${2:-}" ] || own=any
export DEBIAN_FRONTEND=noninteractive

apt-get update -q
apt-get install -yq --no-install-recommends software-properties-common
# git and the kernel as new as on GitHub's own machines: an older kernel gives two quick writes of a file one time.
add-apt-repository -yn ppa:git-core/ppa
apt-get update -q
apt-get upgrade -yq
apt-get install -yq --no-install-recommends linux-image-virtual-hwe-24.04 \
  build-essential ca-certificates clang cmake curl git jq libssl-dev lld pkg-config procps protobuf-compiler python3 \
  rsync sqlite3 unzip xz-utils zsh

useradd --create-home --shell /bin/bash dev
cat > /etc/build-environment <<'END'
HOME=/home/dev
USER=dev
LANG=C.UTF-8
PATH=/home/dev/.cargo/bin:/home/dev/bin:/usr/local/bin:/usr/bin:/bin
CARGO_TERM_COLOR=never
CARGO_INCREMENTAL=0
END
[ ! -e "$own.env" ] || cat "$own.env" >> /etc/build-environment

install -m 0644 "$own.sh" /home/dev/prepare.sh
install -m 0644 tools.sh /home/dev/tools.sh
# What builds main is root's: no code of main puts another file in its place.
install -m 0644 tools.sh /usr/local/lib/build-tools.sh
install -m 0644 main.sh /usr/local/lib/build-main.sh
[ ! -e "$own.build.sh" ] || install -m 0644 "$own.build.sh" /usr/local/lib/build-checkout.sh
as_dev() { env -i $(cat /etc/build-environment) setpriv --reuid=dev --regid=dev --init-groups --no-new-privs "$@"; }
cd /home/dev
as_dev git config --global user.name Build
as_dev git config --global user.email build@localhost
if [ -e /root/build/main.pack ]; then
  # A private repository: nothing here can sign in for it. Its public submodules come from GitHub, below.
  as_dev git init -q checkout
  cd checkout
  as_dev git remote add origin "https://github.com/$1"
  install -m 0600 -o dev -g dev /root/build/main.pack ../main.pack
  as_dev bash /usr/local/lib/build-main.sh ../main.pack
  rm ../main.pack
  as_dev env GIT_TERMINAL_PROMPT=0 git submodule -q update --init --recursive
elif [ -z "${2:-}" ]; then
  as_dev git clone -q --recurse-submodules "https://github.com/$1" checkout
  cd checkout
else
  as_dev git init -q checkout
  cd checkout
  as_dev env GIT_TERMINAL_PROMPT=0 git -c credential.helper= fetch -q --depth 1 --no-recurse-submodules "https://github.com/$1" "$2"
  as_dev git -c core.hooksPath=/dev/null checkout -q --detach FETCH_HEAD
fi
as_dev bash -euo pipefail -c '. ../tools.sh; . ../prepare.sh; [ ! -e /usr/local/lib/build-checkout.sh ] || . /usr/local/lib/build-checkout.sh'
# Names alone, each from Ubuntu's own archive: no option, no path, and none that ends in the sign for "remove".
[ ! -e ../packages ] || grep -xE '[a-z0-9]([a-z0-9+.-]*[a-z0-9+])?' ../packages |
  xargs apt-get install -yq --no-install-recommends --no-remove
[ ! -e "/root/build/$own.root.sh" ] || bash -euo pipefail "/root/build/$own.root.sh"
[ ! -e "/root/build/$own.job.sh" ] || install -m 0644 "/root/build/$own.job.sh" /usr/local/lib/build-job.sh
# What any.sh says of the toolchain, as it read it: a name of rustup's own.
[ ! -e ../environment ] || grep -xE 'RUSTUP_TOOLCHAIN=[a-z0-9.-]+' ../environment >> /etc/build-environment
# A job has no network.
echo 'CARGO_NET_OFFLINE=true' >> /etc/build-environment

cd /root/build
install -m 0644 runner.py /usr/local/lib/build-runner.py
install -m 0644 locks.py /usr/local/lib/build-locks.py
install -m 0644 next.sh /usr/local/lib/build-next.sh
install -m 0644 build-runner.service /etc/systemd/system/
systemctl enable -q build-runner.service
# Nothing of its own starts in a job's machine or waits for a network there.
systemctl disable -q apt-daily.timer apt-daily-upgrade.timer unattended-upgrades.service ssh.service 2>/dev/null || true
# The first line's units come before the runner in the order of a start, the others beside it.
systemctl mask -q lvm2-monitor.service snapd.apparmor.service systemd-binfmt.service systemd-timesyncd.service \
  apport.service ModemManager.service rsyslog.service snapd.seeded.service snapd.service snapd.socket udisks2.service \
  systemd-networkd-wait-online.service
touch /etc/cloud/cloud-init.disabled
# The kernel holds the drivers of its disk, so it starts without an initrd, whose reading and unpacking take two seconds.
root=$(findmnt -no PARTUUID /)
echo "GRUB_FORCE_PARTUUID=${root:?}" > /etc/default/grub.d/40-force-partuuid.cfg
update-grub
apt-get clean
fstrim -a
