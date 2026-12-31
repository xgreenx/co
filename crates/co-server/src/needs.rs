//! What the machine has to have: for each thing the shell lines that ask for it, which change nothing, and those that
//! bring it.

use std::{
    borrow::Cow,
    collections::BTreeSet,
};

use co_core::attached::Sum;
use sha2::{
    Digest as _,
    Sha256,
};
use shlex::QuoteError;

use crate::{
    host::Login,
    table::{
        Own,
        ServerTable,
        Source,
        Tool,
        Toolchain,
        Unpack,
        User,
    },
};

/// The packages that every run needs: its fence, its files and its limits, and what builds the program of `co` that takes it.
const PACKAGES: [&str; 14] = [
    "bubblewrap",
    "build-essential",
    "bzip2",
    "ca-certificates",
    "curl",
    "dbus-user-session",
    "git",
    "nftables",
    "openssh-server",
    "procps",
    "rsync",
    "unattended-upgrades",
    "unzip",
    "xz-utils",
];
/// The first `rustup` that installs what a `rust-toolchain.toml` names; Ubuntu's own is older.
const RUSTUP_FROM: &str = "1.28.0";
/// The one that is brought. It updates itself as it installs a toolchain.
const RUSTUP: &str = "1.28.2";
/// The checksum of its installer for x86-64.
const RUSTUP_SUM: &str =
    "20a06e644b0d9bd2fbdbfd52d42540bdde820ea7df86e92e533c073da0cdd43c";
/// From outside port 22 alone comes in, since tests open ports of their own.
const FIREWALL: &str = include_str!("firewall.conf");
/// Updates by themselves, with a restart where one needs it.
const UPDATES: &str = r#"APT::Periodic::Update-Package-Lists "1";
APT::Periodic::Unattended-Upgrade "1";
Unattended-Upgrade::Automatic-Reboot "true";
Unattended-Upgrade::Automatic-Reboot-Time "05:00";
"#;
/// `bwrap` makes a run's fence without root, which Ubuntu's AppArmor keeps from most programs.
const FENCES: &str = "kernel.apparmor_restrict_unprivileged_userns = 0\n";
/// All runs together leave the machine some memory for itself.
const MEMORY: &str = "[Slice]\nMemoryMax=85%\n";
/// apt without a question to anybody. A new Ubuntu updates itself in its first minutes and holds dpkg's lock meanwhile.
const INSTALL: &str = "DEBIAN_FRONTEND=noninteractive apt-get -o DPkg::Lock::Timeout=600 install -yq --no-install-recommends";
/// The lists have a lock of their own, for which apt does not wait.
const UPDATE: &str = "apt-get update -q || { sleep 60; apt-get update -q; }";

/// One thing that the machine has to have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Need {
    /// What it is.
    pub name: String,
    /// The shell lines that succeed where it stands.
    pub(crate) stands: String,
    /// The shell lines that bring it.
    pub(crate) brings: String,
    /// Whether root alone can ask.
    pub(crate) root_asks: bool,
}

impl Need {
    fn new(
        name: impl Into<String>,
        stands: impl Into<String>,
        brings: impl Into<String>,
    ) -> Need {
        Need {
            name: name.into(),
            stands: stands.into(),
            brings: brings.into(),
            root_asks: false,
        }
    }

    /// The file `path` with `text`, then `then`. Where that fails or is cut off, the file is again as it was before, so that a
    /// machine that was closed stays so at its next start: a file with `text` alone says that both are done.
    fn file(
        name: &str,
        path: &str,
        mode: &str,
        text: &str,
        then: &str,
    ) -> Result<Need, QuoteError> {
        let text = shlex::try_quote(text)?;
        let new = format!("mv {path}.new {path}");
        let puts = match then {
            "" => new,
            then => format!(
                "rm -f {path}.old\n[ ! -e {path} ] || cp -p {path} {path}.old\n\
                 trap 'if [ -e {path}.old ]; then mv {path}.old {path}; else rm -f {path}; fi' EXIT\n\
                 {new}\n{then}\ntrap - EXIT\nrm -f {path}.old"
            ),
        };
        Ok(Need::new(
            name,
            format!("printf %s {text} | cmp -s - {path}"),
            format!(
                "mkdir -p \"$(dirname {path})\"\nprintf %s {text} > {path}.new\nchmod {mode} {path}.new\n{puts}"
            ),
        ))
    }

    /// Asks for `also` too.
    fn and(mut self, also: &str) -> Need {
        self.stands = format!("{}\n{also}", self.stands);
        self
    }

    /// Asks for `also` too, as root.
    fn and_root(self, also: &str) -> Need {
        Need {
            root_asks: true,
            ..self.and(also)
        }
    }

    fn packages(name: &str, packages: BTreeSet<Cow<'_, str>>) -> Need {
        let count = packages.len();
        let packages = packages.into_iter().collect::<Vec<_>>().join(" ");
        Need::new(
            name,
            format!(
                "[ \"$(dpkg-query -W -f '${{db:Status-Status}}\\n' {packages} 2> /dev/null | grep -cx installed)\" = {count} ]"
            ),
            format!("{UPDATE}\n{INSTALL} {packages}"),
        )
    }

    /// `lines` as the user of all runs, in its home, whether root starts them or that user.
    fn as_dev(lines: &str) -> Result<String, QuoteError> {
        let lines = shlex::try_quote(lines)?;
        Ok(format!(
            "as=()\n[ \"$(id -u)\" != 0 ] || as=(runuser -u dev --)\n\
             \"${{as[@]}}\" env -C /home/dev HOME=/home/dev USER=dev RUSTUP_AUTO_INSTALL=0 \
             PATH=\"/home/dev/.cargo/bin:$PATH\" bash -euo pipefail -c {lines}"
        ))
    }
}

impl TryFrom<&Source> for Need {
    type Error = QuoteError;

    fn try_from(source: &Source) -> Result<Need, QuoteError> {
        let Source {
            name,
            key,
            sha256,
            from,
        } = source;
        let at = format!("/usr/share/keyrings/{name}.asc");
        let list = format!("/etc/apt/sources.list.d/{name}.list");
        let line = format!("deb [signed-by={at}] {from}\n");
        let line = shlex::try_quote(&line)?;
        Ok(Need::new(
            format!("the packages of {name}"),
            format!(
                "printf %s {line} | cmp -s - {list}\necho '{sha256}  {at}' | sha256sum -c --quiet -"
            ),
            format!(
                "{}\nchmod 0644 {at}.new\nmv {at}.new {at}\nprintf %s {line} > {list}",
                Fetch {
                    url: key,
                    sum: &sha256.to_string(),
                    to: &format!("{at}.new")
                }
                .lines()
            ),
        ))
    }
}

impl TryFrom<&Toolchain> for Need {
    type Error = QuoteError;

    fn try_from(toolchain: &Toolchain) -> Result<Need, QuoteError> {
        let version = &toolchain.version;
        let mut asks = format!(
            "has=$(rustup component list --installed --toolchain {version})\ngrep '^rustc' <<< \"$has\""
        );
        let mut brings = format!("rustup toolchain install --profile minimal {version}");
        for component in &toolchain.components {
            asks.push_str(&format!("\ngrep '^{component}' <<< \"$has\""));
            brings.push_str(&format!(" --component {component}"));
        }
        Ok(Need::new(
            format!("Rust {version}"),
            Need::as_dev(&asks)?,
            Need::as_dev(&brings)?,
        ))
    }
}

impl From<&Tool> for Need {
    fn from(tool: &Tool) -> Need {
        let Tool {
            name,
            version,
            url,
            sha256,
            unpack,
            then,
        } = tool;
        let at = format!("/opt/{name}/{version}");
        let new = format!("/opt/{name}/.new-{version}");
        let unpack = match unpack {
            Unpack::Folder => {
                "tar -xf .file --strip-components=1 --no-same-owner".to_owned()
            }
            Unpack::Programs => "tar -xf .file -C bin --no-same-owner".to_owned(),
            Unpack::Program => format!("install -m 0755 .file bin/{name}"),
        };
        // A tool that is finished otherwise is another one, though its file is the same.
        let whole = format!("{sha256}\n{unpack}\n{then}");
        let whole = Sum::from(<[u8; 32]>::from(Sha256::digest(whole)));
        let fetch = Fetch {
            url,
            sum: &sha256.to_string(),
            to: ".file",
        };
        Need::new(
            format!("{name} {version}"),
            format!("[ \"$(cat {at}/.sum)\" = {whole} ]"),
            format!(
                "rm -rf {new}\nmkdir -p {new}/bin\ncd {new}\n{}\n{unpack}\nrm .file\nexport PATH=\"{new}/bin:$PATH\"\n{then}\n\
                 echo {whole} > .sum\ncd /\nrm -rf {at}\nmv {new} {at}",
                fetch.lines()
            ),
        )
    }
}

impl TryFrom<&Own> for Need {
    type Error = QuoteError;

    fn try_from(own: &Own) -> Result<Need, QuoteError> {
        let lines = |lines: &str| match own.user {
            User::Root => Ok(lines.to_owned()),
            User::Dev => Need::as_dev(lines),
        };
        let need = Need::new(own.name.clone(), lines(&own.stands)?, lines(&own.brings)?);
        Ok(Need {
            root_asks: own.user == User::Root,
            ..need
        })
    }
}

/// A file that comes from its maker.
struct Fetch<'a> {
    url: &'a str,
    sum: &'a str,
    to: &'a str,
}

impl Fetch<'_> {
    /// The shell lines that bring it; one that brings nothing for a minute ends.
    fn lines(&self) -> String {
        let Fetch { url, sum, to } = self;
        format!(
            "curl -fsSL --proto '=https' --retry 3 --connect-timeout 20 --speed-limit 1000 --speed-time 60 -o {to} '{url}'\n\
             echo '{sum}  {to}' | sha256sum -c --quiet -"
        )
    }
}

/// All that the machine has to have, in the order in which it comes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Needs(Vec<Need>);

impl Needs {
    /// What `table` asks for and what every machine has. `login` sets it up, where that is known, `starts` is the text of the
    /// table's script where it names one, and `run_key` the public key that hands in runs.
    pub fn of(
        table: &ServerTable,
        login: Option<&Login>,
        starts: Option<&str>,
        run_key: &str,
    ) -> Result<Needs, QuoteError> {
        let mut needs = vec![Need::packages(
            "the packages of every run",
            PACKAGES.map(Cow::Borrowed).into(),
        )];
        for source in &table.source {
            needs.push(source.try_into()?);
        }
        if !table.packages.is_empty() {
            let named = table.packages.iter().map(|name| name.to_string().into());
            needs.push(Need::packages("the company's packages", named.collect()));
        }
        needs.extend(Needs::system()?);
        needs.push(Needs::rustup()?);
        for toolchain in &table.toolchain {
            needs.push(toolchain.try_into()?);
        }
        needs.extend(table.tool.iter().map(Need::from));
        for own in &table.need {
            needs.push(own.try_into()?);
        }
        if let Some(starts) = starts {
            needs.push(Need::file(
                "the program that starts a repository's command",
                "/usr/local/bin/build-repositories",
                "0755",
                starts,
                "",
            )?);
        }
        needs.extend(Needs::doors(login, run_key)?);
        Ok(Needs(needs))
    }

    /// What brings the Rust toolchains, and with them the program of `co`, which is built there.
    fn rustup() -> Result<Need, QuoteError> {
        let file = "rustup-init";
        let url = format!(
            "https://static.rust-lang.org/rustup/archive/{RUSTUP}/x86_64-unknown-linux-gnu/{file}"
        );
        let fetch = Fetch {
            url: &url,
            sum: RUSTUP_SUM,
            to: file,
        };
        Ok(Need::new(
            "rustup",
            Need::as_dev(&format!(
                "version=$(.cargo/bin/rustup --version | cut -d' ' -f2)\nprintf '%s\\n' {RUSTUP_FROM} \"$version\" | sort -VC"
            ))?,
            Need::as_dev(&format!(
                "cd \"$(mktemp -d)\"\n{}\nchmod 0755 {file}\n\
                 ./{file} -y --no-modify-path --profile minimal --default-toolchain none",
                fetch.lines()
            ))?,
        ))
    }

    /// The user of all runs, its limits, the firewall and the updates.
    fn system() -> Result<[Need; 5], QuoteError> {
        let user = Need::new(
            "the user of all runs",
            format!(
                "id dev\n{}\n[ -e /var/lib/systemd/linger/dev ]",
                Need::as_dev(
                    "[ -d work ] && [ -d checkout ] && [ -d answers ] && [ -d programs ] && git config --global user.email"
                )?
            ),
            format!(
                "id dev || useradd --create-home --shell /bin/bash dev\n{}\nloginctl enable-linger dev",
                Need::as_dev(
                    "mkdir -p work checkout answers programs\ngit config --global user.name Build\n\
                     git config --global user.email build@localhost"
                )?
            ),
        );
        let fences = "/etc/sysctl.d/60-build-runs.conf";
        let restricted = "/proc/sys/kernel/apparmor_restrict_unprivileged_userns";
        Ok([
            user,
            Need::file(
                "fences without root",
                fences,
                "0644",
                FENCES,
                &format!("[ ! -e {restricted} ] || sysctl -q -p {fences}"),
            )?
            .and(&format!(
                "[ ! -e {restricted} ] || [ \"$(cat {restricted})\" = 0 ]"
            )),
            Need::file(
                "the memory that runs leave free",
                "\"/etc/systemd/system/user-$(id -u dev).slice.d/memory.conf\"",
                "0644",
                MEMORY,
                "systemctl daemon-reload",
            )?,
            Need::file(
                "the firewall",
                "/etc/nftables.conf",
                "0644",
                FIREWALL,
                // A restart flushes the old rules before it reads the new ones; a reload that fails keeps them.
                "nft -c -f /etc/nftables.conf\nsystemctl enable -q nftables\nsystemctl reload-or-restart nftables",
            )?
            .and_root("systemctl is-active nftables\nnft list table inet build"),
            Need::file(
                "updates by themselves",
                "/etc/apt/apt.conf.d/60-build-server",
                "0644",
                UPDATES,
                "",
            )?,
        ])
    }

    /// Who gets in: whoever sets the machine up, and who hands in runs.
    fn doors(login: Option<&Login>, run_key: &str) -> Result<[Need; 2], QuoteError> {
        let sign_in = "sign-in by key alone";
        let sshd = |login: &Login| {
            let root = match login.user.as_str() {
                "root" => "prohibit-password",
                _ => "no",
            };
            let sshd = include_str!("sshd.conf")
                .replace("{user}", &login.user)
                .replace("{root}", root);
            Need::file(
                sign_in,
                "/etc/ssh/sshd_config.d/00-build-dev.conf",
                "0644",
                &sshd,
                // A file that sshd does not read would shut everybody out. Its check wants the folder that the service makes.
                "mkdir -p /run/sshd\nsshd -t\nsystemctl reload ssh || systemctl try-restart ssh",
            )
        };
        // Whom it lets in beside the runs is known once somebody set it up from here.
        let unknown = Need {
            root_asks: true,
            ..Need::new(sign_in, "false", "false")
        };
        Ok([
            Need::file(
                "the key that hands in runs",
                "/etc/ssh/run.pub",
                "0644",
                run_key,
                "",
            )?,
            login.map_or(Ok(unknown), sshd)?,
        ])
    }

    /// Each of them, in its order.
    pub fn each(&self) -> &[Need] {
        &self.0
    }
}
