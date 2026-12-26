//! The company's own programs that do an act: each gets the act on its standard input and may answer where to look.

use std::{
    env,
    fs,
    io,
    os::{
        fd::BorrowedFd,
        unix::fs::{
            MetadataExt,
            PermissionsExt,
        },
    },
    path::{
        Path,
        PathBuf,
    },
    time::Duration,
};

use co_core::{
    Approvals,
    Command,
    CommandRunner,
    Env,
    OneLine as _,
    ProgramFile,
    Repo,
    RunError,
    System,
};
use rustix::process::geteuid;
use serde::{
    Deserialize,
    Serialize,
};

use crate::act::{
    Act,
    ActError,
    Ended,
};

/// How long a program has before it is ended with all it started.
const DEADLINE: Duration = Duration::from_secs(120);
/// How many bytes of its answer, and as many of its error, are read.
const LONGEST: u64 = 16_384;
/// How many characters of its error are told.
const TOLD: usize = 300;
/// The shape of what it gets and answers.
const VERSION: u32 = 1;
/// Where it finds other programs, whoever starts it.
const PATH: [&str; 6] = [
    "/opt/homebrew/bin",
    "/usr/local/bin",
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
];
/// Its locale.
const LANG: &str = "en_US.UTF-8";
/// The permissions by which others than its account write a file.
const OTHERS_WRITE: u32 = 0o022;
/// The permissions by which a file is run.
const RUN: u32 = 0o111;

/// What a program reads.
#[derive(Serialize)]
struct Asked<'a> {
    v: u32,
    act: &'a Act,
}

/// What a program answers. It says where to look, never that the act is done.
#[derive(Deserialize)]
struct Answer {
    v: u32,
    link: Option<String>,
}

impl Answer {
    /// Its link, where it leads into `repo` on GitHub.
    fn link(self, repo: &Repo) -> Option<String> {
        let within = |link: &String| {
            link.strip_prefix(&format!("https://github.com/{repo}/"))
                .is_some_and(|rest| {
                    !rest.contains("..")
                        && rest
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"/-_.#".contains(&b))
                })
        };
        self.link.filter(within)
    }
}

/// A program that may be run.
pub trait Runnable {
    /// Where it stands in `folder`, once it is a program that nobody but this account can have written: a plain file,
    /// no link, in a folder of the same kind.
    fn ready(&self, folder: &Path) -> Result<PathBuf, ActError>;
}

impl Runnable for ProgramFile {
    fn ready(&self, folder: &Path) -> Result<PathBuf, ActError> {
        let program = self.within(folder);
        let refused = |why: String| ActError::Program {
            file: program.clone(),
            why,
        };
        let ours = |path: &Path| -> io::Result<Result<fs::Metadata, &'static str>> {
            let found = fs::symlink_metadata(path)?;
            Ok(match found {
                _ if found.uid() != geteuid().as_raw() => {
                    Err("belongs to another account")
                }
                _ if found.permissions().mode() & OTHERS_WRITE != 0 => {
                    Err("can be written by other accounts")
                }
                found => Ok(found),
            })
        };
        let read = |path: &Path| ours(path).map_err(|e| refused(e.to_string()));
        let found = read(folder)?.map_err(|why| refused(format!("its folder {why}")))?;
        if !found.is_dir() {
            return Err(refused("its folder is a link or no folder".into()));
        }
        let found = read(&program)?.map_err(|why| refused(format!("it {why}")))?;
        match found {
            _ if !found.is_file() => Err(refused("it is no plain file".into())),
            _ if found.permissions().mode() & RUN == 0 => {
                Err(refused("it is not marked as a program".into()))
            }
            _ => Ok(program),
        }
    }
}

/// The company's own programs.
#[derive(Clone, Debug)]
pub struct Programs {
    /// Their folder.
    pub folder: PathBuf,
    /// The home of the account they run in.
    pub home: PathBuf,
    /// Knows a credential in what one prints.
    pub approvals: Approvals,
}

impl Programs {
    /// Runs `file` on `act` with `lock` held until it has ended.
    pub(crate) fn run(
        &self,
        file: &ProgramFile,
        act: &Act,
        lock: BorrowedFd<'_>,
    ) -> Ended {
        let (program, input) = match (
            file.ready(&self.folder),
            serde_json::to_vec(&Asked { v: VERSION, act }),
        ) {
            (Ok(program), Ok(input)) => (program, input),
            (Err(e), _) => return Ended::Refused(e.to_string()),
            (_, Err(e)) => return Ended::Refused(e.to_string()),
        };
        let command = Command::new([program.to_string_lossy().into_owned()], DEADLINE)
            .cwd(&self.home)
            .env(self.env())
            .input(input)
            .guest(LONGEST)
            .hold(lock);
        let done = match System::default()
            .run(&command)
            .and_then(co_core::Done::checked)
        {
            Ok(done) => done,
            Err(e @ RunError::Spawn { .. }) => return Ended::Refused(e.to_string()),
            Err(RunError::Failed { stderr, .. }) => {
                return Ended::Open(format!(
                    "{} failed: {}",
                    program.display(),
                    self.told(&stderr)
                ));
            }
            Err(e) => return Ended::Open(e.to_string()),
        };
        match serde_json::from_slice::<Answer>(&done.stdout) {
            // Its answer alone makes nothing done, and GitHub may show the act later than the program ends.
            Ok(answer) if answer.v == VERSION => {
                let link = answer
                    .link(act.repo())
                    .map(|link| format!(" and names {link}"));
                Ended::Open(format!(
                    "{} ended well{}, and GitHub doesn't show it yet",
                    program.display(),
                    link.unwrap_or_default()
                ))
            }
            _ => Ended::Open(format!("{} gave no answer that reads", program.display())),
        }
    }

    /// All a program gets of an environment: none of it comes from whoever starts it.
    fn env(&self) -> Env {
        let path = env::join_paths(PATH).unwrap_or_default();
        Env([
            ("PATH".into(), path),
            ("HOME".into(), self.home.clone().into_os_string()),
            ("LANG".into(), LANG.into()),
        ]
        .into())
    }

    /// `text` as one short line, or that it held a credential.
    pub(crate) fn told(&self, text: &str) -> String {
        if self.approvals.secret(text).is_some() {
            return "what it says holds a credential".into();
        }
        let line = text.one_line();
        line.chars()
            .filter(|c| !c.is_control())
            .take(TOLD)
            .collect()
    }
}
