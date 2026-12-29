//! What git reaches by ssh: the hosts of the company's own projects, whose checkouts have an ssh address as their
//! `origin`. git starts the check here in place of ssh, with the host and the remote command as it will use them, and the
//! check starts ssh.

use std::{
    ffi::{
        OsStr,
        OsString,
    },
    fmt,
    io,
    os::unix::process::CommandExt as _,
    path::{
        Path,
        PathBuf,
    },
    process,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner as _,
    Done,
    Env,
    Refuses,
    RunError,
    System,
};
use thiserror::Error;

/// The transports of a git that may reach a host by ssh, as `GIT_ALLOW_PROTOCOL` takes them.
pub(crate) const TRANSPORTS: &str = "https:file:ssh";
/// The variable whose command git starts in place of ssh. It wins over `core.sshCommand`.
const COMMAND: &str = "GIT_SSH_COMMAND";
/// The variable that says how that command takes its words. Without it git tries the command first, and a setting of the
/// clone's can change the words.
const VARIANT: (&str, &str) = ("GIT_SSH_VARIANT", "ssh");
/// Where the person's own [`COMMAND`] waits for the check to start it.
const OWN: &str = "CO_SSH_COMMAND";
/// How the command of the check ends, behind the program.
const CHECK: &str = " git-ssh --";
/// How long git and ssh have to answer a question.
const TIMEOUT: Duration = Duration::from_secs(10);
/// The setting that git has ssh send.
const SENDS: &str = "SendEnv=GIT_PROTOCOL";
/// Has ssh end where it would ask for a passphrase or about an unknown host.
const NO_QUESTION: [&str; 2] = ["-o", "BatchMode=yes"];
/// GitHub's host, which has others below it.
const GITHUB: &str = "github.com";

/// Whether `host` is GitHub's, in any case and with the dot that may end a full name.
fn is_github(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    host.strip_suffix(GITHUB)
        .is_some_and(|before| before.is_empty() || before.ends_with('.'))
}

/// Why git does not reach a host by ssh.
#[derive(Debug, Error)]
pub enum SshError {
    /// The words are none that git gives ssh for a fetch or a push.
    #[error(
        "these are no words of a git that fetches or pushes by ssh, so nothing was started"
    )]
    Words,
    /// No project has its origin there.
    #[error(
        "git reaches by ssh only the host that a project of the company has as its origin, and {0} is none. Nothing was sent."
    )]
    Host(String),
    /// No project pushes there.
    #[error(
        "git pushes by ssh only where a project's own checkout pushes: {allowed}. {to} is another place. Nothing was sent."
    )]
    Push {
        /// Where the push would go.
        to: SshAddress,
        /// Where the projects of that host push.
        allowed: Places,
    },
    /// It is GitHub, which the App signs in to over https.
    #[error("{0} is GitHub, which git reaches over https as the App. Nothing was sent.")]
    GitHub(String),
    /// ssh did not tell which host it would reach.
    #[error("ssh does not say which host {0} is, so nothing was sent")]
    Unnamed(String),
    /// The command to start in place of ssh is the check itself.
    #[error("{OWN} names co itself in place of ssh, so nothing was started")]
    Circle,
    /// git or ssh gave no answer.
    #[error("git's ssh address cannot be checked: {0}")]
    Asked(#[from] RunError),
    /// ssh did not start.
    #[error("ssh: {0}")]
    Start(#[from] io::Error),
}

impl Refuses for SshError {}

/// Where ssh leads: the parts of an address as git hands them to ssh.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SshAddress {
    /// The host, with the user before it where the address names one.
    host: String,
    /// The port; none where the address names none.
    port: Option<String>,
    /// The repository there, without the `.git` at its end.
    path: String,
}

impl SshAddress {
    fn new(host: &str, port: Option<&str>, path: &str) -> SshAddress {
        SshAddress {
            host: host.to_owned(),
            port: port.map(str::to_owned),
            path: path.strip_suffix(".git").unwrap_or(path).to_owned(),
        }
    }

    /// That of a remote, in either form git takes. None for another transport, and for an address with a bracket or an
    /// escaped character.
    pub fn of(remote: &str) -> Option<SshAddress> {
        let (host, port, path) = match remote.split_once("://") {
            Some(("ssh" | "git+ssh" | "ssh+git", rest)) if !rest.contains('%') => {
                let (host, path) = rest.split_at(rest.find('/')?);
                let named = host.rfind('@').map_or(0, |at| at + 1);
                match host[named..].split_once(':') {
                    Some((name, port)) => {
                        let host = &host[..named + name.len()];
                        (host, Some(port).filter(|port| !port.is_empty()), path)
                    }
                    None => (host, None, path),
                }
            }
            Some(_) => return None,
            // `<transport>::<address>` starts a program, and a slash before the colon makes it a folder.
            None => {
                let (host, path) = remote.split_once(':')?;
                if host.contains('/') || path.starts_with(':') {
                    return None;
                }
                (host, None, path)
            }
        };
        if host.is_empty() || host.contains(['[', ']']) {
            return None;
        }
        // git leaves the slash before a home folder out.
        let path = match path.strip_prefix('/') {
            Some(home) if home.starts_with('~') => home,
            _ => path,
        };
        Some(SshAddress::new(host, port, path))
    }

    /// Whether both are on one host, as one user and by one port.
    fn shares_host(&self, other: &SshAddress) -> bool {
        self.host == other.host && self.port == other.port
    }

    /// The host without the user.
    fn name(&self) -> &str {
        self.host
            .rsplit_once('@')
            .map_or(&self.host, |(_, name)| name)
    }

    /// The host as it is told.
    fn told(&self) -> String {
        match &self.port {
            Some(port) => format!("{}, port {port}", self.host),
            None => self.host.clone(),
        }
    }
}

impl fmt::Display for SshAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.port {
            Some(port) => write!(
                f,
                "ssh://{}:{port}/{}",
                self.host,
                self.path.trim_start_matches('/')
            ),
            None => write!(f, "{}:{}", self.host, self.path),
        }
    }
}

/// Addresses, told one behind the other.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Places(Vec<SshAddress>);

impl fmt::Display for Places {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0.as_slice() {
            [] => f.write_str("nowhere on this host"),
            [first, rest @ ..] => {
                write!(f, "{first}")?;
                rest.iter().try_for_each(|place| write!(f, ", {place}"))
            }
        }
    }
}

/// What git has the host do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Service {
    /// It sends: a fetch, a clone, a listing.
    Upload,
    /// It takes: a push.
    Receive,
}

/// The call that git makes of ssh.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Dialed {
    to: SshAddress,
    service: Service,
}

impl Dialed {
    /// The call of `words`; none unless each is one that git gives, and the remote command is one of git's two services with
    /// one quoted path and nothing behind it.
    fn of(words: &[String]) -> Option<Dialed> {
        let mut words = words.iter().map(String::as_str);
        let mut port = None;
        let host = loop {
            match words.next()? {
                "-o" if words.next()? == SENDS => {}
                "-p" => {
                    let given = words.next()?;
                    if given.is_empty() || !given.bytes().all(|c| c.is_ascii_digit()) {
                        return None;
                    }
                    port = Some(given);
                }
                "-4" | "-6" => {}
                word if word.is_empty() || word.starts_with('-') => return None,
                host => break host,
            }
        };
        let remote = words.next()?;
        if words.next().is_some() {
            return None;
        }
        let services = [
            ("git-upload-pack '", Service::Upload),
            ("git-receive-pack '", Service::Receive),
        ];
        let (service, path) = services.into_iter().find_map(|(begin, service)| {
            Some((service, remote.strip_prefix(begin)?.strip_suffix('\'')?))
        })?;
        // A quote inside would end the word.
        (!path.contains('\'')).then(|| Dialed {
            to: SshAddress::new(host, port, path),
            service,
        })
    }
}

/// The ssh addresses that the checkouts of the company's projects have as their `origin`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SshOrigins {
    /// Where they fetch.
    fetch: Vec<SshAddress>,
    /// Where they push.
    push: Vec<SshAddress>,
}

/// Where [`SshOrigins`] are read.
#[derive(Clone, Copy, Debug)]
pub struct Projects<'a> {
    /// The real git.
    pub git: &'a Path,
    /// The environment of the call, whose variables for git are left out: they could name another address.
    pub env: &'a Env,
    /// The checkouts.
    pub checkouts: &'a [PathBuf],
    /// Whether the App signs in to GitHub, so that no ssh leads there.
    pub app: bool,
}

impl Projects<'_> {
    /// The addresses, each as git would use it. A checkout that is not there has none, nor one that git does not read,
    /// which is told.
    pub fn origins(&self) -> SshOrigins {
        let mut env = self.env.clone();
        env.0
            .retain(|name, _| !name.as_encoded_bytes().starts_with(b"GIT_"));
        let git = self.git.to_string_lossy();
        let mut origins = SshOrigins::default();
        for checkout in self.checkouts.iter().filter(|checkout| checkout.is_dir()) {
            let asks = Command::new([&*git, "remote", "-v"].map(str::to_owned), TIMEOUT)
                .cwd(checkout)
                .env(env.clone());
            let told = match System::default().run(&asks).and_then(Done::checked) {
                Ok(told) => told,
                Err(error) => {
                    tracing::warn!(
                        checkout = %checkout.display(),
                        %error,
                        "git does not tell this project's origin, so no ssh leads to it"
                    );
                    continue;
                }
            };
            for line in String::from_utf8_lossy(&told.stdout).lines() {
                let Some(line) = line.strip_prefix("origin\t") else {
                    continue;
                };
                let (address, places) =
                    if let Some((address, _)) = line.rsplit_once(" (fetch)") {
                        (address, &mut origins.fetch)
                    } else if let Some((address, _)) = line.rsplit_once(" (push)") {
                        (address, &mut origins.push)
                    } else {
                        continue;
                    };
                let address = SshAddress::of(address)
                    .filter(|address| !(self.app && is_github(address.name())));
                places.extend(address);
            }
        }
        origins
    }
}

impl SshOrigins {
    /// Whether ssh leads nowhere.
    pub fn is_empty(&self) -> bool {
        self.fetch.is_empty() && self.push.is_empty()
    }

    /// Refuses `dialed` where it leads to no host of these, or pushes to another place than these.
    fn allow(&self, dialed: &Dialed) -> Result<(), SshError> {
        let to = &dialed.to;
        let mut known = self.fetch.iter().chain(&self.push);
        if !known.any(|place| place.shares_host(to)) {
            return Err(SshError::Host(to.told()));
        }
        if dialed.service == Service::Receive && !self.push.contains(to) {
            let there = self.push.iter().filter(|place| place.shares_host(to));
            return Err(SshError::Push {
                to: to.clone(),
                allowed: Places(there.cloned().collect()),
            });
        }
        Ok(())
    }
}

/// The command that git starts in place of ssh: co's own check.
#[derive(Clone, Debug)]
pub struct SshCheck(OsString);

impl SshCheck {
    /// The one of `program`, a path as the shell takes it for one word.
    pub fn by(mut program: OsString) -> SshCheck {
        program.push(CHECK);
        SshCheck(program)
    }

    /// Whether `command` is the check, of this program or another version of it.
    fn is(command: &OsStr) -> bool {
        command.as_encoded_bytes().ends_with(CHECK.as_bytes())
    }

    /// Has a git that runs with `env` start the check. The person's own command waits there for the check, also where a git
    /// started this git with the check already.
    pub(crate) fn stands_in(&self, env: &mut Env) {
        let given = env.0.insert(COMMAND.into(), self.0.clone());
        match given {
            Some(check) if SshCheck::is(&check) => {}
            Some(own) => {
                env.0.insert(OWN.into(), own);
            }
            None => {
                env.0.remove(OsStr::new(OWN));
            }
        }
        let (name, variant) = VARIANT;
        env.0.insert(name.into(), variant.into());
    }
}

/// ssh, or what the person has git start in its place.
struct Ssh<'a> {
    env: &'a Env,
    program: &'static str,
    /// What stands before the words of a call.
    begin: Vec<OsString>,
}

impl<'a> Ssh<'a> {
    /// The one that `env` names.
    fn of(env: &'a Env) -> Result<Ssh<'a>, SshError> {
        let (program, begin) = match env.0.get(OsStr::new(OWN)) {
            Some(own) if SshCheck::is(own) => return Err(SshError::Circle),
            // As git starts it: by the shell, with its words behind it.
            Some(own) => {
                let mut line = own.clone();
                line.push(" \"$@\"");
                ("/bin/sh", vec!["-c".into(), line, own.clone()])
            }
            None => ("ssh", Vec::new()),
        };
        Ok(Ssh {
            env,
            program,
            begin,
        })
    }

    /// The host that it reaches for `to`, as its own settings name it.
    fn host(&self, to: &SshAddress) -> Result<String, SshError> {
        let begin = self.begin.iter().map(|word| word.to_string_lossy());
        let mut argv = vec![self.program.to_owned()];
        argv.extend(begin.map(|word| word.into_owned()));
        argv.push("-G".to_owned());
        if let Some(port) = &to.port {
            argv.extend(["-p".to_owned(), port.clone()]);
        }
        argv.push(to.host.clone());
        let asks = Command::new(argv, TIMEOUT).env(self.env.clone());
        let told = System::default().run(&asks)?;
        let said = String::from_utf8_lossy(&told.stdout);
        let host = said.lines().find_map(|line| line.strip_prefix("hostname "));
        host.filter(|_| told.succeeded())
            .map(|host| host.trim().to_owned())
            .ok_or_else(|| SshError::Unnamed(to.told()))
    }

    /// Starts it with `words` in place of this process; returns only why it could not.
    fn exec(&self, words: &[String]) -> SshError {
        let mut ssh = process::Command::new(self.program);
        ssh.args(&self.begin)
            .args(NO_QUESTION)
            .args(words)
            .env_clear()
            .envs(&self.env.0);
        SshError::Start(ssh.exec())
    }
}

impl Projects<'_> {
    /// Starts ssh with `words`, which git gave, in place of this process. Returns only why it did not: the words lead
    /// elsewhere than to a host of these projects, push elsewhere than they do, or reach GitHub by another name while the
    /// App signs in there.
    pub fn dial(&self, words: &[String]) -> SshError {
        let checked = || {
            let dialed = Dialed::of(words).ok_or(SshError::Words)?;
            self.origins().allow(&dialed)?;
            let ssh = Ssh::of(self.env)?;
            if self.app {
                let host = ssh.host(&dialed.to)?;
                if is_github(&host) {
                    return Err(SshError::GitHub(dialed.to.told()));
                }
            }
            Ok(ssh)
        };
        match checked() {
            Ok(ssh) => ssh.exec(words),
            Err(why) => why,
        }
    }
}
