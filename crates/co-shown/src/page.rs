//! `page.toml`: what the owner's page never shows, the one judge of a text on its way there, the page's look, the file
//! that keeps the builds quiet, and the address the page is served at.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    hash::{
        DefaultHasher,
        Hash,
        Hasher,
    },
    ops::Range,
    path::PathBuf,
    str::FromStr,
    sync::{
        Arc,
        LazyLock,
        Mutex,
    },
};

use co_core::{
    Approvals,
    AsSeen,
    Build,
    ConfigError,
    DecisionId,
    Orbit,
    Positions,
    PullRequestRef,
    Refusal,
    Repo,
    Switches,
    TaskId,
    Whole as _,
    from_text,
    pattern,
};
use regex::{
    Error as RegexError,
    Regex,
    RegexSet,
    SetMatches,
    escape,
};
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::line::Held;

mod answers;
mod shapes;
mod sign_in;
mod site;
mod speech;

use answers::{
    Answers,
    Judged,
};
use shapes::Shapes;
pub use sign_in::{
    HttpsAddress,
    Identity,
    Provider,
    Shows,
    SignIn,
};
pub use site::{
    HeaderName,
    ProxyHeaders,
    Site,
    SiteError,
    SiteName,
};
pub use speech::Speech;

/// The file's name in the build folder.
const FILE: &str = "page.toml";
/// No letter or digit before what follows.
const START: &str = "(?:^|[^A-Za-z0-9])";
/// No digit after a number.
const END: &str = "(?:[^0-9]|$)";
/// No letter or digit after a word.
const STOP: &str = "(?:[^A-Za-z0-9]|$)";
/// What may stand between a repository, the word and the number.
const GAP: &str = "[^A-Za-z0-9]";
/// The words for a pull request, a command on one too; GitHub opens one under `issues/` as well.
const PR: &str = r"(?:pull requests?|prs?|pulls?|issues?)(?:\s(?:view|diff|checks|checkout|review|comment|edit|ready|merge|close|reopen))?";
/// The numbers of a list before the one looked for: `69, 70`, `#69 and #70`.
const BEFORE: &str = r"(?:#?[0-9]+(?:\s?[,/&+]\s?|\s)(?:(?:and|or)\s)?)*#?";
/// The numbers of a list after it.
const AFTER: &str = r"(?:(?:\s?[,/&+]\s?|\s)(?:(?:and|or)\s)?#?[0-9]+)*";

/// The tasks of a list before the one looked for: `T-0007, 0008`, `T-0007/8`, `tasks 7 and 8`.
const EARLIER: &str = r"(?:[0-9]+(?:\s?[,/&+]\s?(?:(?:and|or)\s)?|\s(?:and|or)\s)#?)*";
/// The first and the last task of a range: `T-0007..T-0009`, `tasks 7 to 9`. A date after an id is none.
static RANGE: LazyLock<Regex> = pattern!(
    r"(?i)(?:^|[^a-z0-9])t(?:asks?[^a-z0-9]{0,3}|[^a-z0-9\s]?)([0-9]+)(?:(?:\.{2,3}|[…–—-]|\s(?:to|through|until)\s)(?:t[^a-z0-9\s]?)?|\s(?:\.{2,3}|[…–—-])\st[^a-z0-9\s]?)([0-9]+)(?:[^0-9-]|$)"
);

/// `page.toml`, which a company without the owner's page does not have.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageFile {
    unnamed: Vec<Unnamed>,
    /// The file among the tasks that lists the owner's wishes.
    wishes: Option<String>,
    /// What somebody's name stands beside: a word, `x`, or a site, `x.example`.
    #[serde(default)]
    platforms: Vec<String>,
    #[serde(default)]
    creatures: BTreeMap<String, String>,
    #[serde(default)]
    sigils: BTreeMap<String, String>,
    #[serde(default)]
    orbits: BTreeMap<Orbit, String>,
    /// The file that keeps this machine's builds quiet while it stands.
    quiet: Option<String>,
    /// Where the report of the pinned versions is; none for a company without one.
    versions: Option<VersionsReport>,
    /// Where the page stands and who opens it; none for a company that serves none.
    site: Option<Site>,
    /// The headers of the proxy before the page, for `co page door`; none where nobody named them.
    proxy: Option<ProxyHeaders>,
    /// The program behind the page's microphone; none for a page without one.
    speech: Option<Speech>,
    /// The member or the role that is told of a fault the page met; without one it stands in the page's log alone.
    stumbles: Option<String>,
}

impl Switches for PageFile {
    fn switches(&self) -> Positions {
        let PageFile {
            site,
            unnamed: _,
            wishes: _,
            platforms: _,
            creatures: _,
            sigils: _,
            orbits: _,
            quiet: _,
            versions: _,
            proxy: _,
            speech: _,
            stumbles: _,
        } = self;
        let sign_in = site.as_ref().and_then(|site| site.sign_in.as_ref());
        let is_on = sign_in.is_some_and(|sign_in| !sign_in.providers.is_empty());
        vec![("site.sign_in.providers".to_owned(), is_on.into())]
    }
}

impl PageFile {
    /// The file in `build`.
    pub fn of(build: &Build) -> Result<PageFile, ConfigError> {
        build.read(FILE)
    }

    /// Where the file lies, whether it is there or not.
    pub fn path(build: &Build) -> PathBuf {
        build.path().join(FILE)
    }

    /// The file that lists what the owner wished for, by its path among the tasks; none where it names none.
    pub fn wishes(build: &Build) -> Result<Option<String>, ConfigError> {
        Ok(PageFile::of(build)?.wishes)
    }

    /// Whom a fault that the page met is told; none where it names nobody.
    pub fn stumbles(build: &Build) -> Result<Option<String>, ConfigError> {
        Ok(PageFile::of(build)?.stumbles)
    }

    /// The file that keeps this machine's builds quiet while it stands; none where it names none, and without
    /// `page.toml`.
    pub fn quiet(build: &Build) -> Result<Option<PathBuf>, ConfigError> {
        let page: Option<PageFile> = build.read_if_there(FILE)?;
        page.and_then(|page| page.quiet)
            .map(Build::expanded)
            .transpose()
    }
}

/// How the owner's page draws and names the company, as `page.toml` says; what it leaves out, the page draws and names
/// its own way.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PageLook {
    /// The kind of creature the members of a role are, by role: a word the page looks up in its own list.
    pub creatures: BTreeMap<String, String>,
    /// The emblem that stands for a role, by role: a word of the page's own list too.
    pub sigils: BTreeMap<String, String>,
    /// What an orbit is called.
    pub orbits: BTreeMap<Orbit, String>,
}

impl PageLook {
    /// The look as `page.toml` says; a creature or an emblem for a role `roles.toml` lacks is refused.
    pub fn of(build: &Build) -> Result<PageLook, ConfigError> {
        let known: Vec<String> = build.role_settings()?.into_keys().collect();
        let file = PageFile::of(build)?;
        for (table, what) in [
            (&file.creatures, "role in page.toml's creatures"),
            (&file.sigils, "role in page.toml's sigils"),
        ] {
            let named: Vec<String> = table
                .keys()
                .filter(|role| !known.contains(role))
                .cloned()
                .collect();
            if !named.is_empty() {
                return Err(ConfigError::Unknown { what, named, known });
            }
        }
        Ok(PageLook {
            creatures: file.creatures,
            sigils: file.sigils,
            orbits: file.orbits,
        })
    }
}

/// Where a repository's own check keeps its report of the versions pinned for the two places its images run at.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VersionsReport {
    /// The repository.
    pub repository: Repo,
    /// The check's workflow file.
    pub workflow: String,
    /// The artifact of its runs that holds the report.
    pub artifact: String,
    /// The two places, as the report names them.
    #[serde(default)]
    pub places: Places,
}

/// The two places that a repository pins versions for: the one that a new version reaches first, and the one after it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "[String; 2]")]
pub struct Places {
    /// The one that a new version reaches first.
    pub first: String,
    /// The one after it.
    pub second: String,
}

/// Two names of places that tell no two places apart.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("places names {0:?} and {1:?}, not two places")]
pub struct NoPlaces(String, String);

impl Default for Places {
    fn default() -> Places {
        Places {
            first: "testnet".to_owned(),
            second: "mainnet".to_owned(),
        }
    }
}

impl TryFrom<[String; 2]> for Places {
    type Error = NoPlaces;

    fn try_from([first, second]: [String; 2]) -> Result<Places, NoPlaces> {
        match first.trim().is_empty() || second.trim().is_empty() || first == second {
            true => Err(NoPlaces(first, second)),
            false => Ok(Places { first, second }),
        }
    }
}

impl VersionsReport {
    /// The report as `page.toml` names it; none where it names none.
    pub fn of(build: &Build) -> Result<Option<VersionsReport>, ConfigError> {
        Ok(PageFile::of(build)?.versions)
    }
}

/// One thing the page never shows, as `page.toml` spells it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(try_from = "String")]
pub enum Unnamed {
    /// A task, `T-0001`, with each pull request it links.
    Task(TaskId),
    /// A row of a task's plan, `T-0001/Name`.
    Row {
        /// The task.
        task: TaskId,
        /// The row's id, the first word of its label.
        row: String,
    },
    /// One of the owner's decisions, with a task it stands in, `T-0001/P-0001`.
    Decision {
        /// The task.
        task: TaskId,
        /// The decision.
        id: DecisionId,
    },
    /// A pull request, by its link.
    PullRequest(PullRequestRef),
}

/// A text that is no entry of the list.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "{0:?} is no task (T-0001), row (T-0001/Name), decision (T-0001/P-0001) or pull request link"
)]
pub struct UnnamedError(String);

impl FromStr for Unnamed {
    type Err = UnnamedError;

    fn from_str(text: &str) -> Result<Unnamed, UnnamedError> {
        let error = || UnnamedError(text.to_owned());
        if text.starts_with("https:") {
            return text.parse().map(Unnamed::PullRequest).map_err(|_| error());
        }
        let (task, inside) = match text.split_once('/') {
            Some((task, inside)) => (task, Some(inside)),
            None => (text, None),
        };
        let task: TaskId = task.parse().map_err(|_| error())?;
        let Some(inside) = inside else {
            return Ok(Unnamed::Task(task));
        };
        if let Ok(id) = inside.parse::<DecisionId>() {
            return Ok(Unnamed::Decision { task, id });
        }
        if inside.is_empty() || inside.contains(char::is_whitespace) {
            return Err(error());
        }
        let row = inside.to_owned();
        Ok(Unnamed::Row { task, row })
    }
}

from_text!(Unnamed);

impl fmt::Display for Unnamed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Unnamed::Task(task) => write!(f, "{task}"),
            Unnamed::Row { task, row } => write!(f, "{task}/{row}"),
            Unnamed::Decision { task, id } => write!(f, "{task}/{id}"),
            Unnamed::PullRequest(pr) => write!(f, "{pr}"),
        }
    }
}

impl Unnamed {
    /// The task it is, or stands in; a pull request has none of its own.
    pub fn task(&self) -> Option<&TaskId> {
        match self {
            Unnamed::Task(task)
            | Unnamed::Row { task, .. }
            | Unnamed::Decision { task, .. } => Some(task),
            Unnamed::PullRequest(_) => None,
        }
    }

    /// Whether its task, of which the store holds `held`, still has it.
    fn stands_in(&self, held: &Stored) -> bool {
        match self {
            Unnamed::Task(_) | Unnamed::PullRequest(_) => true,
            Unnamed::Row { row, .. } => held.rows.contains(row),
            Unnamed::Decision { id, .. } => held.decisions.contains(id),
        }
    }
}

/// What the store holds of a task on the list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Stored {
    /// Each pull request it ever linked.
    pub prs: Vec<PullRequestRef>,
    /// The id of each row of its plan, a closed one's too.
    pub rows: BTreeSet<String>,
    /// Each decision of the list that stands in it.
    pub decisions: BTreeSet<DecisionId>,
}

/// The list as `page.toml` holds it. It judges nothing yet: [`PageList::screen`] first reads what the store holds of
/// its tasks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageList {
    entries: Vec<Unnamed>,
    platforms: Vec<String>,
}

impl PageList {
    /// The list as `page.toml` holds it. Without the file this refuses, so that no answer goes out unjudged.
    pub fn of(build: &Build) -> Result<PageList, ConfigError> {
        let file = PageFile::of(build)?;
        Ok(PageList {
            entries: file.unnamed,
            platforms: file.platforms,
        })
    }

    /// Its entries, in the file's order.
    pub fn entries(&self) -> &[Unnamed] {
        &self.entries
    }

    /// The judge of what the page shows: `stored` is what the store holds of each task its entries name, with no entry
    /// for a task it has not, and `approvals` says what a credential looks like.
    ///
    /// A task on the list brings each pull request it links. A row or a decision its task does not hold hides that whole
    /// task: it may stand there under a new name.
    pub fn screen(
        &self,
        stored: &BTreeMap<TaskId, Stored>,
        approvals: Approvals,
    ) -> Result<PageScreen, ConfigError> {
        let mut hidden = Hidden::default();
        let mut missing = Vec::new();
        for entry in &self.entries {
            hidden.add(entry);
            let Some(task) = entry.task() else { continue };
            let held = stored.get(task);
            let found = held.is_some_and(|held| entry.stands_in(held));
            if found && !matches!(entry, Unnamed::Task(_)) {
                continue;
            }
            hidden.add(&Unnamed::Task(task.clone()));
            for pr in held.into_iter().flat_map(|held| &held.prs) {
                hidden
                    .linked
                    .entry(pr.repo.clone())
                    .or_default()
                    .insert(pr.number);
            }
            if !found {
                missing.push(entry.clone());
            }
        }
        let refused = |key: &str, source| ConfigError::Pattern {
            place: format!("{FILE}: {key}"),
            source,
        };
        let shapes =
            Shapes::of(&self.platforms).map_err(|source| refused("platforms", source))?;
        let numbers = hidden
            .tasks
            .iter()
            .filter_map(|task| task.number().parse().ok());
        let tasks = numbers.collect();
        let (patterns, names) = hidden
            .patterns()
            .map_err(|source| refused("unnamed", source))?;
        Ok(PageScreen {
            patterns,
            names,
            tasks,
            missing,
            approvals,
            shapes,
            tally: Arc::default(),
            named: Arc::default(),
            held: Arc::default(),
        })
    }
}

/// One way to name an entry: a record does so where each pattern of `at` matches one of its texts.
#[derive(Clone, Debug)]
struct Name {
    at: Range<usize>,
    /// The repository whose records alone name it so.
    within: Option<Repo>,
}

/// What a list hides, as it is gathered.
#[derive(Default)]
struct Hidden {
    tasks: BTreeSet<TaskId>,
    rows: Vec<(TaskId, String)>,
    decisions: BTreeSet<DecisionId>,
    /// The pull requests on the list itself.
    prs: BTreeSet<PullRequestRef>,
    /// The numbers of those its tasks link, by repository: one pattern holds them all, so the set of patterns stays
    /// small.
    linked: BTreeMap<Repo, BTreeSet<u64>>,
}

impl Hidden {
    fn add(&mut self, entry: &Unnamed) {
        match entry {
            Unnamed::Task(task) => {
                self.tasks.insert(task.clone());
            }
            Unnamed::Row { task, row } => self.rows.push((task.clone(), row.clone())),
            Unnamed::Decision { id, .. } => {
                self.decisions.insert(*id);
            }
            Unnamed::PullRequest(pr) => {
                self.prs.insert(pr.clone());
            }
        }
    }

    /// Every pattern, and which of them name an entry.
    fn patterns(self) -> Result<(RegexSet, Vec<Name>), RegexError> {
        let mut patterns = Vec::new();
        let mut names = Vec::new();
        let mut name = |all: Vec<String>, within: Option<Repo>| {
            let start = patterns.len();
            patterns.extend(all);
            let at = start..patterns.len();
            names.push(Name { at, within });
        };
        for task in &self.tasks {
            name(vec![Hidden::task(task)], None);
        }
        for (task, row) in &self.rows {
            // A row's word alone could be any word.
            let word = format!("(?i){START}{}{STOP}", escape(row));
            name(vec![Hidden::task(task), word], None);
        }
        for id in &self.decisions {
            let id = id.to_string();
            let number = id.trim_start_matches(['P', '-', '0']);
            name(
                vec![format!("(?i){START}{}{END}", Hidden::id('p', number))],
                None,
            );
        }
        for PullRequestRef { repo, number } in self.prs {
            // The list names few of them, so its repository and its number, anywhere in a record, are enough.
            let of = format!(
                "(?i)(?:^|[^A-Za-z0-9_.-]){}(?:[^A-Za-z0-9_-]|$)",
                escape(repo.name())
            );
            let number = format!("(?i){START}(?:{PR}{GAP}{{0,3}})?0*{number}{STOP}");
            name(vec![of, number.clone()], None);
            name(vec![number], Some(repo));
        }
        for (repo, numbers) in self.linked {
            let numbers: Vec<String> = numbers.iter().map(u64::to_string).collect();
            let number = format!("{BEFORE}0*(?:{})", numbers.join("|"));
            let of = escape(repo.name());
            let after = format!(
                "(?i)(?:^|[^A-Za-z0-9_.-]){of}(?:['’]s)?{GAP}{{1,3}}(?:{PR}{GAP}{{0,3}})?{number}{END}"
            );
            name(vec![after], None);
            let before = format!(
                "(?i){START}{PR}{GAP}{{0,3}}{number}{AFTER}{GAP}{{1,3}}(?:(?:of|in|on|at|for|repo|R){GAP})?\
                 (?:[A-Za-z0-9_.-]+/)?{GAP}?{of}(?:[^A-Za-z0-9_-]|$)"
            );
            name(vec![before], None);
            let bare =
                format!("(?i)(?:^|[^A-Za-z0-9_.-])(?:#|{PR}{GAP}{{0,3}}){number}{END}");
            name(vec![bare], Some(repo));
        }
        Ok((RegexSet::new(patterns)?, names))
    }

    /// A task by its id, by the word and its number, or as its folders and branches spell it, `t8`, `t8-fix`.
    fn task(task: &TaskId) -> String {
        let number = task.number();
        format!(
            "(?i){START}(?:{}|tasks?{GAP}{{0,3}}{EARLIER}0*{number}){END}",
            Hidden::id('t', &format!("{EARLIER}0*{number}"))
        )
    }

    /// The number of an id after its letter: `t8`, `T-0008`, `T 0008`; `t 8` alone is the end of a word and a number.
    fn id(letter: char, number: &str) -> String {
        format!(r"{letter}(?:[^A-Za-z0-9\s]?0*|\s0+){number}")
    }
}

/// The judge of what the owner's page shows. A record that names what is unnamed stays out whole; a text that holds a
/// credential, or says by its shape who somebody is, leaves its field empty.
#[derive(Clone, Debug)]
pub struct PageScreen {
    patterns: RegexSet,
    names: Vec<Name>,
    /// The numbers of the hidden tasks, which a range names without spelling them.
    tasks: Vec<u64>,
    missing: Vec<Unnamed>,
    approvals: Approvals,
    shapes: Shapes,
    tally: Arc<Tally>,
    /// What it said to [`PageScreen::names`].
    named: Arc<Answers<bool>>,
    /// What it said to [`PageScreen::held`].
    held: Arc<Answers<Option<Held>>>,
}

/// The texts held so far by what holds them, each as its hash: a page asks for the same text again and again.
#[derive(Debug, Default)]
struct Tally(Mutex<BTreeMap<Held, BTreeSet<u64>>>);

impl Tally {
    /// Counts `text` once, and logs how many its kind has, without a word of it.
    fn count(&self, held: Held, text: &str) {
        let mut hash = DefaultHasher::new();
        text.hash(&mut hash);
        let mut counts = self.0.lock().whole();
        let texts = counts.entry(held).or_default();
        if texts.insert(hash.finish()) {
            tracing::info!(kind = %held, texts = texts.len(), "held back from the owner's page");
        }
    }
}

impl PageScreen {
    /// Whether a record names what the page never shows, with marks no reader sees inside it too. `texts` are all its
    /// fields, ids and links as well as members' words: a row is named by its task in one and its id in another.
    /// `repos` are those of the record's task: a bare `#7` there is a pull request of one of them.
    pub fn names<'t>(
        &self,
        texts: impl IntoIterator<Item = &'t str>,
        repos: &[Repo],
    ) -> bool {
        let texts: Vec<&str> = texts.into_iter().collect();
        self.named.of(Judged::of(&texts, repos), || {
            self.judge_names(&texts, repos)
        })
    }

    fn judge_names(&self, texts: &[&str], repos: &[Repo]) -> bool {
        let mut found: Vec<SetMatches> = Vec::new();
        for text in texts.iter().copied().flat_map(AsSeen::readings) {
            if self.in_range(&text) {
                return true;
            }
            found.extend(
                Some(self.patterns.matches(&text)).filter(SetMatches::matched_any),
            );
        }
        self.names.iter().any(|name| {
            name.within.as_ref().is_none_or(|repo| repos.contains(repo))
                && name
                    .at
                    .clone()
                    .all(|at| found.iter().any(|text| text.matched(at)))
        })
    }

    /// Whether a hidden task lies in a range `text` names.
    fn in_range(&self, text: &str) -> bool {
        RANGE.captures_iter(text).any(|range| {
            let (Ok(first), Ok(last)) =
                (range[1].parse::<u64>(), range[2].parse::<u64>())
            else {
                return false;
            };
            self.tasks.iter().any(|task| (first..=last).contains(task))
        })
    }

    /// What holds `text` back from the page, counted by its kind.
    pub(crate) fn held(&self, text: &str, repos: &[Repo]) -> Option<Held> {
        self.held
            .of(Judged::of(&[text], repos), || self.judge_held(text, repos))
    }

    fn judge_held(&self, text: &str, repos: &[Repo]) -> Option<Held> {
        let held = if self.judge_names(&[text], repos) {
            Held::Unnamed
        } else if text
            .readings()
            .any(|text| self.approvals.note_secret(&text).is_some())
        {
            Held::Secret
        } else {
            text.readings().find_map(|text| self.shapes.found(&text))?
        };
        self.tally.count(held, text);
        Some(held)
    }

    /// The entries the store holds nothing for, whose tasks are hidden whole: the manager puts them right.
    pub fn missing(&self) -> &[Unnamed] {
        &self.missing
    }
}

/// Where the page's routes get the judge of what they answer.
pub trait Screens: Send + Sync {
    /// The judge as the list and the store stand now, the same one while neither changed. Refused where either does not
    /// read: nothing goes out unjudged. It reads the staff itself, so an ask from inside a read of the staff would wait
    /// for itself for good: ask for the judge first.
    fn screen(&self) -> Result<Arc<PageScreen>, Refusal>;
}
