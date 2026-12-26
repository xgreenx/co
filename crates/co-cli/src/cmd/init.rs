//! `co init`: makes a company of an empty folder below the home folder. It makes the git repository, writes the sample's
//! tables that this program carries into `build/`, its settings beside a copy of this program in `bin/`, the owner taken
//! from git's own name, and commits.

use std::{
    env,
    fs,
    io::{
        self,
        Write as _,
    },
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    time::Duration,
};

use clap::Args;
use co_core::{
    Command,
    CommandRunner as _,
    Env,
    Home,
    RunError,
    System,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;
use toml::{
    de::Error as ReadError,
    ser::Error as WriteError,
};

include!(concat!(env!("OUT_DIR"), "/sample.rs"));

/// The settings of the sample, which a company keeps beside its program and not among its tables.
const SAMPLE_SETTINGS: &str = "company.toml";
/// The folder of a company's tables.
const TABLES: &str = "build";
/// The folder of a company's program and its settings.
const PROGRAM: &str = "bin";
/// What git leaves out of the company's repository: the program and its settings are this computer's.
const IGNORED: &str = "/bin/\n";
/// How long one git of `co init` may run.
const GIT: Duration = Duration::from_secs(30);

/// `co init`.
#[derive(Debug, Args)]
pub struct InitArgs {}

/// Why `co init` made no company.
#[derive(Debug, Error)]
pub enum InitError {
    /// The current folder, the home folder or this program can't be named.
    #[error("{what} is unknown: {source}")]
    Unknown {
        /// What.
        what: &'static str,
        /// Why.
        source: io::Error,
    },
    /// The folder is not below the home folder, where the settings name the company's folders.
    #[error("{} is not below the home folder {}: make the company's folder there", .folder.display(), .home.display())]
    OutsideHome {
        /// The folder.
        folder: PathBuf,
        /// The home folder.
        home: PathBuf,
    },
    /// The folder holds files already.
    #[error("{} is not empty: run `co init` in an empty folder", .0.display())]
    NotEmpty(PathBuf),
    /// git names no value for a setting the company needs.
    #[error(
        "git names no {key}: `git config --global {key} \"<{what}>\"`, then `co init` again"
    )]
    NoGitSetting {
        /// The key.
        key: &'static str,
        /// What it holds.
        what: &'static str,
    },
    /// git did not run, or refused.
    #[error("`git {args}` failed: {source}")]
    Git {
        /// Its arguments.
        args: String,
        /// Why.
        source: RunError,
    },
    /// A file could not be written.
    #[error("{} can't be written: {source}", .file.display())]
    Write {
        /// The file.
        file: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The sample's settings that this program carries do not read.
    #[error("the sample's settings do not read: {0}")]
    Sample(#[from] ReadError),
    /// The settings can't be written as TOML.
    #[error("the settings can't be written: {0}")]
    Settings(#[from] WriteError),
}

/// The settings that `co init` writes: what a company without GitHub's App, launchd or a board needs.
#[derive(Serialize)]
struct NewSettings {
    company: NewCompany,
    owner: NewOwner,
    folders: NewFolders,
    claude: NewClaude,
    alerts: NewAlerts,
    usage: NewUsage,
}

#[derive(Serialize)]
struct NewCompany {
    /// The repository of co's own code, as the sample names it.
    program: String,
}

#[derive(Serialize)]
struct NewOwner {
    name: String,
    login: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    email: Option<String>,
}

#[derive(Serialize)]
struct NewFolders {
    checkout: String,
    work: String,
}

#[derive(Serialize)]
struct NewClaude {
    program: String,
}

#[derive(Serialize)]
struct NewAlerts {
    daily: String,
}

#[derive(Serialize)]
struct NewUsage {
    history_task: String,
}

/// The one part of the sample's settings that a new company takes over.
#[derive(Deserialize)]
struct SampleProgram {
    company: SampleCompany,
}

#[derive(Deserialize)]
struct SampleCompany {
    program: String,
}

/// The company's folder and git in it.
struct Folder(PathBuf);

impl Folder {
    /// What `git args` printed in the folder, once it exited 0.
    fn git(&self, args: &[&str]) -> Result<String, InitError> {
        let command = Command::git(args, GIT)
            .cwd(&self.0)
            .env(Env::current().real().for_repo());
        let done = System::default()
            .run(&command)
            .and_then(|done| done.checked())
            .map_err(|source| InitError::Git {
                args: args.join(" "),
                source,
            })?;
        Ok(String::from_utf8_lossy(&done.stdout).trim().to_owned())
    }

    /// The value of git's setting `key`; none where git names none.
    fn told(&self, key: &str) -> Result<Option<String>, InitError> {
        match self.git(&["config", key]) {
            Ok(value) => Ok(Some(value).filter(|value| !value.is_empty())),
            // `git config` exits 1 where the key has no value.
            Err(InitError::Git {
                source: RunError::Failed { code: Some(1), .. },
                ..
            }) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// The value of git's setting `key`, which the company needs.
    fn needed(&self, key: &'static str, what: &'static str) -> Result<String, InitError> {
        self.told(key)?.ok_or(InitError::NoGitSetting { key, what })
    }

    /// Writes `text` at `path` below the folder.
    fn write(&self, path: &Path, text: &[u8]) -> Result<(), InitError> {
        let file = self.0.join(path);
        let written = file
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&file, text));
        written.map_err(|source| InitError::Write { file, source })
    }
}

impl InitArgs {
    /// Makes the company, and says what comes next; 1 with `co: <why>` where it made none.
    pub fn run(&self) -> ExitCode {
        // Standard output or error may be closed; the exit code still tells.
        match InitArgs::make() {
            Ok(said) => {
                writeln!(io::stdout(), "{said}").ok();
                ExitCode::SUCCESS
            }
            Err(e) => {
                writeln!(io::stderr(), "co: {e}").ok();
                ExitCode::FAILURE
            }
        }
    }

    /// Makes the company in the current folder: what it says once it is made.
    fn make() -> Result<String, InitError> {
        let unknown = |what| move |source| InitError::Unknown { what, source };
        let folder = env::current_dir()
            .and_then(fs::canonicalize)
            .map_err(unknown("the current folder"))?;
        let home = Home::of_env()
            .and_then(|home| fs::canonicalize(home.path()))
            .map_err(unknown("the home folder"))?;
        let checkout = match folder.strip_prefix(&home) {
            Ok(checkout) if !checkout.as_os_str().is_empty() => {
                checkout.to_string_lossy().into_owned()
            }
            _ => return Err(InitError::OutsideHome { folder, home }),
        };
        let empty = fs::read_dir(&folder)
            .map_err(unknown("the current folder"))?
            .next()
            .is_none();
        if !empty {
            return Err(InitError::NotEmpty(folder));
        }
        let company = Folder(folder);
        let name = company.needed("user.name", "your name")?;
        // co takes a comment by this login for the owner's: it is never guessed.
        let login = company.needed("github.user", "your GitHub login")?;
        let email = company.told("user.email")?;
        // The first task's repository: the company's own, under the owner's login, by the folder's name.
        let folder_name = checkout.rsplit('/').next().unwrap_or(&checkout);
        let repository = format!("{login}/{folder_name}");
        let program = env::current_exe().map_err(unknown("this program"))?;
        company.git(&["init", "--quiet", "--initial-branch=main"])?;
        let mut program_repository = None;
        for (path, text) in SAMPLE {
            match *path {
                SAMPLE_SETTINGS => {
                    let sample: SampleProgram = toml::from_str(text)?;
                    program_repository = Some(sample.company.program);
                }
                path => company.write(&Path::new(TABLES).join(path), text.as_bytes())?,
            }
        }
        let settings = NewSettings {
            company: NewCompany {
                program: program_repository.unwrap_or_default(),
            },
            owner: NewOwner { name, login, email },
            folders: NewFolders {
                work: format!("{checkout}-work"),
                checkout,
            },
            claude: NewClaude {
                program: "claude".to_owned(),
            },
            alerts: NewAlerts {
                daily: "Daily alerts".to_owned(),
            },
            usage: NewUsage {
                history_task: "T-0001".to_owned(),
            },
        };
        let bin = Path::new(PROGRAM);
        company.write(&bin.join("co.toml"), toml::to_string(&settings)?.as_bytes())?;
        let copy = company.0.join(bin).join("co");
        fs::copy(&program, &copy)
            .map_err(|source| InitError::Write { file: copy, source })?;
        company.write(Path::new(".gitignore"), IGNORED.as_bytes())?;
        company.git(&["add", "--all"])?;
        company.git(&["commit", "--quiet", "--message", "A company of its own"])?;
        Ok(format!(
            "A company stands in {}: its tables in build/, its program and settings in bin/.\n\
             Next, in this folder: `bin/co daemon` in a terminal of its own, then its first task:\n\
             bin/co task new \"<title>\" --repo {repository} --goal \"<what it is for>\"",
            company.0.display()
        ))
    }
}
