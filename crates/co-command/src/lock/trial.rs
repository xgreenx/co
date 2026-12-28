//! A try of a lock's table: the usual commands run under it from a folder of their own, and each that ends otherwise than
//! it should is named. The lock that is laid stays as it is.

use std::{
    fmt,
    fs,
    io,
    path::Path,
    thread,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Env,
    Home,
    RunError,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use super::{
    Lock,
    LockFolder,
};

/// `lock-usual.toml`: the commands that a lock is tried with.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Usuals {
    /// Each of them.
    #[serde(default)]
    pub command: Vec<Usual>,
}

/// One usual command, and how it ends under a good lock.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Usual {
    /// The line, as `sh` reads it. It runs in an empty folder.
    pub line: String,
    /// Who runs it.
    #[serde(default = "By::all")]
    pub by: Vec<By>,
    /// Whether the lock has to stop it.
    #[serde(default)]
    pub refused: bool,
}

/// Whose commands a line is tried as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum By {
    /// One the whole lock holds.
    Member,
    /// One the lock leaves out, under the lock that closes reading alone where the table has it.
    Lead,
}

impl By {
    fn all() -> Vec<By> {
        vec![By::Member, By::Lead]
    }

    /// The name of its session on the lists of the tried lock.
    fn session(self) -> &'static str {
        match self {
            By::Member => "member",
            By::Lead => "lead",
        }
    }
}

impl fmt::Display for By {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.session())
    }
}

/// A usual command that ends otherwise than it should.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Otherwise {
    /// Who ran it.
    pub by: By,
    /// Its line.
    pub line: String,
    /// How it ended.
    pub how: How,
}

/// How a command ended that should have ended otherwise.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum How {
    /// The lock stops it: it goes well without the lock.
    Stopped,
    /// It fails without the lock too, so the try says nothing of it.
    Broken,
    /// It goes well, and the lock has to stop it.
    Open,
    /// It ran past the time a command has.
    Late,
}

impl fmt::Display for Otherwise {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let how = match self.how {
            How::Stopped => "the lock stops it",
            How::Broken => {
                "it fails without the lock too, so this try says nothing of it"
            }
            How::Open => "it goes well, and the lock has to stop it",
            How::Late => "it did not end in time",
        };
        write!(f, "{}: `{}`: {how}", self.by, self.line)
    }
}

/// Why a lock was not tried.
#[derive(Debug, Error)]
pub enum TryError {
    /// The table switches the lock off.
    #[error("its table says `on = false`, so no command would run under it")]
    Off,
    /// There is nothing to try it with.
    #[error("no usual command is named")]
    Nothing,
    /// Its files were not laid.
    #[error("its files were not laid: {0}")]
    Laid(#[from] io::Error),
    /// A command did not start.
    #[error(transparent)]
    Ran(#[from] RunError),
}

/// How long a usual command may run.
const LONGEST: Duration = Duration::from_secs(45);

/// How much of what a command prints is kept; nothing of it is told.
const KEPT: u64 = 4096;

impl Lock {
    /// Runs `usuals` under this lock, in `home` and with `env`, and says which end otherwise than they should. Its files
    /// lie in a folder that goes with the try.
    pub fn tried(
        self,
        home: &Home,
        usuals: &Usuals,
        env: &Env,
        runner: &(impl CommandRunner + Sync),
    ) -> Result<Vec<Otherwise>, TryError> {
        if !self.on {
            return Err(TryError::Off);
        }
        if usuals.command.is_empty() {
            return Err(TryError::Nothing);
        }
        let own = tempfile::tempdir()?;
        let own_path = own.path().canonicalize()?;
        let work = own_path.join("work");
        fs::create_dir(&work)?;
        let folder = LockFolder {
            folder: own_path.join("lock"),
            ..LockFolder::of(home)?
        };
        let has_readers = self.readers.is_some();
        let (standing, _) = self.standing(folder.home())?;
        folder.lay(&standing)?;
        folder.sessions([By::Member.session()])?;
        if has_readers {
            folder.readers([By::Lead.session()])?;
        }
        let round = Round {
            folder: &folder,
            work: &work,
            env,
            runner,
        };
        let ended: Vec<Result<Option<Otherwise>, RunError>> = thread::scope(|scope| {
            let tries = usuals.command.iter().flat_map(|usual| {
                usual.by.iter().map(|by| {
                    let round = &round;
                    scope.spawn(move || round.look(usual, *by))
                })
            });
            let tries: Vec<_> = tries.collect();
            tries
                .into_iter()
                .map(|one| one.join().expect("a try does not panic"))
                .collect()
        });
        let ended = ended.into_iter().collect::<Result<Vec<_>, _>>()?;
        Ok(ended.into_iter().flatten().collect())
    }
}

/// One try of a laid folder's lock.
struct Round<'r, R> {
    folder: &'r LockFolder,
    work: &'r Path,
    env: &'r Env,
    runner: &'r R,
}

impl<R: CommandRunner> Round<'_, R> {
    /// How `usual` ends for `by`, where it ends otherwise than it should.
    fn look(&self, usual: &Usual, by: By) -> Result<Option<Otherwise>, RunError> {
        let script = self.folder.script().display().to_string();
        let how = match (
            self.goes_well(vec![script, usual.line.clone()], by)?,
            usual.refused,
        ) {
            (Some(true), false) | (Some(false), true) => None,
            (Some(true), true) => Some(How::Open),
            (Some(false), false) => {
                let plain = ["/bin/sh", "-c", &usual.line].map(str::to_owned);
                Some(match self.goes_well(plain.into(), by)? {
                    Some(true) => How::Stopped,
                    Some(false) | None => How::Broken,
                })
            }
            (None, _) => Some(How::Late),
        };
        Ok(how.map(|how| Otherwise {
            by,
            line: usual.line.clone(),
            how,
        }))
    }

    /// Whether `argv` goes well for `by`; none where it was still running at the end of its time.
    fn goes_well(&self, argv: Vec<String>, by: By) -> Result<Option<bool>, RunError> {
        let mut env = self.env.clone();
        env.0.remove("CLAUDE_CODE_SESSION_ID".as_ref());
        env.0
            .insert("CLAUDE_CODE_HOST_SESSION_ID".into(), by.session().into());
        let line = Command::new(argv, LONGEST)
            .cwd(self.work)
            .env(env)
            .guest(KEPT);
        match self.runner.run(&line) {
            Ok(done) => Ok(Some(done.succeeded())),
            Err(RunError::Timeout { .. }) => Ok(None),
            Err(error) => Err(error),
        }
    }
}
