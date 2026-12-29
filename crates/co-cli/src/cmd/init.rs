//! `co init`: makes a company of an empty folder below the home folder. It makes the git repository, writes the sample
//! company that this program carries with the owner's name and address, as git knows them, and the company's folders in
//! place of the sample's, lays a copy of this program in `bin/` beside a link to the settings, commits it all with the
//! version that laid it, and opens the first task. Each `--project` names a clone that the company works on: its
//! origin says whether that is a repository of GitHub or a project of this computer. In a company's folder the projects of
//! this computer join the settings there.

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
    mem,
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
    sync::LazyLock,
    time::Duration,
};

use clap::Args;
use co_core::{
    Command,
    CommandRunner as _,
    Env,
    GitDir,
    Home,
    Origin,
    Replace as _,
    Repo,
    RunError,
    System,
    company::{
        Place,
        Settings,
        SettingsError,
    },
    pattern,
};
use regex::{
    Captures,
    Regex,
};
use thiserror::Error;
use toml_edit::{
    Array,
    ArrayOfTables,
    DocumentMut,
    Item,
    Table,
    TomlError,
    Value,
    value,
};

use crate::{
    cmd::company::land::Push,
    provenance::Provenance,
};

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
/// The sample's words for a company: its repository, its owner's address, its folder below the home folder and its name.
/// Each longer one comes first, so that none is taken for a part of another.
static PLACEHOLDERS: LazyLock<Regex> = pattern!(
    r"(?<repository>your-login/your-company)|(?<address>your-login@users\.noreply\.github\.com)|(?<folder>/your-company)|(?<name>your-company)"
);
/// The oldest git that a company works with: it makes the tasks' branch and folder in one step.
const OLDEST_GIT: GitVersion = GitVersion(2, 42);
/// Apple's git, which a run of a commit starts, whatever git PATH names.
const APPLES_GIT: &str = "/usr/bin/git";
/// How long one git of `co init` may run.
const GIT: Duration = Duration::from_secs(30);
/// How long `gh` may take to name its account.
const GH: Duration = Duration::from_secs(15);
/// How long the company's program may take to open the first task.
const OPENS: Duration = Duration::from_secs(60);

/// `co init`.
#[derive(Debug, Args)]
pub struct InitArgs {
    /// A clone that the company works on, once for each. One whose origin is on GitHub is worked on there, by pull
    /// requests. The reviewed changes of any other go into the branch that it stands on now, and in a company's folder it
    /// joins the settings there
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
    /// Apple's git is older than [`OLDEST_GIT`].
    #[error(
        "Apple's git {0} is too old, co needs {OLDEST_GIT} or later there too, whatever git PATH names: update Xcode or its command line tools"
    )]
    OldApplesGit(GitVersion),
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
    /// The sample that this program carries has no settings, or not the table or the line named.
    #[error("the sample this program carries has no {0} to fill in")]
    NoSample(&'static str),
    /// The settings are no TOML, which an edit keeps.
    #[error("{SETTINGS} is no TOML: {0}")]
    NoToml(#[from] TomlError),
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
    /// The owner's account at GitHub, asked for where a project is there.
    login: Option<String>,
}

impl Owner {
    /// `text` of the sample, with the company's `repository`, its folder, its name and the owner's address in place of the
    /// sample's. It is read once, so what is put in may hold a word of the sample's.
    fn fill(&self, text: &str, repository: &str) -> String {
        let put = |found: &Captures<'_>| match found {
            found if found.name("repository").is_some() => repository.to_owned(),
            found if found.name("address").is_some() => self.email.clone(),
            found if found.name("folder").is_some() => format!("/{}", self.checkout),
            _ => self.folder.clone(),
        };
        PLACEHOLDERS.replace_all(text, put).into_owned()
    }
}

/// The company's settings as they are written, with their comments.
struct Written(DocumentMut);

impl Written {
    /// The sample's settings as those of `owner`'s company. The line that keeps them from serving goes, and so do the
    /// repository on GitHub, the board's account there and a login that is not known: the company itself stands on this
    /// computer alone. The comment above a line goes with it.
    fn of(sample: &str, owner: &Owner) -> Result<Written, InitError> {
        let mut written = Written(sample.parse()?);
        written.0.remove("sample");
        written.table("company")?.remove("repository");
        match &owner.login {
            Some(login) => written.set("owner", "login", login.into())?,
            None => {
                written.table("owner")?.remove("login");
            }
        }
        let checkout = &owner.checkout;
        let prefix = format!("co.{}", owner.folder);
        written.set("owner", "name", Value::from(&owner.name))?;
        written.set("owner", "email", Value::from(&owner.email))?;
        written.set("folders", "checkout", Value::from(checkout))?;
        written.set("folders", "work", Value::from(format!("{checkout}-work")))?;
        written.set("launchd", "prefix", Value::from(prefix))?;
        written.set("board", "accounts", Value::Array(Array::new()))?;
        Ok(written)
    }

    /// Puts `own` in place of the sample's value of `key` in `table`, below the comment that stands there.
    fn set(
        &mut self,
        table: &'static str,
        key: &'static str,
        own: Value,
    ) -> Result<(), InitError> {
        let sample = self.table(table)?.get_mut(key);
        *sample.ok_or(InitError::NoSample(key))? = value(own);
        Ok(())
    }

    /// Its table `name`.
    fn table(&mut self, name: &'static str) -> Result<&mut Table, InitError> {
        self.0
            .get_mut(name)
            .and_then(Item::as_table_mut)
            .ok_or(InitError::NoSample(name))
    }

    /// The text with a `[[repository]]` for each of `projects` that stands on this computer, once it reads as a company's.
    fn join(mut self, projects: &[Project]) -> Result<String, InitError> {
        let rows = self.0.entry("repository");
        let rows = rows.or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()));
        // Rows between brackets, `repository = [{ … }]`, are the same table. What is no table at all stays, and is refused below.
        *rows = match mem::take(rows).into_array_of_tables() {
            Ok(mut tables) => {
                for row in projects.iter().filter_map(Project::row) {
                    tables.push(row);
                }
                Item::ArrayOfTables(tables)
            }
            Err(other) => other,
        };
        let text = self.0.to_string();
        let text = text.trim_start_matches('\n').to_owned();
        Settings::read(Path::new(SETTINGS), &text)?;
        Ok(text)
    }
}

/// `path` as a shell takes it for one word.
fn quoted(path: &Path) -> String {
    let path = path.to_string_lossy();
    shlex::try_quote(&path).map_or_else(|_| path.to_string(), Cow::into_owned)
}

/// Where the reviewed changes of a project go.
enum Goes {
    /// Into its repository on GitHub, by a pull request.
    GitHub(Repo),
    /// Into the branch that its checkout stood on: a `[[repository]]` of the settings.
    Here {
        /// Its name for good, `this.computer/<folder>`.
        name: String,
        /// Its folder below the home folder.
        checkout: String,
        /// The branch.
        main: String,
        /// Whether it has an origin, which gets no push.
        origin: bool,
    },
}

/// A clone that the company works on.
struct Project {
    folder: PathBuf,
    goes: Goes,
}

impl Project {
    /// The clone whose folder is `named`: its origin says where its changes go. One of this computer has a commit, stands
    /// on a branch and lies below `home`.
    fn at(named: &Path, home: &Path) -> Result<Project, InitError> {
        let clone = Folder::clone_at(named)?;
        let origin = GitDir::of(&clone.0).and_then(|git| git.origin_at());
        if let Some(Origin::GitHub(repo)) = origin {
            return Ok(Project {
                folder: clone.0,
                goes: Goes::GitHub(repo),
            });
        }
        clone
            .git(&["rev-parse", "--verify", "HEAD^{commit}"])
            .map_err(|source| clone.no_repository(source))?;
        let main = clone
            .git(&["symbolic-ref", "--quiet", "--short", "HEAD"])
            .map_err(|_| InitError::NoBranch(clone.0.clone()))?;
        let folder = clone.0;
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
            goes: Goes::Here {
                name: Place::named(&name),
                checkout,
                main,
                origin: origin.is_some(),
            },
            folder,
        })
    }

    /// The name of its repository.
    fn repository(&self) -> &str {
        match &self.goes {
            Goes::GitHub(repo) => repo.as_str(),
            Goes::Here { name, .. } => name,
        }
    }

    /// Its row of the settings; none for one on GitHub.
    fn row(&self) -> Option<Table> {
        let Goes::Here {
            name,
            checkout,
            main,
            ..
        } = &self.goes
        else {
            return None;
        };
        let cells = [("name", name), ("checkout", checkout), ("main", main)];
        Some(
            cells
                .into_iter()
                .map(|(key, cell)| (key, value(cell)))
                .collect(),
        )
    }
}

impl Display for Project {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        let folder = self.folder.display();
        match &self.goes {
            Goes::GitHub(repo) => {
                let folder = quoted(&self.folder);
                write!(
                    f,
                    "{repo} is on GitHub: its changes are pull requests there. To merge them on this computer alone: \
                     `git -C {folder} remote rename origin upstream`, then in the company's folder \
                     `bin/co init --project {folder}`."
                )
            }
            Goes::Here {
                name, main, origin, ..
            } => {
                write!(
                    f,
                    "{name} is {folder}: its reviewed changes go into `{main}`."
                )?;
                if *origin {
                    let push = Push {
                        checkout: &self.folder,
                        main,
                    };
                    write!(
                        f,
                        " Nothing is pushed to its origin: who may push there does it by `{push}`. Is that origin on GitHub \
                         after all, then give it the address `https://github.com/<owner>/<name>`, take the project's row \
                         out of {SETTINGS} and name it again."
                    )?;
                }
                Ok(())
            }
        }
    }
}

/// What the owner of a company with a project on GitHub does where its settings have no login of theirs.
const NO_LOGIN: &str = "co does not know your account at GitHub, and takes your pull requests for a stranger's. Sign in \
                        with `gh auth login`, and write `login = \"<your login>\"` under `[owner]` of \
                        build/company.toml.\n";

/// The company's folder and git in it.
struct Folder(PathBuf);

impl Folder {
    /// That it is no git repository, or one without a commit, as git said.
    fn no_repository(&self, source: InitError) -> InitError {
        InitError::NoRepository {
            folder: self.0.clone(),
            source: Box::new(source),
        }
    }

    /// The account at GitHub that `gh` is signed in with; none where it names none.
    fn login(&self) -> Option<String> {
        let words = ["gh", "api", "user", "--jq", ".login"];
        let command = Command::new(words.map(str::to_owned), GH)
            .cwd(&self.0)
            .env(Env::current().real().for_repo());
        let done = System::default()
            .run(&command)
            .and_then(|done| done.checked());
        let login = String::from_utf8(done.ok()?.stdout).ok()?;
        Some(login.trim().to_owned()).filter(|login| !login.is_empty())
    }

    /// The git repository whose top folder is `named`.
    fn clone_at(named: &Path) -> Result<Folder, InitError> {
        let named = fs::canonicalize(named).map_err(|source| InitError::NoFolder {
            folder: named.to_owned(),
            source,
        })?;
        let inside = Folder(named);
        let top = inside
            .git(&["rev-parse", "--show-toplevel"])
            .map_err(|source| inside.no_repository(source))?;
        let top = PathBuf::from(top);
        if top != inside.0 {
            return Err(InitError::Inside {
                folder: inside.0,
                top,
            });
        }
        Ok(inside)
    }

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

    /// Refuses a git older than [`OLDEST_GIT`], on macOS Apple's too; one that names its version in another way passes, and
    /// so does an Apple's that is not there.
    fn new_enough(&self) -> Result<(), InitError> {
        if let Some(found) = self.apples_git()
            && found < OLDEST_GIT
        {
            return Err(InitError::OldApplesGit(found));
        }
        match self.git(&["version"])?.parse() {
            Ok(found) if found < OLDEST_GIT => Err(InitError::OldGit(found)),
            Ok(_) | Err(NoGitVersion) => Ok(()),
        }
    }

    /// The version of Apple's git; none on another system, and where Apple's tools are not installed: there it would open a
    /// window that offers them.
    fn apples_git(&self) -> Option<GitVersion> {
        let tools = Env::developer_folder().join("usr/bin/git");
        if !cfg!(target_os = "macos") || !tools.is_file() {
            return None;
        }
        let command =
            Command::new([APPLES_GIT, "version"].map(str::to_owned), GIT).cwd(&self.0);
        let done = System::default()
            .run(&command)
            .and_then(|done| done.checked())
            .inspect_err(
                |error| tracing::warn!(%error, "co init: Apple's git tells no version"),
            )
            .ok()?;
        String::from_utf8_lossy(&done.stdout).trim().parse().ok()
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
        let on_github = projects.iter().any(|project| project.row().is_none());
        let owner = Owner {
            name: company.needed("user.name", "your name")?,
            email: company.address()?,
            checkout,
            folder: name,
            login: on_github.then(|| company.login()).flatten(),
        };
        let program = env::current_exe().map_err(unknown("this program"))?;
        let sample = SAMPLE
            .iter()
            .find(|(path, ..)| *path == SETTINGS)
            .ok_or(InitError::NoSample("settings"))?;
        let settings = Written::of(sample.1, &owner)?.join(&projects)?;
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
        let repositories = projects.iter().map(Project::repository);
        for repository in [repository.as_str()].into_iter().chain(repositories) {
            first.extend(["--repo", repository]);
        }
        company.first_task(&first)?;
        let said = projects.iter().map(|project| format!("{project}\n"));
        Ok(format!(
            "A company stands in {}: its settings and tables in build/, its program in bin/. T-0001 is its first task.\n\
             {}{}\
             Next, in this folder: `bin/co daemon` in a terminal of its own, then each member in another:\n\
             `bin/co start developer -- <program>` and `bin/co start reviewer -- <program>`.",
            company.0.display(),
            said.collect::<String>(),
            if on_github && owner.login.is_none() {
                NO_LOGIN
            } else {
                ""
            },
        ))
    }

    /// Gives the company in `folder` its `projects`.
    fn add(projects: &[Project], folder: &Path) -> Result<String, InitError> {
        let file = folder.join(SETTINGS);
        let settings = fs::read_to_string(&file).map_err(|source| InitError::Read {
            file: file.clone(),
            source,
        })?;
        let login = Settings::read(Path::new(SETTINGS), &settings)?.owner_login;
        let said = projects.iter().map(|project| format!("{project}\n"));
        let mut said = said.collect::<String>();
        if projects.iter().any(|project| project.row().is_some()) {
            let settings = Written(settings.parse()?).join(projects)?;
            file.replace_with(settings.as_bytes())
                .and_then(|()| fs::set_permissions(&file, Permissions::from_mode(0o644)))
                .map_err(|source| InitError::Write { file, source })?;
            said.push_str(&format!(
                "{SETTINGS} names what is new on this computer: commit it. A daemon that runs reads it once it is \
                 started again.\n"
            ));
        }
        if login.is_none() && projects.iter().any(|project| project.row().is_none()) {
            said.push_str(NO_LOGIN);
        }
        let names: Vec<&str> = projects.iter().map(Project::repository).collect();
        said.push_str(&format!(
            "A manager gives them to a task by `bin/co task repos <task> add {}`.",
            names.join(" ")
        ));
        Ok(said)
    }
}
