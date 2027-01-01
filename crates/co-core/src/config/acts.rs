//! acts.toml: who does each kind of act on GitHub, for the members and for the buttons of the owner's page. It stands in
//! one folder with the company's own programs that do some.

use crate::Refuses;
use std::{
    collections::BTreeMap,
    ffi::OsString,
    fmt,
    fs,
    io,
    num::NonZeroU32,
    path::{
        Component,
        Path,
        PathBuf,
    },
    str::FromStr,
};

use crate::IfThere as _;
use serde::Deserialize;
use thiserror::Error;
use toml::de::Error as TomlError;

use super::{
    Build,
    merge::{
        Account,
        ByRepo,
        ByRepoError,
        UnknownWord,
    },
};
use crate::{
    company::{
        OWNER_WORD,
        running,
    },
    heard::{
        Seen,
        heard,
    },
    subject::Repo,
};

/// The tables, in the folder of the programs.
const ACTS: &str = "acts.toml";
/// The App's settings.
const APP: &str = "app.toml";
/// What the folder's name adds to that of the installed `co` it belongs to.
const FOLDER: &str = ".acts";
/// How a doer that is a program begins.
const PROGRAM: &str = "program:";
/// What stands between a program and the login it works as.
const LOGIN: &str = " as ";
/// How long GitHub lets a login be.
const LONGEST_LOGIN: usize = 39;

/// A kind of act that somebody asks for and `co` reads back.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    /// The merge of a pull request.
    Merge,
    /// The approval of a pull request, or of a run that waits for one.
    Approve,
    /// A workflow's start, or another attempt of a run.
    Apply,
    /// A release's publication.
    Release,
}

/// The name of a file in the folder it is looked for in, and never a way out of it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub struct ProgramFile(String);

impl ProgramFile {
    /// Where it stands in `folder`.
    pub fn within(&self, folder: &Path) -> PathBuf {
        folder.join(&self.0)
    }
}

/// Text that is no program's file name.
#[derive(Debug, Error)]
#[error(
    "{0:?} is no name of a program's file: a bare name, with no dot or dash at its start"
)]
pub struct NoProgramFile(String);

impl TryFrom<String> for ProgramFile {
    type Error = NoProgramFile;

    fn try_from(name: String) -> Result<ProgramFile, NoProgramFile> {
        let mut parts = Path::new(&name).components();
        match (parts.next(), parts.next()) {
            (Some(Component::Normal(only)), None)
                if only == name.as_str()
                    && !name.starts_with(['.', '-'])
                    && !name.contains(char::is_control) =>
            {
                Ok(ProgramFile(name))
            }
            _ => Err(NoProgramFile(name)),
        }
    }
}

/// Who does an act.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doer {
    /// `co` itself, on an account.
    Account(Account),
    /// A program of the company's own.
    Program {
        /// Its file.
        file: ProgramFile,
        /// The login GitHub shows for what it did, where the company names one.
        login: Option<String>,
    },
}

/// Text that names no doer.
#[derive(Debug, Error)]
pub enum NoDoer {
    /// It is neither an account nor a program.
    #[error("{0}, nor {PROGRAM:?} with a file's name")]
    Word(#[from] UnknownWord),
    /// The program's name is none.
    #[error(transparent)]
    File(#[from] NoProgramFile),
    /// What follows ` as ` is no login.
    #[error("{0:?} is no login of GitHub")]
    Login(String),
    /// The App is named where the company has none.
    #[error("\"app\", and the company has no App")]
    NoApp,
    /// Members would approve on the account they merge on, and no person would be left in it.
    #[error("beside the company's App no member approves as {OWNER_WORD:?}")]
    OwnApproval,
}

impl FromStr for Doer {
    type Err = NoDoer;

    fn from_str(text: &str) -> Result<Doer, NoDoer> {
        let Some(program) = text.strip_prefix(PROGRAM) else {
            return Ok(Doer::Account(text.to_owned().try_into()?));
        };
        let (file, login) = match program.split_once(LOGIN) {
            Some((file, login)) => (file, Some(login)),
            None => (program, None),
        };
        let of_github = |login: &str| {
            let name = login.strip_suffix("[bot]").unwrap_or(login);
            (1..=LONGEST_LOGIN).contains(&name.len())
                && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        };
        if let Some(login) = login.filter(|login| !of_github(login)) {
            return Err(NoDoer::Login(login.to_owned()));
        }
        Ok(Doer::Program {
            file: file.to_owned().try_into()?,
            login: login.map(str::to_owned),
        })
    }
}

impl fmt::Display for Doer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Doer::Account(Account::App) => f.write_str("app"),
            Doer::Account(Account::Owner) => f.write_str(OWNER_WORD),
            Doer::Program { file, login } => {
                write!(f, "{PROGRAM}{}", file.0)?;
                login
                    .iter()
                    .try_for_each(|login| write!(f, "{LOGIN}{login}"))
            }
        }
    }
}

/// Why acts.toml names nobody. An act waits then: none falls back to who does it without the file.
#[derive(Debug, Error)]
pub enum ActsError {
    /// Where the running program stands is not known.
    #[error("this program's own path: {0}")]
    Program(io::Error),
    /// The file, or the App's settings, can't be read.
    #[error("{path}: {source}")]
    Unread {
        /// The file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// The file is none, or holds a key that is none.
    #[error("{path}: {source}")]
    Unparsed {
        /// The file.
        path: PathBuf,
        /// Why.
        source: Box<TomlError>,
    },
    /// The folder of the acts' locks can't be had.
    #[error("the folder of the acts' locks can't be had: {0}")]
    Locks(#[source] io::Error),
    /// A doer is none, or can't stand at its place.
    #[error("{ACTS}, {place}: {source}")]
    Doer {
        /// The table and the kind.
        place: &'static str,
        /// Why.
        source: NoDoer,
    },
    /// A table by repository is none.
    #[error("{ACTS}, {place}: {source}")]
    Repos {
        /// The table and the kind.
        place: &'static str,
        /// Why.
        source: ByRepoError,
    },
}

impl Refuses for ActsError {}

/// A doer for each repository, or a table by repository with a `*`.
#[derive(Default, Deserialize)]
#[serde(untagged)]
enum Named {
    #[default]
    #[serde(skip)]
    Nobody,
    Every(String),
    ByRepo(BTreeMap<String, String>),
}

impl Named {
    /// The doers it names at `place`, each read by `read`; `without` where it names none.
    fn doers<T>(
        self,
        place: &'static str,
        without: T,
        read: impl Fn(String) -> Result<T, NoDoer>,
    ) -> Result<ByRepo<T>, ActsError> {
        let rows = match self {
            Named::Nobody => return Ok(ByRepo::every(without)),
            Named::Every(doer) => BTreeMap::from([("*".to_owned(), doer)]),
            Named::ByRepo(rows) => rows,
        };
        let rows = rows
            .into_iter()
            .map(|(repo, doer)| Ok((repo, read(doer)?)))
            .collect::<Result<BTreeMap<_, _>, NoDoer>>()
            .map_err(|source| ActsError::Doer { place, source })?;
        rows.try_into()
            .map_err(|source| ActsError::Repos { place, source })
    }
}

/// `[act]`.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Act {
    merge: Named,
    approve: Named,
    apply: Named,
    release: Named,
    comment: Named,
    push: Named,
    only_co_merges: Vec<Repo>,
    approves_as_owner: Vec<Repo>,
    passed_checks: BTreeMap<Repo, Vec<String>>,
}

/// `[press]`.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Press {
    merge: Named,
    approve: Named,
    apply: Named,
    release: Named,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ActsFile {
    act: Act,
    press: Press,
    program: ProgramSetup,
}

/// A folder in which a program finds others, by its whole path.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "PathBuf")]
pub struct SearchFolder(PathBuf);

/// A folder that is found from another one, or that parts a list of folders.
#[derive(Debug, Error)]
#[error("{0:?} is no folder's whole path without a `:`")]
pub struct NoSearchFolder(PathBuf);

impl TryFrom<PathBuf> for SearchFolder {
    type Error = NoSearchFolder;

    fn try_from(path: PathBuf) -> Result<SearchFolder, NoSearchFolder> {
        match path.is_absolute() && !path.to_string_lossy().contains(':') {
            true => Ok(SearchFolder(path)),
            false => Err(NoSearchFolder(path)),
        }
    }
}

impl AsRef<Path> for SearchFolder {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

/// `[program]` of `acts.toml`: how each program of the folder runs.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProgramSetup {
    /// Where it finds other programs; none where the company leaves it to `co`.
    pub path: Option<Vec<SearchFolder>>,
    /// The seconds after which it is ended with all it started; none where the company leaves it to `co`.
    pub seconds: Option<NonZeroU32>,
}

/// The accounts a company has: the owner's, and its App's where it has one.
#[derive(Clone, Copy)]
struct Accounts {
    app: bool,
}

impl Accounts {
    fn account(self, word: String) -> Result<Account, NoDoer> {
        match Account::try_from(word)? {
            Account::App if !self.app => Err(NoDoer::NoApp),
            account => Ok(account),
        }
    }

    /// The account a member approves on.
    fn approver(self, word: String) -> Result<Account, NoDoer> {
        match self.account(word)? {
            Account::Owner if self.app => Err(NoDoer::OwnApproval),
            account => Ok(account),
        }
    }

    fn doer(self, word: String) -> Result<Doer, NoDoer> {
        match word.parse::<Doer>()? {
            Doer::Account(Account::App) if !self.app => Err(NoDoer::NoApp),
            doer => Ok(doer),
        }
    }

    /// The account of a member's calls where the file names none.
    fn of_members(self) -> Account {
        match self.app {
            true => Account::App,
            false => Account::Owner,
        }
    }
}

/// Who does the four kinds of act.
#[derive(Clone, Debug)]
struct Doers {
    merge: ByRepo<Doer>,
    approve: ByRepo<Doer>,
    apply: ByRepo<Doer>,
    release: ByRepo<Doer>,
}

impl Doers {
    fn of(&self, kind: Kind, repo: &Repo) -> &Doer {
        match kind {
            Kind::Merge => &self.merge,
            Kind::Approve => &self.approve,
            Kind::Apply => &self.apply,
            Kind::Release => &self.release,
        }
        .of(repo)
    }

    fn programs(&self) -> impl Iterator<Item = &ProgramFile> {
        let kinds = [&self.merge, &self.approve, &self.apply, &self.release];
        kinds
            .into_iter()
            .flat_map(ByRepo::sets)
            .filter_map(|doer| match doer {
                Doer::Account(_) => None,
                Doer::Program { file, .. } => Some(file),
            })
    }
}

/// Who does each kind of act.
#[derive(Clone, Debug)]
pub struct Acts {
    members: Doers,
    press: Doers,
    comment: ByRepo<Account>,
    push: ByRepo<Account>,
    only_co_merges: Vec<Repo>,
    approves_as_owner: Vec<Repo>,
    passed_checks: BTreeMap<Repo, Vec<String>>,
    others: Account,
    program: ProgramSetup,
}

impl Acts {
    /// The tables of the installed `co` that runs, from the folder beside it that carries its name; without the folder
    /// or the file, who does each act where nobody says otherwise.
    pub fn installed(build: &Build) -> Result<Acts, ActsError> {
        Acts::of(&Acts::folder()?, build)
    }

    /// The tables in `folder`, for the company whose settings stand in `build`.
    pub fn of(folder: &Path, build: &Build) -> Result<Acts, ActsError> {
        Acts::read(folder, Acts::has_app(folder, build.path())?)
    }

    /// Whether the company the installed `co` serves has an App, `build` its settings' folder.
    pub fn app_named(build: &Build) -> Result<bool, ActsError> {
        Acts::has_app(&Acts::folder()?, build.path())
    }

    /// The folder beside the program that runs.
    fn folder() -> Result<PathBuf, ActsError> {
        Ok(Acts::beside(&running().map_err(ActsError::Program)?))
    }

    /// Whether the company has an App: its settings stand in `folder`, beside the tables, or in `build`. Where one of
    /// them alone has the file, an App counts as there, so that no removal in a checkout moves an act to the owner's
    /// account.
    pub fn has_app(folder: &Path, build: &Path) -> Result<bool, ActsError> {
        let stands = |path: PathBuf| {
            let seen = |&stands: &bool| {
                heard(&path, if stands { Seen::Stands } else { Seen::Missing })
            };
            let stands = path.try_exists().inspect(seen);
            stands.map_err(|source| ActsError::Unread { path, source })
        };
        Ok(stands(folder.join(APP))? || stands(build.join(APP))?)
    }

    /// The folder of the tables and the programs of the installed `program`.
    pub fn beside(program: &Path) -> PathBuf {
        let mut name: OsString = program.into();
        name.push(FOLDER);
        name.into()
    }

    /// The company's own programs that do some act, one named twice listed twice.
    pub fn programs(&self) -> impl Iterator<Item = &ProgramFile> {
        [&self.members, &self.press]
            .into_iter()
            .flat_map(Doers::programs)
    }

    /// The tables in `folder`, for a company that has an App or none.
    pub fn read(folder: &Path, app: bool) -> Result<Acts, ActsError> {
        let path = folder.join(ACTS);
        let read = fs::read_to_string(&path).if_there();
        if let Ok(text) = &read {
            let text = text.as_deref().map(str::as_bytes);
            heard(&path, text.map_or(Seen::Missing, Seen::Text));
        }
        let file: ActsFile = match read {
            Ok(Some(text)) => {
                toml::from_str(&text).map_err(|source| ActsError::Unparsed {
                    path,
                    source: Box::new(source),
                })?
            }
            Ok(None) => ActsFile::default(),
            Err(source) => return Err(ActsError::Unread { path, source }),
        };
        let accounts = Accounts { app };
        let members = accounts.of_members();
        let owner = Doer::Account(Account::Owner);
        let account = |word| accounts.account(word);
        let login = |word| accounts.account(word).map(Doer::Account);
        let doer = |word| accounts.doer(word);
        let ActsFile {
            act,
            press,
            program,
        } = file;
        Ok(Acts {
            members: Doers {
                merge: act.merge.doers("[act] merge", owner.clone(), doer)?,
                approve: act.approve.doers(
                    "[act] approve",
                    Doer::Account(members),
                    |word| accounts.approver(word).map(Doer::Account),
                )?,
                apply: act
                    .apply
                    .doers("[act] apply", Doer::Account(members), login)?,
                release: act.release.doers(
                    "[act] release",
                    Doer::Account(members),
                    login,
                )?,
            },
            press: Doers {
                merge: press.merge.doers("[press] merge", owner.clone(), doer)?,
                approve: press
                    .approve
                    .doers("[press] approve", owner.clone(), doer)?,
                apply: press.apply.doers("[press] apply", owner.clone(), doer)?,
                release: press.release.doers("[press] release", owner, doer)?,
            },
            comment: act.comment.doers("[act] comment", members, account)?,
            push: act.push.doers("[act] push", members, account)?,
            only_co_merges: act.only_co_merges,
            approves_as_owner: act.approves_as_owner,
            passed_checks: act.passed_checks,
            others: members,
            program,
        })
    }

    /// Who does an act of `kind` in `repo` that a member starts: a program for a merge alone.
    pub fn of_member(&self, kind: Kind, repo: &Repo) -> &Doer {
        self.members.of(kind, repo)
    }

    /// Who does an act of `kind` in `repo` that a button of the owner's page starts.
    pub fn of_press(&self, kind: Kind, repo: &Repo) -> &Doer {
        self.press.of(kind, repo)
    }

    /// The repositories where a member merges with `co pr merge` alone, and by no call of `gh`.
    pub fn only_co_merges(&self) -> &[Repo] {
        &self.only_co_merges
    }

    /// The repositories where a manager's `co pr merge` gives the approval that GitHub still asks for, from the owner's
    /// account.
    pub fn approves_as_owner(&self) -> &[Repo] {
        &self.approves_as_owner
    }

    /// The checks from GitHub Actions that have to have passed in `repo` before that approval, beside those the rules of
    /// the branch require; none where the company names none.
    pub fn passed_checks(&self, repo: &Repo) -> &[String] {
        self.passed_checks.get(repo).map_or(&[], Vec::as_slice)
    }

    /// The account a member comments on in `repo`.
    pub fn comment(&self, repo: &Repo) -> Account {
        *self.comment.of(repo)
    }

    /// How each program of the folder runs.
    pub fn program(&self) -> &ProgramSetup {
        &self.program
    }

    /// The account of a member's call that writes and is no act the tables name.
    pub fn others(&self) -> Account {
        self.others
    }

    /// The account of a member's push to `repo`, and of a fetch there that needs a login: git's credential helper is not
    /// told which of the two it answers.
    pub fn push(&self, repo: &Repo) -> Account {
        *self.push.of(repo)
    }
}
