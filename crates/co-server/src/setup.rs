//! The calls to the machine: what it lacks, and what brings it.

use std::{
    path::PathBuf,
    time::Duration,
};

use co_core::{
    AsSeen as _,
    Command,
    CommandRunner,
    Done,
    Refuses,
    RunError,
};
use shlex::QuoteError;

use crate::{
    folder::{
        FolderError,
        HOST,
        ServerFolder,
    },
    host::{
        HostKey,
        Login,
        RUNS,
    },
    needs::{
        Need,
        Needs,
    },
};

/// How long the machine may take to show its key.
const SHOWS: Duration = Duration::from_secs(30);
/// How long all questions together may take.
const ASKS: Duration = Duration::from_secs(120);
/// How long one thing may take to come: a prover is compiled there.
const BRINGS: Duration = Duration::from_secs(30 * 60);
/// The last line of the questions' answer: without it the call broke off.
const ASKED: &str = "asked";

/// The machine, as whoever sets it up reaches it.
pub struct Setup<'a> {
    /// What runs `ssh`.
    pub runner: &'a dyn CommandRunner,
    /// What this computer keeps of it.
    pub folder: &'a ServerFolder,
    /// The key that signs in to set it up; without it ssh takes the account's own.
    pub setup_key: Option<PathBuf>,
    /// Who signs in, and where.
    pub login: Login,
}

/// What the machine said to the questions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Answer<'n> {
    /// What it lacks.
    pub lacks: Vec<&'n Need>,
    /// What nobody could ask, since root alone can.
    pub unasked: Vec<&'n Need>,
}

/// Why the machine is not set up.
#[derive(Debug, thiserror::Error)]
pub enum SetupError {
    /// A call failed.
    #[error(transparent)]
    Run(#[from] RunError),
    /// The folder does not serve.
    #[error(transparent)]
    Folder(#[from] FolderError),
    /// A word that no shell takes.
    #[error("the table holds a word that no shell takes: {0}")]
    Quote(#[from] QuoteError),
    /// It shows no ED25519 key.
    #[error("{0} shows no ED25519 host key: is it on, and does port 22 answer?")]
    Keyless(Login),
    /// The answer broke off.
    #[error("the machine did not answer every question")]
    Cut,
    /// A thing that did not come.
    #[error("{name} did not come:\n{said}")]
    Lacks {
        /// What it is.
        name: String,
        /// The last lines of what the machine said.
        said: String,
    },
}

impl Refuses for SetupError {}

impl Setup<'_> {
    /// The key that the machine shows now, whoever answers there.
    pub fn shown(&self) -> Result<HostKey, SetupError> {
        let address = self.login.address.to_string();
        let words = ["ssh-keyscan", "-T", "10", "-t", "ed25519", &address];
        let command = Command::new(words.map(str::to_owned), SHOWS);
        let shown = self.runner.run(&command)?;
        String::from_utf8_lossy(&shown.stdout)
            .lines()
            .find_map(|line| line.parse().ok())
            .ok_or_else(|| SetupError::Keyless(self.login.clone()))
    }

    /// The public key that hands in runs, by its private one; none before that was made.
    pub fn known_run_key(&self) -> Result<Option<String>, SetupError> {
        let path = self.folder.run_key();
        if !path.is_file() {
            return Ok(None);
        }
        let path = path.display().to_string();
        let words = ["ssh-keygen", "-y", "-f", &path];
        let command = Command::new(words.map(str::to_owned), SHOWS);
        let shown = self.runner.run(&command)?.checked()?;
        Ok(Some(String::from_utf8_lossy(&shown.stdout).into_owned()))
    }

    /// The public key that hands in runs, made where the folder has none.
    pub fn run_key(&self) -> Result<String, SetupError> {
        if let Some(key) = self.known_run_key()? {
            return Ok(key);
        }
        let path = self.folder.run_key().display().to_string();
        let words = [
            "ssh-keygen",
            "-q",
            "-t",
            "ed25519",
            "-N",
            "",
            "-C",
            "build-run",
            "-f",
            &path,
        ];
        let command = Command::new(words.map(str::to_owned), SHOWS);
        self.runner.run(&command)?.checked()?;
        Ok(self.known_run_key()?.unwrap_or_default())
    }

    /// Which of `needs` the machine lacks. One call asks for all: as whoever sets it up, or as the user of the runs, who can't
    /// ask for each.
    pub fn answers<'n>(&self, needs: &'n Needs) -> Result<Answer<'n>, SetupError> {
        let dev = self.login.is_of_runs();
        let mut script = String::new();
        for (at, need) in needs.each().iter().enumerate() {
            if dev && need.root_asks {
                continue;
            }
            let asks = shlex::try_quote(&need.stands)?;
            script.push_str(&format!(
                "bash -euo pipefail -c {asks} > /dev/null 2>&1 < /dev/null || echo 'lacks {at}'\n"
            ));
        }
        script.push_str(&format!("echo {ASKED}\n"));
        let answer = self.hears(script, ASKS)?.checked()?;
        let answer = String::from_utf8_lossy(&answer.stdout).into_owned();
        if answer.lines().last() != Some(ASKED) {
            return Err(SetupError::Cut);
        }
        let lacking = answer
            .lines()
            .filter_map(|line| line.strip_prefix("lacks ")?.parse::<usize>().ok());
        let each = needs.each();
        Ok(Answer {
            lacks: lacking.filter_map(|at| each.get(at)).collect(),
            unasked: each.iter().filter(|need| dev && need.root_asks).collect(),
        })
    }

    /// Brings `need` to the machine, which then has it.
    pub fn bring(&self, need: &Need) -> Result<(), SetupError> {
        let brings = shlex::try_quote(&need.brings)?;
        let stands = shlex::try_quote(&need.stands)?;
        let script = format!(
            "exec 2>&1 < /dev/null\nbash -euo pipefail -c {brings} || exit\nbash -euo pipefail -c {stands}\n"
        );
        let done = self.hears(script, BRINGS)?;
        if done.succeeded() {
            return Ok(());
        }
        let said = String::from_utf8_lossy(&done.stdout);
        let own = done.said();
        let said = said.lines().chain(own.lines()).collect::<Vec<_>>();
        let last = said.len().saturating_sub(20);
        Err(SetupError::Lacks {
            name: need.name.clone(),
            said: said[last..].join("\n"),
        })
    }

    /// What the machine answers to `script`, without what would steer a terminal: a run can put words of its own there.
    fn hears(&self, script: String, deadline: Duration) -> Result<Done, SetupError> {
        let done = self.runner.run(&self.call(script, deadline))?;
        let plain = |said: &[u8]| String::from_utf8_lossy(said).shown().into_bytes();
        Ok(Done {
            stdout: plain(&done.stdout),
            stderr: plain(&done.stderr),
            ..done
        })
    }

    /// The call that has root's shell there run `script`.
    fn call(&self, script: String, deadline: Duration) -> Command<'static> {
        let known = self.folder.known_hosts();
        let mut words = [
            "ssh",
            "-F",
            "none",
            "-T",
            "-a",
            "-x",
            "-o",
            "BatchMode=yes",
            "-o",
            "ConnectTimeout=10",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "HostKeyAlgorithms=ssh-ed25519",
            "-o",
            "ClearAllForwardings=yes",
            "-o",
            "ServerAliveInterval=30",
        ]
        .map(str::to_owned)
        .to_vec();
        words.extend([
            "-o".to_owned(),
            format!("HostKeyAlias={HOST}"),
            "-o".to_owned(),
            format!("UserKnownHostsFile=\"{}\"", known.display()),
        ]);
        let key = match self.login.is_of_runs() {
            true => Some(self.folder.run_key()),
            false => self.setup_key.clone(),
        };
        if let Some(key) = key {
            words.extend(["-o", "IdentitiesOnly=yes"].map(str::to_owned));
            words.extend(["-i".to_owned(), key.display().to_string()]);
        }
        let shell = match self.login.user.as_str() {
            "root" | RUNS => "bash -c",
            _ => "sudo -n bash -c",
        };
        words.push(self.login.to_string());
        // The whole script is read before its first line runs: a call that breaks off runs no half of it.
        words.push(format!("{shell} 'script=$(cat); eval \"$script\"'"));
        Command::new(words, deadline).input(script)
    }
}
