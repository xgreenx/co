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
pub const ANSWER: Duration = DEADLINE
    .saturating_add(LOOK)
    .saturating_mul(2)
    .saturating_add(Duration::from_secs(5));
/// How long the daemon's own looks may take: at the login's limit, and whether a repository is public.
const LOOK: Duration = Duration::from_secs(15);
/// The entries of a page.
const PAGE: usize = 100;
/// The most entries a list gives, and the most that all pages of a route give, a hundred on each.
pub const MOST: usize = 1000;
/// How long the login's limit is taken to stand as GitHub told it.
const TOLD: SignedDuration = SignedDuration::from_mins(1);
/// How many reads of a member run at once: each holds one of the daemon's connections. The next waits for a place.
pub const AT_ONCE: usize = 8;
/// The time that [`ReadLimits::an_hour`] counts in, and that a public repository is taken for public.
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
pub(crate) static NUMBER: LazyLock<Regex> = pattern!(r"^#?\d+$");

/// GitHub's link to the next page among the heads of an answer, its query alone.
static NEXT: LazyLock<Regex> = pattern!(r#"(?im)^link:.*?<https://api\.github\.com/[^>?]*\?([^>]*)>; rel="next""#);

/// A place in a route that gh fills in from its folder, which the daemon's gh has none of.
static FILLED: LazyLock<Regex> = pattern!(r"\{|:(?:owner|repo|branch)(?:[^a-z]|$)");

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

/// How much of the login's limit the members' reads may take: `[reads]` in `budget.toml`. GitHub gives the login 5,000
/// calls an hour, which merges and approvals share.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReadLimits {
    /// How many reads a member has in an hour, a list or a route's pages counted one by one.
    pub an_hour: usize,
    /// How many calls of the login's limit the members leave.
    pub left: u32,
    /// Whether a read past one of them is refused. Else it runs, and the member and a team lead hear of it.
    pub stops: bool,
}

impl ReadLimits {
    /// Refuses `over`, where the limits stop a read.
    fn judge(self, over: Option<Over>) -> Result<(), Over> {
        match over.filter(|_| self.stops) {
            Some(over) => Err(over),
            None => Ok(()),
        }
    }
}

impl Default for ReadLimits {
    fn default() -> ReadLimits {
        ReadLimits {
            an_hour: 1000,
            left: 1000,
            stops: false,
        }
    }
}

/// A limit that a member's read is past.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Error)]
pub enum Over {
    /// The member's own of the hour.
    #[error(
        "you are past the {an_hour} reads an hour that a member has on the owner's GitHub login, until {until}. Merges and \
         approvals share its limit: ask for many at once with `gh pr list --json`, and let `co` tell you of checks and reviews"
    )]
    Hour {
        /// The reads of an hour.
        an_hour: usize,
        /// When the next one fits.
        until: Timestamp,
    },
    /// What the members leave of the login's own.
    #[error(
        "the owner's GitHub login has fewer than {left} calls left until {until}, and merges and approvals need them: read \
         only what cannot wait"
    )]
    Left {
        /// The calls to leave.
        left: u32,
        /// When the login's limit is whole again.
        until: Timestamp,
    },
}

/// The daemon's answer to a read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Answered {
    /// gh ran.
    Shown(Shown),
    /// The member has no read left for now, and why; nor does its own gh run one.
    Spent(String),
    /// [`AT_ONCE`] of the member's reads run. The answer comes at once, so that who waits holds no connection.
    Full,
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
    /// The limit that the member's read is past, for the member.
    pub told: Option<String>,
}

/// A read that ran.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ran {
    /// What gh printed.
    pub shown: Shown,
    /// The limit it was past, where a team lead has not heard of this member within the hour.
    pub lead: Option<Over>,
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
    /// A header; none that asks for an answer that is no text.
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
    /// names neither a repository nor an account are refused, and so is an archive, which is no text.
    fn route(route: &str) -> Result<Of, NoRead> {
        let strange = || NoRead::Strange(route.to_owned());
        let path = route.split('?').next().unwrap_or_default();
        let path = path.strip_prefix('/').unwrap_or(path);
        if !Steps(path).stay()
            || FILLED.is_match(route)
            || route.contains(['#', '\\'])
            || route.contains(char::is_control)
        {
            return Err(strange());
        }
        let mut steps = path.split('/');
        match (steps.next(), steps.next(), steps.next(), steps.next()) {
            (Some("repos"), _, _, Some("tarball" | "zipball")) => Err(strange()),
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
                    (Of::Repo(folder()?), Some(Words::named(branch, form.names)?))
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

    /// What it counts as among a member's reads before it runs: the pages of a list, by the last limit, as gh takes it. A
    /// route's pages count one by one.
    fn counts(&self) -> usize {
        let limit = self.flags.iter().rfind(|(flag, _)| *flag == "limit");
        let limit = limit.and_then(|(_, value)| value.as_ref()?.parse::<usize>().ok());
        limit.map_or(1, |limit| limit.div_ceil(PAGE))
    }

    /// Whether it has the flag `name`.
    fn has(&self, name: &str) -> bool {
        self.flags.iter().any(|(flag, _)| *flag == name)
    }

    /// gh's arguments for one page of a route, with the heads of its answer: the first, or the one that `next` asks for,
    /// the query of GitHub's link to it.
    fn page(&self, next: Option<&str>) -> Vec<String> {
        let route = self.word.as_deref().unwrap_or_default();
        let (path, query) = route.split_once('?').unwrap_or((route, ""));
        let sized = |field: &str| field.starts_with("per_page=");
        let flags = self.flags.iter().filter(|(flag, value)| match *flag {
            "paginate" | "slurp" => false,
            "raw-field" => next.is_none() && !value.as_deref().is_some_and(sized),
            _ => true,
        });
        let query = next.map_or_else(
            || {
                let own = query.split('&').filter(|field| !field.is_empty() && !sized(field));
                own.map(str::to_owned)
                    .chain([format!("per_page={PAGE}")])
                    .collect::<Vec<_>>()
                    .join("&")
            },
            str::to_owned,
        );
        let one = Read {
            flags: flags.cloned().chain([("include", None)]).collect(),
            word: Some(format!("{path}?{query}")),
            ..self.clone()
        };
        one.args()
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
        // The pages are read one by one: a table over all of them and the heads of each have no form then.
        if has("paginate") && (has("template") || has("include")) {
            return Err(read.no_flag("--paginate and --template or --include"));
        }
        if has("slurp") && (has("jq") || !has("paginate")) {
            return Err(read.no_flag("--slurp without --paginate, or with --jq"));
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
                name.is_some_and(|name| HEADERS.contains(&name.as_str()))
                    && !value.contains(char::is_control)
                    && !value.to_ascii_lowercase().contains("octet-stream")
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
    /// The read is past a limit that stops it.
    #[error(transparent)]
    Over(#[from] Over),
    /// As many of the member's reads run as may at once.
    #[error("{AT_ONCE} of your reads on the owner's GitHub login run at once already")]
    AtOnce,
    /// The company's App is not on the account, and the repository is not public.
    #[error("{0} is no public repository, and the company's App is not on its account")]
    Private(Repo),
    /// GitHub did not say whether the repository is public.
    #[error("whether {0} is a public repository is not known, so another try may bring it: {1}")]
    Unseen(Repo, String),
    /// The company's App is not on the account.
    #[error("the company's App is not on the account {0}")]
    Outside(String),
    /// More pages than a read gives, or than it has time for.
    #[error(
        "there is more than the {MOST} entries that a read gives, or than it has time for: ask for a part of it, such as with `&page=2`"
    )]
    More,
    /// gh did not run to its end.
    #[error(transparent)]
    Run(#[from] RunError),
    /// gh printed something else than text, or too much.
    #[error("the answer is no text of at most {LONGEST} bytes, and the daemon gives nothing else")]
    NoText,
}

impl Refuses for ReadError {}

/// The reads of a member.
#[derive(Debug, Default)]
struct Spent {
    /// When those of the last hour began, the oldest first.
    began: VecDeque<Timestamp>,
    /// How many run now.
    running: usize,
    /// When a team lead last heard of them.
    told: Option<Timestamp>,
}

impl Spent {
    /// Drops the reads that began an hour before `now`.
    fn forget(&mut self, now: Timestamp) {
        while self.began.front().is_some_and(|at| now.duration_since(*at) >= HOUR) {
            self.began.pop_front();
        }
    }
}

/// One page of a route, as `gh api --include` prints it.
struct Page<'a> {
    /// What stands below the heads.
    body: &'a str,
    /// The query of GitHub's link to the page after it.
    next: Option<&'a str>,
}

impl<'a> Page<'a> {
    /// The page that `out` holds; one without heads is a body alone.
    fn of(out: &'a str) -> Page<'a> {
        let Some((heads, body)) = out
            .split_once("\r\n\r\n")
            .filter(|(heads, _)| heads.starts_with("HTTP/"))
        else {
            return Page { body: out, next: None };
        };
        let next = NEXT.captures(heads).and_then(|link| Some(link.get(1)?.as_str()));
        Page { body, next }
    }

    /// The pages `parts` of `read` in one, as gh prints them: lists as one list, anything else one after the other, and
    /// under `--slurp` a list of the pages.
    fn together(parts: &[String], read: &Read) -> String {
        if read.has("slurp") {
            return format!("[{}]", parts.join(","));
        }
        let lists = parts
            .iter()
            .map(|part| part.trim().strip_prefix('[')?.strip_suffix(']').map(str::trim));
        match lists.collect::<Option<Vec<_>>>().filter(|_| !read.has("jq")) {
            Some(lists) => {
                let filled: Vec<_> = lists.into_iter().filter(|list| !list.is_empty()).collect();
                format!("[{}]", filled.join(","))
            }
            None => parts.concat(),
        }
    }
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
    left: Mutex<Left>,
}

/// What is known of the login's limits.
#[derive(Clone, Copy, Debug, Default)]
struct Left {
    /// When GitHub was last asked, whatever came of it.
    asked: Option<Timestamp>,
    /// What it told last.
    limits: Option<Limits>,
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

    /// What gh prints for `read`, which `member` asks within `limits`; `installed` tells whether the company's App is on an
    /// account.
    pub fn read(
        &self,
        member: &str,
        read: &Read,
        limits: ReadLimits,
        installed: impl Fn(&str) -> bool,
    ) -> Result<Ran, ReadError> {
        let running = self.begin(member)?;
        let mut over = self.count(member, read.counts(), limits)?;
        if *read.whose() != Of::Nobody {
            over = over.or(self.leaves_enough(limits)?);
        }
        match read.whose() {
            Of::Nobody => {}
            Of::Account(account) if installed(account) => {}
            Of::Account(account) => return Err(ReadError::Outside(account.clone())),
            Of::Repo(repo) => self.shows(repo, &installed)?,
        }
        let shown = match read.has("paginate") {
            true => self.pages(member, read, limits, &mut over)?,
            false => self.run(read.args(), DEADLINE)?,
        };
        drop(running);
        Ok(Ran {
            shown: Shown {
                told: over.map(|over| over.to_string()),
                ..shown
            },
            lead: over.filter(|_| self.tells_lead(member)),
        })
    }

    /// Whether a team lead has not heard of `member` within the hour, and does now.
    pub fn tells_lead(&self, member: &str) -> bool {
        let now = self.clock.now();
        let mut members = self.members.lock().whole();
        let spent = members.entry(member.to_owned()).or_default();
        let tells = spent.told.is_none_or(|at| now.duration_since(at) >= HOUR);
        if tells {
            spent.told = Some(now);
        }
        tells
    }

    /// Lets a read of `member` that shows `repos` run until the answer is dropped, where [`OwnersGh::read`] would read
    /// each of them. Its calls count by [`OwnersGh::call`].
    pub fn allow<'a>(
        &'a self,
        member: &'a str,
        repos: &[&Repo],
        installed: impl Fn(&str) -> bool,
    ) -> Result<Running<'a>, ReadError> {
        let running = self.begin(member)?;
        for repo in repos {
            self.shows(repo, &installed)?;
        }
        Ok(running)
    }

    /// Counts one more call of `member` before it goes out, and tells the limit it is past; refused where that stops.
    pub fn call(&self, member: &str, limits: ReadLimits) -> Result<Option<Over>, ReadError> {
        let counted = self.count(member, 1, limits)?;
        Ok(counted.or(self.leaves_enough(limits)?))
    }

    /// An error unless a member may read `repo`: the App is on its account, or everybody may.
    fn shows(&self, repo: &Repo, installed: &impl Fn(&str) -> bool) -> Result<(), ReadError> {
        match installed(repo.owner()) || self.is_public(repo)? {
            true => Ok(()),
            false => Err(ReadError::Private(repo.clone())),
        }
    }

    /// All pages of `read`, a route, as gh puts them together, each counted before it is asked for.
    fn pages(
        &self,
        member: &str,
        read: &Read,
        limits: ReadLimits,
        over: &mut Option<Over>,
    ) -> Result<Shown, ReadError> {
        let ends = self.clock.now() + SignedDuration::from_secs(DEADLINE.as_secs().cast_signed());
        let mut parts = Vec::new();
        let mut next: Option<String> = None;
        loop {
            let shown = self.run(read.page(next.as_deref()), DEADLINE)?;
            let page = Page::of(&shown.out);
            if shown.code != 0 {
                return Ok(Shown {
                    out: page.body.to_owned(),
                    ..shown
                });
            }
            parts.push(page.body.to_owned());
            next = page.next.map(str::to_owned);
            if next.is_none() {
                return Ok(Shown {
                    out: Page::together(&parts, read),
                    ..shown
                });
            }
            if parts.len() >= MOST / PAGE || self.clock.now() >= ends {
                return Err(ReadError::More);
            }
            *over = over.or(self.call(member, limits)?);
        }
    }

    /// Lets one more read of `member` run, where fewer than [`AT_ONCE`] do.
    fn begin<'a>(&'a self, member: &'a str) -> Result<Running<'a>, ReadError> {
        let now = self.clock.now();
        let mut members = self.members.lock().whole();
        members.retain(|_, spent| {
            spent.forget(now);
            let told = spent.told.is_some_and(|at| now.duration_since(at) < HOUR);
            spent.running > 0 || told || !spent.began.is_empty()
        });
        let spent = members.entry(member.to_owned()).or_default();
        if spent.running >= AT_ONCE {
            return Err(ReadError::AtOnce);
        }
        spent.running += 1;
        Ok(Running {
            members: &self.members,
            member,
        })
    }

    /// Counts `reads` more of `member`, and tells where they are past the hour's; refused, and not counted, where that stops.
    fn count(&self, member: &str, reads: usize, limits: ReadLimits) -> Result<Option<Over>, ReadError> {
        let now = self.clock.now();
        let mut members = self.members.lock().whole();
        let spent = members.entry(member.to_owned()).or_default();
        spent.forget(now);
        let past = (spent.began.len() + reads).saturating_sub(limits.an_hour);
        let over = past.checked_sub(1).map(|last| Over::Hour {
            an_hour: limits.an_hour,
            until: spent.began.get(last).copied().unwrap_or(now) + HOUR,
        });
        limits.judge(over)?;
        spent.began.extend(iter::repeat_n(now, reads));
        Ok(over)
    }

    /// Tells where less than the members leave is left of a limit of the login, as GitHub told it last. It is asked once in
    /// [`TOLD`], which counts against none; where it does not tell, its own limit holds.
    fn leaves_enough(&self, limits: ReadLimits) -> Result<Option<Over>, ReadError> {
        let now = self.clock.now();
        let due = {
            let mut left = self.left.lock().whole();
            let due = left.asked.is_none_or(|at| now.duration_since(at) >= TOLD);
            if due {
                // Kept before the look, so that reads side by side take one, and wait for none that hangs.
                left.asked = Some(now);
            }
            due
        };
        if due {
            let ask = ["api", "--method=GET", "--jq=.resources", "--", "rate_limit"].map(str::to_owned);
            let told = self.run(ask.into(), LOOK).ok();
            let told = told.and_then(|told| serde_json::from_str::<Limits>(&told.out).ok());
            if let Some(limits) = told {
                self.left.lock().whole().limits = Some(limits);
            }
        }
        let known = self.left.lock().whole().limits;
        let short = known
            .into_iter()
            .flat_map(|known| [known.core, known.graphql])
            .filter(|limit| limit.remaining < limits.left)
            .filter_map(|limit| Timestamp::from_second(limit.reset).ok())
            .filter(|until| *until > now);
        let over = short.max().map(|until| Over::Left {
            left: limits.left,
            until,
        });
        limits.judge(over)?;
        Ok(over)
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
        let told = self.run(ask.into(), LOOK)?;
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

    /// What gh prints for `args` within `longest`.
    fn run(&self, args: Vec<String>, longest: Duration) -> Result<Shown, ReadError> {
        let argv = iter::once(self.gh.display().to_string()).chain(args);
        let command = Command::new(argv, longest).cwd(FOLDER).env(self.env()).guest(LONGEST);
        let done = self.runner.run(&command)?;
        let text = |bytes: Vec<u8>| match u64::try_from(bytes.len()) {
            Ok(length) if length < LONGEST => String::from_utf8(bytes).map_err(|_| ReadError::NoText),
            _ => Err(ReadError::NoText),
        };
        Ok(Shown {
            out: text(done.stdout)?,
            err: text(done.stderr)?,
            code: done.code.and_then(|code| u8::try_from(code).ok()).unwrap_or(1),
            told: None,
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
