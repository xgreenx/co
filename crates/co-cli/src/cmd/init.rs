//! `co init`: makes a company of an empty folder below the home folder. It makes the git repository, writes the sample
//! company that this program carries with the owner's name and address, as git knows them, and the company's folders in
//! place of the sample's, lays a copy of this program in `bin/` beside a link to the settings, commits it all with the
//! version that laid it, and opens the first task. Each `--project` names a repository of this computer that the company
//! works on; in a company's folder it joins the settings there.

use std::{
    borrow::Cow,
    env,
    fmt::{
        self,
        Display,
        Formatter,
    },
    fs::{
        self,
        Permissions,
    },
    io::{
        self,
        Write as _,
    },
    os::unix::{
        self,
        fs::PermissionsExt as _,
    },
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    str::FromStr,
    time::Duration,
};

use clap::Args;
use co_core::{
    Command,
    CommandRunner as _,
    Env,
    Home,
    Replace as _,
    RunError,
    System,
    company::{
        Place,
        Settings,
        SettingsError,
    },
};
use thiserror::Error;

use crate::provenance::Provenance;

include!(concat!(env!("OUT_DIR"), "/sample.rs"));

/// The company's settings, in the sample and in the company.
const SETTINGS: &str = "build/company.toml";
/// The company's program, which the sample's `.gitignore` leaves out of git, and the link to its settings beside it.
const PROGRAM: &str = "bin/co-current";
/// The launcher of the company's program.
const LAUNCHER: &str = "bin/co";
/// The first task's title, and what it is for.
const FIRST: [&str; 2] = [
    "The first change",
    "A reviewed change is on the main branch.",
];
/// The same settings, as the program's link names them.
const LINKED: &str = "../build/company.toml";
/// The line that keeps the sample's settings from serving; the lines above it speak of the placeholders.
const SAMPLE_LINE: &str = "sample = true\n";
/// The sample's repository on GitHub, with the words on it: a new company stands on this computer alone.
const ON_GITHUB: &str = "# The repository that holds this file and the company's records.\nrepository = \"your-login/your-company\"\n";
/// The sample's words on its owner, with a login at GitHub, and what a new company has there: no login, so nothing on
/// GitHub is the owner's word.
const OWNER: [&str; 2] = [
    "# What co calls you, and your GitHub login.\nname = \"Owner\"\nlogin = \"your-login\"\n",
    "# What co calls you. Once the company is on GitHub, `login` below it names your account there.\nname = \"Owner\"\n",
];
/// The sample's account whose repositories the board reads, and what a new company has there: none.
const ACCOUNTS: [&str; 2] = ["accounts = [\"your-login\"]\n", "accounts = []\n"];
/// The sample's address of its owner.
const ADDRESS: &str = "your-login@users.noreply.github.com";
/// The oldest git that a company works with: it makes the tasks' branch and folder in one step.
const OLDEST_GIT: GitVersion = GitVersion(2, 42);
/// How long one git of `co init` may run.
const GIT: Duration = Duration::from_secs(30);
/// How long the company's program may take to open the first task.
const OPENS: Duration = Duration::from_secs(60);

/// `co init`.
#[derive(Debug, Args)]
pub struct InitArgs {
    /// A git repository on this computer that the company works on, once for each: its reviewed changes go into the
    /// branch that it stands on now. In a company's folder it joins the settings there
    #[arg(long = "project", value_name = "folder")]
    pub projects: Vec<PathBuf>,
}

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
    /// The folder is a project of its own: the company's folder is another one.
    #[error(
        "{} holds a project: the company gets a folder of its own. In an empty one: `co init --project {}`",
        .0.display(), quoted(.0)
    )]
    IsProject(PathBuf),
    /// A project's folder can't be found.
    #[error("the project {} is unknown: {source}", .folder.display())]
    NoFolder {
        /// The folder, as named.
        folder: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A project's folder is not below the home folder, where the settings name it.
    #[error("the project {} is not below the home folder {}: move it there", .folder.display(), .home.display())]
    ProjectOutsideHome {
        /// The folder.
        folder: PathBuf,
        /// The home folder.
        home: PathBuf,
    },
    /// A project's folder is no git repository with a commit.
    #[error("the project {} is no git repository with a commit: {source}", .folder.display())]
    NoRepository {
        /// The folder.
        folder: PathBuf,
        /// What git said.
        source: Box<InitError>,
    },
    /// A project's folder lies in a repository and is not its top.
    #[error("the project {} is a folder of the repository {}: name that one", .folder.display(), .top.display())]
    Inside {
        /// The folder.
        folder: PathBuf,
        /// The repository's.
        top: PathBuf,
    },
    /// A project's checkout stands on a commit and on no branch.
    #[error("the project {} stands on no branch: `git switch <its main branch>` there first", .0.display())]
    NoBranch(PathBuf),
    /// The company's folder and a project's lie in one another.
    #[error("{} and the project {} lie in one another: give the company a folder beside it", .company.display(), .project.display())]
    Within {
        /// The company's folder.
        company: PathBuf,
        /// The project's.
        project: PathBuf,
    },
    /// The company's settings can't be read.
    #[error("{} can't be read: {source}", .file.display())]
    Read {
        /// The file.
        file: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The company stands, and its program opened no first task.
    #[error("the company stands in {}, but its first task did not open: {source}\nOnce that is mended, there: {command}", .folder.display())]
    NoTask {
        /// The company's folder.
        folder: PathBuf,
        /// The command that opens it.
        command: String,
        /// Why.
        source: RunError,
    },
    /// git is older than [`OLDEST_GIT`].
    #[error(
        "git {0} is too old, co needs {OLDEST_GIT} or later: `brew install git` on a Mac, https://git-scm.com/downloads elsewhere"
    )]
    OldGit(GitVersion),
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
    /// The sample that this program carries has no settings, or they keep no line that marks them the sample's.
    #[error("the sample this program carries has no settings to fill in")]
    NoSample,
    /// The settings it would write do not read as a company's.
    #[error("the settings it would write do not read: {0}")]
    Unread(#[from] SettingsError),
}

/// A version of git, by the two numbers that tell what it can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct GitVersion(u32, u32);

/// A text is not what `git version` prints.
#[derive(Debug, Error)]
#[error("no version of git")]
pub struct NoGitVersion;

impl FromStr for GitVersion {
    type Err = NoGitVersion;

    /// Reads `git version 2.39.5 (Apple Git-154)`.
    fn from_str(said: &str) -> Result<GitVersion, NoGitVersion> {
        let version = said.strip_prefix("git version ").ok_or(NoGitVersion)?;
        let mut numbers = version.split('.').map(str::parse);
        match (numbers.next(), numbers.next()) {
            (Some(Ok(major)), Some(Ok(minor))) => Ok(GitVersion(major, minor)),
            _ => Err(NoGitVersion),
        }
    }
}

impl Display for GitVersion {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.0, self.1)
    }
}

/// Who and where the new company is, put in place of the sample's placeholders.
struct Owner {
    /// The owner's name, from git's `user.name`.
    name: String,
    /// The owner's address, as git signs their commits.
    email: String,
    /// The company's folder below the home folder.
    checkout: String,
    /// The folder's own name, which names the company.
    folder: String,
}

impl Owner {
    /// `text` of the sample, with the company's `repository`, its folders and the owner's address in place of
    /// the sample's: a path below the home folder is the folder, a quoted one in the settings too.
    fn fill(&self, text: &str, repository: &str) -> String {
        let quoted = |value: String| toml::Value::String(value).to_string();
        text.replace("your-login/your-company", repository)
            .replace(ADDRESS, &self.email)
            .replace("~/your-company", &format!("~/{}", self.checkout))
            .replace("$HOME/your-company", &format!("$HOME/{}", self.checkout))
            // The sandbox's rules put the home folder before it: `(string-append (param "HOME") "/your-company/…")`.
            .replace("\"/your-company/", &format!("\"/{}/", self.checkout))
            .replace(
                "\"your-company-work\"",
                &quoted(format!("{}-work", self.checkout)),
            )
            .replace("\"your-company\"", &quoted(self.checkout.clone()))
            .replace("your-company", &self.folder)
    }

    /// The sample's settings as the company's: the owner's name and address written, and without the words on the
    /// placeholders, the line that keeps them from serving, and the login, the board's account and the repository on
    /// GitHub, which co then names as one on this computer alone.
    fn settings(&self, sample: &str) -> Result<String, InitError> {
        let (_, kept) = sample.split_once(SAMPLE_LINE).ok_or(InitError::NoSample)?;
        let (before, after) = kept.split_once(ON_GITHUB).ok_or(InitError::NoSample)?;
        let kept = format!("{}{after}", before.trim_start_matches('\n'));
        let mut kept = kept;
        for [sample, own] in [OWNER, ACCOUNTS] {
            let (before, after) = kept.split_once(sample).ok_or(InitError::NoSample)?;
            kept = format!("{before}{own}{after}");
        }
        let quoted = |value: &str| toml::Value::String(value.to_owned()).to_string();
        let email = format!("email = \"{ADDRESS}\"");
        let kept = kept.replace(&email, &format!("email = {}", quoted(&self.email)));
        let name = format!("name = {}", quoted(&self.name));
        Ok(self.fill(&kept, "").replace("name = \"Owner\"", &name))
    }
}

/// `path` as a shell takes it for one word.
fn quoted(path: &Path) -> String {
    let path = path.to_string_lossy();
    shlex::try_quote(&path).map_or_else(|_| path.to_string(), Cow::into_owned)
}

/// A project of this computer that the company works on, a `[[repository]]` of its settings.
struct Project {
    folder: PathBuf,
    /// Its name for good, `this.computer/<folder>`.
    repository: String,
    /// Its folder below the home folder.
    checkout: String,
    /// The branch that it stands on.
    main: String,
}

impl Project {
    /// The git repository whose folder is `named`, below `home`.
    fn at(named: &Path, home: &Path) -> Result<Project, InitError> {
        let named = fs::canonicalize(named).map_err(|source| InitError::NoFolder {
            folder: named.to_owned(),
            source,
        })?;
        let inside = Folder(named);
        let none = |source| InitError::NoRepository {
            folder: inside.0.clone(),
            source: Box::new(source),
        };
        let top = inside
            .git(&["rev-parse", "--show-toplevel"])
            .map_err(none)?;
        let top = PathBuf::from(top);
        if top != inside.0 {
            return Err(InitError::Inside {
                folder: inside.0,
                top,
            });
        }
        inside
            .git(&["rev-parse", "--verify", "HEAD^{commit}"])
            .map_err(none)?;
        let main = inside
            .git(&["symbolic-ref", "--quiet", "--short", "HEAD"])
            .map_err(|_| InitError::NoBranch(inside.0.clone()))?;
        let folder = top;
        let checkout = match folder.strip_prefix(home) {
            Ok(checkout) if !checkout.as_os_str().is_empty() => {
                checkout.to_string_lossy().into_owned()
            }
            _ => {
                return Err(InitError::ProjectOutsideHome {
                    folder,
                    home: home.to_owned(),
                });
            }
        };
        let name = folder.file_name().unwrap_or_default().to_string_lossy();
        Ok(Project {
            repository: Place::named(&name),
            folder,
            checkout,
            main,
        })
    }

    /// Its row of the settings.
    fn row(&self) -> String {
        let text = |value: &str| toml::Value::String(value.to_owned()).to_string();
        format!(
            "\n[[repository]]\nname = {}\ncheckout = {}\nmain = {}\n",
            text(&self.repository),
            text(&self.checkout),
            text(&self.main)
        )
    }

    /// `settings` with a row for each of `projects`, once they read as a company's.
    fn join(projects: &[Project], settings: String) -> Result<String, InitError> {
        let rows = projects.iter().map(Project::row);
        let joined = [settings].into_iter().chain(rows).collect::<String>();
        Settings::read(Path::new(SETTINGS), &joined)?;
        Ok(joined)
    }
}

impl Display for Project {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} is {}: its reviewed changes go into `{}`.",
            self.repository,
            self.folder.display(),
            self.main
        )
    }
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

    /// Refuses a git older than [`OLDEST_GIT`]; one that names its version in another way passes.
    fn new_enough(&self) -> Result<(), InitError> {
        match self.git(&["version"])?.parse() {
            Ok(found) if found < OLDEST_GIT => Err(InitError::OldGit(found)),
            Ok(_) | Err(NoGitVersion) => Ok(()),
        }
    }

    /// The value of git's setting `key`, which the company needs.
    fn needed(&self, key: &'static str, what: &'static str) -> Result<String, InitError> {
        let none = InitError::NoGitSetting { key, what };
        match self.git(&["config", key]) {
            Ok(value) if value.is_empty() => Err(none),
            Ok(value) => Ok(value),
            // `git config` exits 1 where the key has no value.
            Err(InitError::Git {
                source: RunError::Failed { code: Some(1), .. },
                ..
            }) => Err(none),
            Err(e) => Err(e),
        }
    }

    /// The address git signs a commit with: without `user.email` one of the computer's own, where there is one.
    fn address(&self) -> Result<String, InitError> {
        let none = InitError::NoGitSetting {
            key: "user.email",
            what: "your address",
        };
        match self.git(&["var", "GIT_COMMITTER_IDENT"]) {
            // `Lin <lin@example.org> 1767225600 +0000`
            Ok(ident) => ident
                .rsplit_once('>')
                .and_then(|(who, _)| who.rsplit_once('<'))
                .map(|(_, address)| address.to_owned())
                .filter(|address| !address.is_empty())
                .ok_or(none),
            Err(InitError::Git {
                source: RunError::Failed { .. },
                ..
            }) => Err(none),
            Err(e) => Err(e),
        }
    }

    /// Has the company's own program open its first task by the words `typed`: this one serves no company.
    fn first_task(&self, typed: &[&str]) -> Result<(), InitError> {
        let words = typed.iter().map(|word| (*word).to_owned());
        let command = Command::new(words, OPENS)
            .cwd(&self.0)
            .env(Env::current().for_repo());
        let done = System::default().run(&command);
        done.and_then(|done| done.checked())
            .map(drop)
            .map_err(|source| InitError::NoTask {
                folder: self.0.clone(),
                command: shlex::try_join(typed.iter().copied())
                    .unwrap_or_else(|_| typed.join(" ")),
                source,
            })
    }

    /// Writes `text` at `path` below the folder, a program where it `runs`.
    fn write(&self, path: &Path, text: &[u8], runs: bool) -> Result<(), InitError> {
        let file = self.0.join(path);
        let mode = if runs { 0o755 } else { 0o644 };
        let written = file
            .parent()
            .map_or(Ok(()), fs::create_dir_all)
            .and_then(|()| fs::write(&file, text))
            .and_then(|()| fs::set_permissions(&file, Permissions::from_mode(mode)));
        written.map_err(|source| InitError::Write { file, source })
    }
}

impl InitArgs {
    /// Makes the company, and says what comes next; 1 with `co: <why>` where it made none.
    pub fn run(&self) -> ExitCode {
        // Standard output or error may be closed; the exit code still tells.
        match self.make() {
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

    /// Makes the company in the current folder, or gives the one there its projects: what it says once that is done.
    fn make(&self) -> Result<String, InitError> {
        let unknown = |what| move |source| InitError::Unknown { what, source };
        let folder = env::current_dir()
            .and_then(fs::canonicalize)
            .map_err(unknown("the current folder"))?;
        // co reads `~/` in the settings as the home the user database records, whatever `$HOME` says.
        let home = Home::of_user()
            .and_then(|home| fs::canonicalize(home.path()))
            .map_err(unknown("the home folder"))?;
        let checkout = match folder.strip_prefix(&home) {
            Ok(checkout) if !checkout.as_os_str().is_empty() => {
                checkout.to_string_lossy().into_owned()
            }
            _ => return Err(InitError::OutsideHome { folder, home }),
        };
        let company = Folder(folder.clone());
        company.new_enough()?;
        let projects = self.projects.iter().map(|named| Project::at(named, &home));
        let projects = projects.collect::<Result<Vec<_>, _>>()?;
        if let Some(project) = projects.iter().find(|project| {
            folder.starts_with(&project.folder) || project.folder.starts_with(&folder)
        }) {
            return Err(InitError::Within {
                company: folder,
                project: project.folder.clone(),
            });
        }
        let empty = fs::read_dir(&folder)
            .map_err(unknown("the current folder"))?
            .next()
            .is_none();
        if !empty {
            let company = folder.join(SETTINGS).is_file();
            return match (company, projects.is_empty()) {
                (true, false) => InitArgs::add(&projects, &folder),
                (false, _) if Project::at(&folder, &home).is_ok() => {
                    Err(InitError::IsProject(folder))
                }
                _ => Err(InitError::NotEmpty(folder)),
            };
        }
        let name = folder
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        let owner = Owner {
            name: company.needed("user.name", "your name")?,
            email: company.address()?,
            checkout,
            folder: name,
        };
        let program = env::current_exe().map_err(unknown("this program"))?;
        let sample = SAMPLE
            .iter()
            .find(|(path, ..)| *path == SETTINGS)
            .ok_or(InitError::NoSample)?;
        let settings = Project::join(&projects, owner.settings(sample.1)?)?;
        // The first task's repository is the company's own, as co reads it from these settings.
        let repository = Settings::read(Path::new(SETTINGS), &settings)?.repository;
        company.git(&["init", "--quiet", "--initial-branch=main"])?;
        for (path, text, runs) in SAMPLE {
            let text = match *path == SETTINGS {
                true => settings.clone(),
                false => owner.fill(text, &repository),
            };
            company.write(Path::new(path), text.as_bytes(), *runs)?;
        }
        let copy = company.0.join(PROGRAM);
        fs::copy(&program, &copy)
            .map_err(|source| InitError::Write { file: copy, source })?;
        let link = company.0.join(format!("{PROGRAM}.toml"));
        unix::fs::symlink(LINKED, &link)
            .map_err(|source| InitError::Write { file: link, source })?;
        company.git(&["add", "--all"])?;
        let laid = format!("Laid by co {}.", Provenance::here());
        let subject = "A company of its own";
        company.git(&[
            "commit",
            "--quiet",
            "--message",
            subject,
            "--message",
            &laid,
        ])?;
        let [title, goal] = FIRST;
        let mut first = vec![LAUNCHER, "task", "new", title, "--goal", goal];
        let repositories = projects.iter().map(|project| &project.repository);
        for repository in [&repository].into_iter().chain(repositories) {
            first.extend(["--repo", repository]);
        }
        company.first_task(&first)?;
        let said = projects.iter().map(|project| format!("{project}\n"));
        Ok(format!(
            "A company stands in {}: its settings and tables in build/, its program in bin/. T-0001 is its first task.\n\
             {}\
             Next, in this folder: `bin/co daemon` in a terminal of its own, then each member in another:\n\
             `bin/co start developer -- <program>` and `bin/co start reviewer -- <program>`.",
            company.0.display(),
            said.collect::<String>()
        ))
    }

    /// Gives the company in `folder` its `projects`.
    fn add(projects: &[Project], folder: &Path) -> Result<String, InitError> {
        let file = folder.join(SETTINGS);
        let settings = fs::read_to_string(&file).map_err(|source| InitError::Read {
            file: file.clone(),
            source,
        })?;
        let settings = Project::join(projects, settings)?;
        file.replace_with(settings.as_bytes())
            .and_then(|()| fs::set_permissions(&file, Permissions::from_mode(0o644)))
            .map_err(|source| InitError::Write { file, source })?;
        let said = projects.iter().map(|project| format!("{project}\n"));
        Ok(format!(
            "{}{SETTINGS} names them now: commit it. A daemon that runs reads it once it is started again.",
            said.collect::<String>()
        ))
    }
}
