//! A member's reads on the owner's login: gh's words taken apart, checked and put together again, and the gh that the
//! daemon runs them with, so the login never leaves it.

use std::collections::{HashMap, VecDeque};
use std::iter;
use std::path::PathBuf;
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use co_core::daemon::Route;
use co_core::{Clock, Command, CommandRunner, Env, Refuses, Repo, RunError, Whole as _, pattern};
use jiff::{SignedDuration, Timestamp};
use percent_encoding::percent_decode_str;
use regex::Regex;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::shim::{GhCall, ShimEnv as _};

/// How long one read may take, all its pages included.
pub const DEADLINE: Duration = Duration::from_secs(60);
/// How long a call waits for the daemon's answer: longer than the daemon takes at most.
pub const ANSWER: Duration = DEADLINE.saturating_mul(3).saturating_add(Duration::from_secs(5));
/// How many reads a member has in [`HOUR`]. GitHub gives the login 5,000, which merges and approvals share.
pub const READS: usize = 600;
/// What a read through all pages counts as: gh asks for each page by itself and has no option for the most.
pub const PAGED: usize = 10;
/// The entries of a page.
const PAGE: usize = 100;
/// The most entries a list gives.
pub const MOST: usize = 1000;
/// What members leave of the login's limit in an hour, for merges and approvals.
pub const RESERVE: u32 = 1000;
/// How long the login's limit is taken to stand as GitHub told it.
const TOLD: SignedDuration = SignedDuration::from_mins(1);
/// How many reads of a member run at once: each holds one of the daemon's connections.
pub const AT_ONCE: usize = 8;
/// The time that [`READS`] counts in, and that a public repository is taken for public.
const HOUR: SignedDuration = SignedDuration::from_hours(1);
/// The longest text a read gives.
const LONGEST: u64 = 16 * 1024 * 1024;
/// The folder gh runs in, which holds no repository.
const FOLDER: &str = "/";
/// Where gh finds the programs it starts.
const PATH: &str = "/usr/bin:/bin";

/// A link to a pull request or an issue on GitHub, whole.
static NUMBER_LINK: LazyLock<Regex> =
    pattern!(r"(?i)^https?://(?:www\.)?github\.com/([\w.-]+/[\w.-]+)/(?:pull|issues)/(\d+)(?:[/?#].*)?$");

/// The number of a pull request or an issue, whole.
static NUMBER: LazyLock<Regex> = pattern!(r"^#?\d+$");

/// The name of an account, whole.
static ACCOUNT: LazyLock<Regex> = pattern!(r"^[A-Za-z0-9][A-Za-z0-9-]*$");

/// What in a filter leads a search out of its repository: GitHub reads the filters of a list as one search, in which
/// each of these adds places or an alternative.
static LEAVES: LazyLock<Regex> = pattern!(r"(?i)[()]|\bOR\b|\b(?:repo|org|user|owner|enterprise)\s*:");

/// The headers a read may send: the form of the answer and the version of the API.
const HEADERS: [&str; 2] = ["accept", "x-github-api-version"];

/// `gh.read`: one read on the owner's login.
pub struct ReadRoute;

impl Route for ReadRoute {
    const NAME: &'static str = "gh.read";
    type Ask = Read;
    type Answer = Answered;
    /// A second read does no harm.
    const WRITES: bool = false;
}

/// The daemon's answer to a read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answered {
    /// gh ran.
    Shown(Shown),
    /// The member has no read left for now, and why; nor does its own gh run one.
    Spent(String),
}

/// What gh printed, and how it ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    /// Its standard output.
    pub out: String,
    /// Its standard error.
    pub err: String,
    /// Its exit code.
    pub code: u8,
}

/// Why words are no read that the daemon runs.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum NoRead {
    /// Another command, or one that writes a file.
    #[error("the daemon runs no `gh {0}` on the owner's login")]
    Command(String),
    /// A flag that opens a file or a browser, goes on asking, names another host or sends something.
    #[error("the daemon runs no `gh {command}` with {flag}")]
    Flag {
        /// The command and its verb.
        command: String,
        /// The flag, as it is written.
        flag: String,
    },
    /// A flag's value that the daemon does not take.
    #[error("the daemon takes no {flag} {value:?}")]
    Value {
        /// The flag.
        flag: &'static str,
        /// Its value.
        value: String,
    },
    /// Neither the words nor the folder name one repository.
    #[error("name the repository with -R <owner>/<name>")]
    NoRepo,
    /// The words name no pull request, issue, account or route, or several.
    #[error("name one {0}")]
    Subject(&'static str),
    /// A subject of a form that the daemon does not take.
    #[error("the daemon reads no {0:?}")]
    Strange(String),
}

/// What a folder says for the words a call leaves out.
pub trait Here {
    /// Its repository.
    fn repo(&self) -> Option<Repo>;
    /// What names the pull request of the branch it stands on: the branch, or a number that the branch is set to.
    fn branch(&self) -> Option<String>;

    /// `route` with its repository in the places gh fills in.
    fn fill(&self, route: String) -> Result<String, NoRead> {
        if !route.contains("{owner}") && !route.contains("{repo}") {
            return Ok(route);
        }
        let repo = self.repo().ok_or(NoRead::NoRepo)?;
        Ok(route.replace("{owner}", repo.owner()).replace("{repo}", repo.name()))
    }
}

/// No folder: the words name all.
struct Nowhere;

impl Here for Nowhere {
    fn repo(&self) -> Option<Repo> {
        None
    }

    fn branch(&self) -> Option<String> {
        None
    }
}

/// What a flag takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Takes {
    /// Nothing.
    Nothing,
    /// A text that stays in gh or in one field of the query.
    Text,
    /// A filter, which GitHub reads as a part of a search.
    Filter,
    /// A header.
    Header,
    /// The method.
    Method,
    /// How many entries, which gh asks for a hundred at a time.
    Limit,
    /// A branch.
    Branch,
}

/// A flag a read may have: its short name, its long one and what it takes.
type Flag = (Option<char>, &'static str, Takes);

/// What the word of a command names, beside its verb.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Names {
    /// Nothing, in one repository.
    None,
    /// A pull request, in one repository; without it, that of the folder's branch.
    Pull,
    /// An issue, in one repository.
    Issue,
    /// A release, in one repository; without it, the newest.
    Release,
    /// The repository itself.
    Repo,
    /// An account.
    Account,
    /// A route of the REST API.
    Route,
}

/// A read the daemon runs.
#[derive(Debug, PartialEq, Eq)]
struct Form {
    command: &'static str,
    verb: Option<&'static str>,
    names: Names,
    flags: &'static [Flag],
}

/// The flags that form what gh prints.
const PRINTS: [Flag; 3] = [
    (Some('q'), "jq", Takes::Text),
    (None, "json", Takes::Text),
    (Some('t'), "template", Takes::Text),
];

/// The reads the daemon runs, each printing text alone.
static FORMS: [Form; 10] = [
    Form {
        command: "pr",
        verb: Some("view"),
        names: Names::Pull,
        flags: &[(Some('c'), "comments", Takes::Nothing)],
    },
    Form {
        command: "pr",
        verb: Some("checks"),
        names: Names::Pull,
        flags: &[(None, "required", Takes::Nothing)],
    },
    Form {
        command: "pr",
        verb: Some("list"),
        names: Names::None,
        flags: &[
            (None, "app", Takes::Filter),
            (Some('a'), "assignee", Takes::Filter),
            (Some('A'), "author", Takes::Filter),
            (Some('B'), "base", Takes::Filter),
            (Some('d'), "draft", Takes::Nothing),
            (Some('H'), "head", Takes::Filter),
            (Some('l'), "label", Takes::Filter),
            (Some('L'), "limit", Takes::Limit),
            (Some('S'), "search", Takes::Filter),
            (Some('s'), "state", Takes::Filter),
        ],
    },
    Form {
        command: "issue",
        verb: Some("view"),
        names: Names::Issue,
        flags: &[(Some('c'), "comments", Takes::Nothing)],
    },
    Form {
        command: "issue",
        verb: Some("list"),
        names: Names::None,
        flags: &[
            (None, "app", Takes::Filter),
            (Some('a'), "assignee", Takes::Filter),
            (Some('A'), "author", Takes::Filter),
            (Some('l'), "label", Takes::Filter),
            (Some('L'), "limit", Takes::Limit),
            (None, "mention", Takes::Filter),
            (Some('m'), "milestone", Takes::Filter),
            (Some('S'), "search", Takes::Filter),
            (Some('s'), "state", Takes::Filter),
        ],
    },
    Form {
        command: "release",
        verb: Some("view"),
        names: Names::Release,
        flags: &[],
    },
    Form {
        command: "release",
        verb: Some("list"),
        names: Names::None,
        flags: &[
            (None, "exclude-drafts", Takes::Nothing),
            (None, "exclude-pre-releases", Takes::Nothing),
            (Some('L'), "limit", Takes::Limit),
            (Some('O'), "order", Takes::Text),
        ],
    },
    Form {
        command: "repo",
        verb: Some("view"),
        names: Names::Repo,
        flags: &[(Some('b'), "branch", Takes::Branch)],
    },
    Form {
        command: "repo",
        verb: Some("list"),
        names: Names::Account,
        flags: &[
            (None, "archived", Takes::Nothing),
            (None, "fork", Takes::Nothing),
            (Some('l'), "language", Takes::Filter),
            (Some('L'), "limit", Takes::Limit),
            (None, "no-archived", Takes::Nothing),
            (None, "source", Takes::Nothing),
            (None, "topic", Takes::Filter),
            (None, "visibility", Takes::Filter),
        ],
    },
    Form {
        command: "api",
        verb: None,
        names: Names::Route,
        flags: &[
            (Some('H'), "header", Takes::Header),
            (Some('i'), "include", Takes::Nothing),
            (Some('X'), "method", Takes::Method),
            (None, "paginate", Takes::Nothing),
            (Some('f'), "raw-field", Takes::Text),
            (None, "silent", Takes::Nothing),
            (None, "slurp", Takes::Nothing),
        ],
    },
];

impl Form {
    /// Its command and its verb.
    fn name(&self) -> String {
        let verb = self.verb.map(|verb| format!(" {verb}"));
        format!("{}{}", self.command, verb.unwrap_or_default())
    }

    /// The flag that `named` picks among those of this form.
    fn flag(&self, named: impl Fn(&Flag) -> bool) -> Option<Flag> {
        // `gh api` takes no list of fields.
        let prints = PRINTS
            .iter()
            .filter(|(_, long, _)| self.names != Names::Route || *long != "json");
        self.flags.iter().chain(prints).copied().find(|flag| named(flag))
    }

    /// Whether `-R` names its repository.
    fn takes_repo(&self) -> bool {
        matches!(self.names, Names::None | Names::Pull | Names::Issue | Names::Release)
    }
}

/// Whose data a read shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Of {
    /// A repository's.
    Repo(Repo),
    /// An account's.
    Account(String),
    /// Nobody's: how much of its limit the login has left.
    Nobody,
}

/// A text that gh or GitHub reads as steps between slashes.
struct Steps<'a>(&'a str);

impl Steps<'_> {
    /// Whether each step stays where it stands, read as GitHub does, which takes the escapes out once: none is empty,
    /// leads up, or holds what ends a path or is read once more.
    fn stay(&self) -> bool {
        self.0.split('/').all(|step| {
            let step = percent_decode_str(step).decode_utf8_lossy();
            let up = step.split('/').any(|part| part == "." || part == "..");
            !step.is_empty()
                && !up
                && !step.contains(['%', '\\', '{', '}', '#', '?'])
                && !step.contains(char::is_control)
        })
    }

    /// Whether they are a name in git, as a branch or a tag has it. It holds no `:`, so gh reads no address in it.
    fn name_a_ref(&self) -> bool {
        let part = |part: &str| !part.starts_with('.') && !part.ends_with(['.', ' ']) && !part.ends_with(".lock");
        self.stay()
            && self.0.split('/').all(part)
            && !self.0.contains([' ', '~', '^', ':', '*', '[', '%'])
            && !self.0.starts_with('-')
            && !self.0.contains("..")
            && !self.0.contains("@{")
    }
}

impl Of {
    /// Whose data the REST route `route` shows. A full address, a route that GitHub or gh may read otherwise and one that
    /// names neither a repository nor an account are refused.
    fn route(route: &str) -> Result<Of, NoRead> {
        let strange = || NoRead::Strange(route.to_owned());
        let path = route.split('?').next().unwrap_or_default();
        let path = path.strip_prefix('/').unwrap_or(path);
        if !Steps(path).stay() || route.contains(['#', '\\']) || route.contains(char::is_control) {
            return Err(strange());
        }
        let mut steps = path.split('/');
        match (steps.next(), steps.next(), steps.next(), steps.next()) {
            (Some("repos"), Some(owner), Some(name), _) => {
                Ok(Of::Repo(format!("{owner}/{name}").parse().map_err(|_| strange())?))
            }
            // What else stands below an account can show what the login alone may see elsewhere, such as its events.
            (Some("orgs" | "users"), Some(account), None | Some("repos"), None) if ACCOUNT.is_match(account) => {
                Ok(Of::Account(account.to_lowercase()))
            }
            (Some("rate_limit"), None, None, None) => Ok(Of::Nobody),
            _ => Err(strange()),
        }
    }
}

/// One read on the owner's login. It is put together from checked parts alone, each flag by its long name with its value
/// attached, so gh reads its words as this module did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<String>", into = "Vec<String>")]
pub struct Read {
    form: &'static Form,
    of: Of,
    flags: Vec<(&'static str, Option<String>)>,
    /// What it names there, as [`Names`] says.
    word: Option<String>,
}

impl Read {
    /// The read that gh's arguments `args` ask for in the folder `here`.
    pub fn of(args: &[String], here: &impl Here) -> Result<Read, NoRead> {
        let Words {
            form,
            repo,
            flags,
            words,
        } = Words::of(args)?;
        let word = match words.as_slice() {
            [] => None,
            [word] => Some(word.clone()),
            _ => return Err(NoRead::Subject("subject alone")),
        };
        let named = repo
            .map(|text| GhCall::named(&text).ok_or(NoRead::Strange(text)))
            .transpose()?;
        let folder = || here.repo().ok_or(NoRead::NoRepo);
        let (of, word) = match form.names {
            Names::None => match word {
                Some(word) => return Err(NoRead::Strange(word)),
                None => (Of::Repo(named.map_or_else(folder, Ok)?), None),
            },
            Names::Release => {
                let word = word.map(|tag| Words::named(tag, form.names)).transpose()?;
                (Of::Repo(named.map_or_else(folder, Ok)?), word)
            }
            Names::Pull | Names::Issue => match word {
                Some(word) => match NUMBER_LINK.captures(&word) {
                    Some(link) => {
                        let repo = link[1].parse().map_err(|_| NoRead::Strange(word.clone()))?;
                        (Of::Repo(repo), Some(link[2].to_owned()))
                    }
                    None => (
                        Of::Repo(named.map_or_else(folder, Ok)?),
                        Some(Words::named(word, form.names)?),
                    ),
                },
                // As gh has it: the folder's branch counts in the folder's own repository alone.
                None if form.names == Names::Pull && named.is_none() => {
                    let branch = here.branch().ok_or(NoRead::Subject("pull request"))?;
                    (Of::Repo(folder()?), Some(branch))
                }
                None => return Err(NoRead::Subject("pull request or issue")),
            },
            Names::Repo => {
                let named = word
                    .map(|text| GhCall::named(&text).ok_or(NoRead::Strange(text)))
                    .transpose()?;
                (Of::Repo(named.map_or_else(folder, Ok)?), None)
            }
            Names::Account => match word {
                Some(account) if ACCOUNT.is_match(&account) => (Of::Account(account.to_lowercase()), None),
                Some(other) => return Err(NoRead::Strange(other)),
                None => return Err(NoRead::Subject("account")),
            },
            Names::Route => {
                let route = here.fill(word.ok_or(NoRead::Subject("route"))?)?;
                (Of::route(&route)?, Some(route))
            }
        };
        Ok(Read { form, of, flags, word })
    }

    /// Whose data it shows.
    pub fn whose(&self) -> &Of {
        &self.of
    }

    /// What it counts as among a member's reads: the pages it asks for.
    fn counts(&self) -> usize {
        let pages = self.flags.iter().filter_map(|(flag, value)| match *flag {
            "paginate" => Some(PAGED),
            "limit" => Some(value.as_ref()?.parse::<usize>().ok()?.div_ceil(PAGE)),
            _ => None,
        });
        pages.max().unwrap_or(1)
    }

    /// gh's arguments.
    pub fn args(&self) -> Vec<String> {
        let mut args = vec![self.form.command.to_owned()];
        args.extend(self.form.verb.map(str::to_owned));
        if let (true, Of::Repo(repo)) = (self.form.takes_repo(), &self.of) {
            args.push(format!("--repo={repo}"));
        }
        if self.form.names == Names::Route {
            args.push("--method=GET".to_owned());
        }
        args.extend(self.flags.iter().map(|(flag, value)| match value {
            Some(value) => format!("--{flag}={value}"),
            None => format!("--{flag}"),
        }));
        let word = match (&self.word, &self.of) {
            (Some(word), _) => Some(word.clone()),
            (None, Of::Repo(repo)) if self.form.names == Names::Repo => Some(repo.to_string()),
            (None, Of::Account(account)) => Some(account.clone()),
            (None, _) => None,
        };
        if let Some(word) = word {
            args.extend(["--".to_owned(), word]);
        }
        args
    }
}

impl From<Read> for Vec<String> {
    fn from(read: Read) -> Vec<String> {
        read.args()
    }
}

impl TryFrom<Vec<String>> for Read {
    type Error = NoRead;

    fn try_from(args: Vec<String>) -> Result<Read, NoRead> {
        Read::of(&args, &Nowhere)
    }
}

/// gh's arguments, sorted by what they are.
struct Words {
    form: &'static Form,
    /// The value of `-R`.
    repo: Option<String>,
    flags: Vec<(&'static str, Option<String>)>,
    /// The words after the command and its verb.
    words: Vec<String>,
}

impl Words {
    /// `args`, each flag one that its command takes here, by its short name or its long one.
    fn of(args: &[String]) -> Result<Words, NoRead> {
        let mut repo = None;
        let mut rest = args.iter();
        let mut lead = Vec::new();
        // gh takes `-R` before the command and the verb too.
        let form = loop {
            let Some(arg) = rest.next() else {
                return Err(NoRead::Command(lead.join(" ")));
            };
            if let Some(value) = Self::repo(arg) {
                repo = value.or_else(|| rest.next().cloned());
                continue;
            }
            lead.push(arg.as_str());
            let of_command = |form: &&Form| form.command == lead[0];
            match FORMS
                .iter()
                .find(|form| of_command(form) && form.verb == lead.get(1).copied())
            {
                Some(form) => break form,
                None if lead.len() == 1 && FORMS.iter().any(|form| of_command(&form)) => {}
                None => return Err(NoRead::Command(lead.join(" "))),
            }
        };
        let mut read = Words {
            form,
            repo,
            flags: Vec::new(),
            words: Vec::new(),
        };
        while let Some(arg) = rest.next() {
            if arg == "--" {
                read.words.extend(rest.by_ref().cloned());
            } else if let Some(value) = Self::repo(arg).filter(|_| form.takes_repo()) {
                read.repo = value.or_else(|| rest.next().cloned());
            } else if arg.starts_with('-') && arg.len() > 1 {
                read.flag(arg, &mut rest)?;
            } else {
                read.words.push(arg.clone());
            }
        }
        if read.repo.is_some() && !form.takes_repo() {
            return Err(read.no_flag("-R"));
        }
        let has = |flag: &str| read.flags.iter().any(|(name, _)| *name == flag);
        // gh sends fields as a POST where no method is named.
        if has("raw-field") && !has("method") {
            return Err(read.no_flag("--raw-field and no --method GET"));
        }
        read.flags.retain(|(name, _)| *name != "method");
        Ok(read)
    }

    /// The value attached to a `-R`, none where the next argument is it; None for any other argument.
    fn repo(arg: &str) -> Option<Option<String>> {
        if arg == "-R" || arg == "--repo" {
            return Some(None);
        }
        let value = arg.strip_prefix("--repo=").or_else(|| arg.strip_prefix("-R"))?;
        Some(Some(value.strip_prefix('=').unwrap_or(value).to_owned()))
    }

    /// `word`, a number or, but for an issue, the name of a tag or a branch: gh puts it into a route as it stands, and
    /// takes one that looks like an address for a link.
    fn named(word: String, names: Names) -> Result<String, NoRead> {
        let number = NUMBER.is_match(&word);
        let named = match names {
            Names::Issue => number,
            _ => number || Steps(&word).name_a_ref(),
        };
        named.then_some(word.clone()).ok_or(NoRead::Strange(word))
    }

    fn no_flag(&self, flag: &str) -> NoRead {
        NoRead::Flag {
            command: self.form.name(),
            flag: flag.to_owned(),
        }
    }

    /// Takes the flag `arg`, its value from `rest` where none is attached. Short flags in a run are refused, but for one
    /// with its value attached.
    fn flag<'a>(&mut self, arg: &str, rest: &mut impl Iterator<Item = &'a String>) -> Result<(), NoRead> {
        let (flag, attached) = match arg.strip_prefix("--") {
            Some(long) => {
                let (name, value) = long
                    .split_once('=')
                    .map_or((long, None), |(name, value)| (name, Some(value)));
                (self.form.flag(|(_, long, _)| *long == name), value)
            }
            None => {
                let mut run = arg.chars();
                let short = run.nth(1);
                let value = run.as_str();
                let value = value
                    .strip_prefix('=')
                    .or(Some(value).filter(|value| !value.is_empty()));
                (self.form.flag(|(name, ..)| name.is_some() && *name == short), value)
            }
        };
        let (_, name, takes) = flag.ok_or_else(|| self.no_flag(arg))?;
        let value = match (takes, attached) {
            (Takes::Nothing, None) => None,
            (Takes::Nothing, Some(_)) => return Err(self.no_flag(arg)),
            (_, Some(value)) => Some(value.to_owned()),
            (_, None) => Some(rest.next().cloned().ok_or_else(|| self.no_flag(arg))?),
        };
        if let Some(value) = &value
            && !takes.accepts(value)
        {
            return Err(NoRead::Value {
                flag: name,
                value: value.clone(),
            });
        }
        self.flags.push((name, value));
        Ok(())
    }
}

impl Takes {
    /// Whether `value` may be the flag's.
    fn accepts(self, value: &str) -> bool {
        match self {
            Takes::Nothing => false,
            Takes::Text => true,
            Takes::Filter => !LEAVES.is_match(value),
            Takes::Header => {
                let name = value.split_once(':').map(|(name, _)| name.trim().to_ascii_lowercase());
                name.is_some_and(|name| HEADERS.contains(&name.as_str())) && !value.contains(char::is_control)
            }
            Takes::Method => value == "GET",
            Takes::Limit => value.parse::<usize>().is_ok_and(|limit| (1..=MOST).contains(&limit)),
            Takes::Branch => Steps(value).name_a_ref(),
        }
    }
}

/// Why the daemon gives no answer to a read.
#[derive(Debug, Error)]
pub enum ReadError {
    /// The member's reads of the hour are used up.
    #[error(
        "your {READS} reads on the owner's GitHub login in an hour are used up, which merges and approvals share; the next \
         one runs at {0}. Ask for many at once with `gh pr list --json`, and let `co` tell you of checks and reviews"
    )]
    Spent(Timestamp),
    /// As many of the member's reads run as may at once.
    #[error("{AT_ONCE} of your reads on the owner's GitHub login run at once already: wait for one to end")]
    AtOnce,
    /// What is left of the login's limit is for merges and approvals.
    #[error(
        "the owner's GitHub login has fewer than {RESERVE} calls left, which merges and approvals need: members read \
         on it again from {0}"
    )]
    Reserved(Timestamp),
    /// The company's App is not on the account, and the repository is not public.
    #[error("{0} is no public repository, and the company's App is not on its account")]
    Private(Repo),
    /// GitHub did not say whether the repository is public.
    #[error("whether {0} is a public repository is not known, so another try may bring it: {1}")]
    Unseen(Repo, String),
    /// The company's App is not on the account.
    #[error("the company's App is not on the account {0}")]
    Outside(String),
    /// gh did not run to its end.
    #[error(transparent)]
    Run(#[from] RunError),
    /// gh printed something else than text, or too much.
    #[error("the answer is no text of at most {LONGEST} bytes, and the daemon gives nothing else")]
    NoText,
}

impl Refuses for ReadError {}

impl ReadError {
    /// Whether the member has no read left for now, whatever it reads.
    pub fn spent(&self) -> bool {
        matches!(self, ReadError::Spent(_) | ReadError::AtOnce | ReadError::Reserved(_))
    }
}

/// The reads of a member.
#[derive(Debug, Default)]
struct Spent {
    /// When those of the last hour began, the oldest first.
    began: VecDeque<Timestamp>,
    /// How many run now.
    running: usize,
}

/// A read that runs, until it is dropped.
#[derive(Debug)]
pub struct Running<'a> {
    members: &'a Mutex<HashMap<String, Spent>>,
    member: &'a str,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        if let Some(spent) = self.members.lock().whole().get_mut(self.member) {
            spent.running = spent.running.saturating_sub(1);
        }
    }
}

/// What runs the reads, how many each member had, and which repositories are public.
#[derive(Debug)]
pub struct OwnersGh<R, C> {
    /// What starts gh.
    runner: R,
    /// What tells the time.
    clock: C,
    /// The real gh.
    gh: PathBuf,
    /// The home that holds the owner's login.
    home: PathBuf,
    members: Mutex<HashMap<String, Spent>>,
    /// When each repository outside the App's accounts was seen to be public.
    public: Mutex<HashMap<Repo, Timestamp>>,
    /// The login's limit, and when GitHub told it.
    left: Mutex<Option<(Timestamp, Limits)>>,
}

/// GitHub's two limits of the login.
#[derive(Clone, Copy, Debug, Deserialize)]
struct Limits {
    /// Of the REST API.
    core: Limit,
    /// Of GraphQL.
    graphql: Limit,
}

/// One of them.
#[derive(Clone, Copy, Debug, Deserialize)]
struct Limit {
    remaining: u32,
    /// When it is whole again, in seconds since 1970.
    reset: i64,
}

impl<R: CommandRunner, C: Clock> OwnersGh<R, C> {
    /// What `runner` runs `gh` with on the login in `home`, by the time of `clock`.
    pub fn of(runner: R, clock: C, gh: PathBuf, home: PathBuf) -> OwnersGh<R, C> {
        OwnersGh {
            runner,
            clock,
            gh,
            home,
            members: Mutex::default(),
            public: Mutex::default(),
            left: Mutex::default(),
        }
    }

    /// What gh prints for `read`, which `member` asks; `installed` tells whether the company's App is on an account.
    pub fn read(&self, member: &str, read: &Read, installed: impl Fn(&str) -> bool) -> Result<Shown, ReadError> {
        let running = self.spend(member, read.counts())?;
        if *read.whose() != Of::Nobody {
            self.leaves_enough()?;
        }
        match read.whose() {
            Of::Nobody => {}
            Of::Account(account) if installed(account) => {}
            Of::Account(account) => return Err(ReadError::Outside(account.clone())),
            Of::Repo(repo) => self.shows(repo, &installed)?,
        }
        let shown = self.run(read.args());
        drop(running);
        shown
    }

    /// Counts `reads` more of `member`, which show `repos` and run until the answer is dropped, where [`OwnersGh::read`]
    /// would read each of them.
    pub fn allow<'a>(
        &'a self,
        member: &'a str,
        reads: usize,
        repos: &[&Repo],
        installed: impl Fn(&str) -> bool,
    ) -> Result<Running<'a>, ReadError> {
        let running = self.spend(member, reads)?;
        self.leaves_enough()?;
        for repo in repos {
            self.shows(repo, &installed)?;
        }
        Ok(running)
    }

    /// An error unless a member may read `repo`: the App is on its account, or everybody may.
    fn shows(&self, repo: &Repo, installed: &impl Fn(&str) -> bool) -> Result<(), ReadError> {
        match installed(repo.owner()) || self.is_public(repo)? {
            true => Ok(()),
            false => Err(ReadError::Private(repo.clone())),
        }
    }

    /// Counts `reads` more of `member`, where the hour has room for them and fewer than [`AT_ONCE`] run.
    fn spend<'a>(&'a self, member: &'a str, reads: usize) -> Result<Running<'a>, ReadError> {
        let now = self.clock.now();
        let mut members = self.members.lock().whole();
        members.retain(|_, spent| {
            while spent.began.front().is_some_and(|at| now.duration_since(*at) >= HOUR) {
                spent.began.pop_front();
            }
            spent.running > 0 || !spent.began.is_empty()
        });
        let spent = members.entry(member.to_owned()).or_default();
        if spent.running >= AT_ONCE {
            return Err(ReadError::AtOnce);
        }
        let over = (spent.began.len() + reads).saturating_sub(READS);
        if let Some(last) = over.checked_sub(1) {
            let frees = spent.began.get(last).copied().unwrap_or(now);
            return Err(ReadError::Spent(frees + HOUR));
        }
        spent.began.extend(iter::repeat_n(now, reads));
        spent.running += 1;
        Ok(Running {
            members: &self.members,
            member,
        })
    }

    /// Refuses where less than [`RESERVE`] is left of a limit of the login, as GitHub told it within [`TOLD`]. The look
    /// itself counts against none; where it fails, GitHub's own limit holds.
    fn leaves_enough(&self) -> Result<(), ReadError> {
        let now = self.clock.now();
        // Held through the look, so that reads side by side take one.
        let mut left = self.left.lock().whole();
        let known = left.filter(|(at, _)| now.duration_since(*at) < TOLD);
        let limits = match known {
            Some((_, limits)) => limits,
            None => {
                let ask = ["api", "--method=GET", "--jq=.resources", "--", "rate_limit"].map(str::to_owned);
                let told = self.run(ask.into())?;
                let Ok(limits) = serde_json::from_str::<Limits>(&told.out) else {
                    return Ok(());
                };
                *left = Some((now, limits));
                limits
            }
        };
        drop(left);
        let spent = [limits.core, limits.graphql]
            .into_iter()
            .filter(|limit| limit.remaining < RESERVE)
            .map(|limit| limit.reset)
            .max();
        match spent.map(Timestamp::from_second) {
            Some(Ok(reset)) if reset > now => Err(ReadError::Reserved(reset)),
            _ => Ok(()),
        }
    }

    /// Whether everybody may read `repo`, as GitHub said within the last hour.
    fn is_public(&self, repo: &Repo) -> Result<bool, ReadError> {
        let now = self.clock.now();
        let known = self.public.lock().whole().get(repo).copied();
        if known.is_some_and(|at| now.duration_since(at) < HOUR) {
            return Ok(true);
        }
        let route = format!("repos/{repo}");
        let ask = ["api", "--method=GET", "--jq=.visibility", "--", &route].map(str::to_owned);
        let told = self.run(ask.into())?;
        let public = match told.code {
            0 => told.out.trim() == "public",
            _ if told.err.contains("HTTP 404") => false,
            _ => return Err(ReadError::Unseen(repo.clone(), told.err.trim().to_owned())),
        };
        let mut known = self.public.lock().whole();
        known.retain(|_, at| now.duration_since(*at) < HOUR);
        if public {
            known.insert(repo.clone(), now);
        }
        Ok(public)
    }

    /// What gh prints for `args`.
    fn run(&self, args: Vec<String>) -> Result<Shown, ReadError> {
        let argv = iter::once(self.gh.display().to_string()).chain(args);
        let command = Command::new(argv, DEADLINE).cwd(FOLDER).env(self.env()).guest(LONGEST);
        let done = self.runner.run(&command)?;
        let text = |bytes: Vec<u8>| match u64::try_from(bytes.len()) {
            Ok(length) if length < LONGEST => String::from_utf8(bytes).map_err(|_| ReadError::NoText),
            _ => Err(ReadError::NoText),
        };
        Ok(Shown {
            out: text(done.stdout)?,
            err: text(done.stderr)?,
            code: done.code.and_then(|code| u8::try_from(code).ok()).unwrap_or(1),
        })
    }

    /// gh's whole environment. `--jq` prints any of it to the member, so it holds nothing secret, a token least of all: gh
    /// takes the login from its file.
    fn env(&self) -> Env {
        let home = self.home.clone().into_os_string();
        let own = Env([("HOME".into(), home), ("PATH".into(), PATH.into())].into());
        let mut env = own.for_gh(None);
        let fixed = [("GH_HOST", "github.com"), ("GH_NO_UPDATE_NOTIFIER", "1")];
        env.0.extend(fixed.map(|(name, value)| (name.into(), value.into())));
        env
    }
}
