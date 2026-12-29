//! The rows of a task's `plan.md` tables: each row's label, owner cell and state.

mod label;
mod one_row;
mod owner;
mod plain;
mod planned;
mod points;
mod shares;
mod stage;
mod state;
mod typed;
mod waits;

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    fmt,
    iter,
    sync::{
        LazyLock,
        OnceLock,
    },
};

use co_core::{
    Beginning as _,
    Cell as _,
    PassedOver,
    PullRequestRef,
    Repo,
    StaffLimits,
    TaskId,
    Work,
    pattern,
};
use indexmap::IndexMap;
use regex::Regex;

pub(crate) use label::sentences_of;
pub use label::{
    Label,
    unmarked,
};
pub use one_row::{
    NewCell,
    NewCellError,
    RowError,
};
use owner::OwnPart as _;
pub use owner::{
    NoOwner,
    OwnerCell,
};
pub use plain::Plain;
pub use planned::LastPlanned;
pub use points::{
    OffScale,
    Points,
};
use shares::SHARES;
pub use shares::{
    Share,
    ShareError,
};
pub use stage::{
    Lacks,
    Next,
    OwnerWords,
    Requested,
    RowRequest,
    Served,
    Stage,
    Stood,
};
pub use state::RowState;
pub use typed::{
    Typed,
    Untyped,
};
pub use waits::{
    Need,
    Needed,
    Outside,
    Stands,
    Wait,
    Waits,
    What,
};

use crate::{
    order::Subtask,
    spec::FeatureName,
    task::Take,
};

/// The `state` of a plan row whose work is over; any other value, an empty cell included, leaves it open.
const CLOSED: [&str; 2] = [DONE, DROPPED];
/// The `state` of a plan row whose work is in.
const DONE: &str = "done";
/// The `state` of a plan row nobody does.
pub const DROPPED: &str = "dropped";

/// A markdown table row, and the separator under its header.
static ROW: LazyLock<Regex> = pattern!(r"^\s*\|.*\|\s*$");
static RULE: LazyLock<Regex> = pattern!(r"^\s*\|[\s:|]*-[\s:|-]*\|\s*$");
/// A fenced code block's opening or closing line: its run of three or more backticks or tildes, which a closing line
/// matches in character and at least in length.
static FENCE: LazyLock<Regex> = pattern!(r"^\s{0,3}(`{3,}|~{3,})");
/// A row's name behind the words that say that its own row waits for it: `once Core has merged`.
static BEHIND: LazyLock<Regex> = pattern!(
    r"\b(?i:once|after|waits\s+for|wait\s+for)\s+(?:(?:the\s+)?row\s+)?`?(?P<row>[A-Z][\w-]*)"
);
/// A markdown link with its text, or a bare URL: it points at a repository without saying the row works in it.
static LINK: LazyLock<Regex> = pattern!(r"\[[^\]]*\]\([^)]*\)|<?https?://[^\s>]+>?");
/// A path or glob in a files cell, `build/co/task.py` or `docs/*.md`, or a file name with its extension.
static PATHS: LazyLock<Regex> = pattern!(r"[\w.*-]+(?:/[\w.*-]+)+|[\w-]+\.[A-Za-z]\w*");
/// What a files cell names in turn: a repository before its colon, `owner/name: ` or `name: `, else a path of [`PATHS`].
static IN_TURN: LazyLock<Regex> = pattern!(
    r"(?<repo>[\w.-]+(?:/[\w.-]+)?):(?:\s|$)|[\w.*-]+(?:/[\w.*-]+)+|[\w-]+\.[A-Za-z]\w*"
);
/// The end of the files cell of a row whose work is to read a request and to change nothing.
static READS_ALONE: LazyLock<Regex> = pattern!(r"(?i)\bnone, a review\s*$");
/// Parenthesised text in an owner cell, a note beside its owners.
static PARENS: LazyLock<Regex> = pattern!(r"\([^()]*\)");
/// The column that lists what a row waits for, each by its name alone.
const NEEDS: &str = "after";
/// The cells of a column of names that name nothing.
const NOTHING: [&str; 7] = ["", "-", "–", "—", "none", "any", "now"];
/// The column of how much work a row is.
const POINTS: &str = "points";
/// The column of what a row does, in plain words.
const WHAT: &str = "what";
/// The column of which features of its task a row serves.
pub(crate) const FEATURE: &str = "feature";
/// The columns that say when a row is worked on and how much it is, and nothing of what it builds.
const ORDERS: [&str; 5] = [NEEDS, POINTS, FEATURE, SHARES, "runs in parallel with"];
/// The columns of the files a row owns.
const FILES: [&str; 2] = ["files it owns", "files"];
/// A row's name that calls it a release or a report, whose own work starts once the others' is in.
static LAST: LazyLock<Regex> = pattern!(r"(?i)^\W*(?:release|report)\b");
/// The state of an open row somebody can work on or has in a pull request: `open` or a word for work that goes on, alone
/// or with the request's link.
static AT_WORK: LazyLock<Regex> = pattern!(
    r"(?i)^(?:(?:open|working|in work|in progress|(?:in )?review)(?:\s*\(.*https?://\S+/pull/\d.*)?)?$"
);
static ANY_WORD: LazyLock<Regex> = pattern!(r"\w");

/// A letter, digit or `_`, as a regex's `\w` reads one.
fn word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn name_char(c: char) -> bool {
    word(c) || c == '-'
}

fn path_char(c: char) -> bool {
    word(c) || matches!(c, '.' | '/' | '-')
}

/// Where `text` first holds `name` with no character of the kind `beside` on either side of it.
fn whole(text: &str, name: &str, beside: fn(char) -> bool) -> Option<usize> {
    text.match_indices(name)
        .find(|(at, _)| {
            !text[..*at].ends_with(beside) && !text[at + name.len()..].starts_with(beside)
        })
        .map(|(at, _)| at)
}

/// How many characters of a row's label a list of rows shows.
const LISTED: usize = 100;

/// A row of a plan table with an `owner` column, as written.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The whole line, trimmed.
    pub line: String,
    /// The first cell.
    pub label: String,
    /// The owner cell.
    pub owner: String,
    /// The state cell; none in a table with no `state` column.
    pub state: Option<String>,
    /// The `files it owns` or `files` cell, empty in a table with neither.
    pub files: String,
    /// What it waits for, as its `after` column lists it; empty in a table without one.
    pub needs: Vec<Need>,
    /// The rows of other repositories with which it does one thing, as its `shares` column names them; none in a table
    /// without one.
    pub shares: Result<Vec<Share>, ShareError>,
    /// How much work it is; none where its `points` cell says none of the scale, or its table has no such column.
    pub points: Option<Points>,
    /// The features it serves; empty in a table without that column.
    pub features: Vec<FeatureName>,
    /// Whether it leaves open which features it serves: its cell says nothing, or its table has no such column.
    pub names_no_feature: bool,
    /// What it is in plain words; none in a table without those columns.
    pub plain: Option<Plain>,
}

impl Row {
    /// A row's id as a label's first word or a take names it: without the bold or italic marks and the `.` or `:` at
    /// its edges, so `**F12.**` and `F12.` name row `F12`, and `A_1` stays `A_1`.
    pub fn id_of(word: &str) -> &str {
        word.trim_start_matches(['*', '_'])
            .trim_end_matches(['*', '_', '.', ':'])
    }

    /// The row's short name, the first word of its label (`A`, `C1`, `F-parser`).
    pub fn id(&self) -> &str {
        Row::id_of(self.label.split_whitespace().next().unwrap_or("—"))
    }

    /// Whether it is so large that it is designed and split before anybody builds it: one that somebody took is built.
    pub fn is_designed_first(&self) -> bool {
        self.points >= Some(Points::DESIGNED) && self.taker().is_none()
    }

    /// Whether it changes a program, by the first of the marks `[build]` and `[no build]` in its label: a later one is a word
    /// of its text. None for a row that bears neither.
    pub fn builds(&self) -> Option<bool> {
        let marks = [("[build]", true), ("[no build]", false)].into_iter();
        let first = marks
            .filter_map(|(mark, builds)| Some((self.label.find(mark)?, builds)))
            .min();
        first.map(|(_, builds)| builds)
    }

    /// The sentences of its text, as a reader takes them in.
    pub fn sentences(&self) -> Vec<String> {
        label::sentences(&self.label)
    }

    /// Whether the label starts with `words`, each read as [`Row::id_of`] reads a word, so `alert: the` names
    /// `**alert: the fee page**`.
    pub fn called(&self, words: &[&str]) -> bool {
        let label: Vec<&str> = self.label.split_whitespace().map(Row::id_of).collect();
        !words.is_empty()
            && label.starts_with(&words.iter().map(|w| Row::id_of(w)).collect::<Vec<_>>())
    }

    /// The part of the owner cell that gives its owners: the text before its first `;`, or its first `:` that ends a
    /// word, with parenthesised text left out as notes.
    pub fn own_part(&self) -> String {
        self.owner.own_part()
    }

    /// Whether the owner cell gives the member, by its session name, as one of its owners; a member with no name owns
    /// nothing.
    pub fn owned_by(&self, name: &str) -> bool {
        !name.is_empty() && whole(&self.own_part(), name, name_char).is_some()
    }

    /// Whether `other` says the same in its cells, but for the empty ones: a column its table got changes the line alone.
    pub(crate) fn says_as(&self, other: &Row) -> bool {
        let said = |row: &Row| -> Vec<String> {
            let cells = row
                .line
                .split('|')
                .map(str::trim)
                .filter(|cell| !cell.is_empty());
            cells.map(str::to_owned).collect()
        };
        said(self) == said(other)
    }

    /// Whose the row is; none where its owner cell says it in no form [`OwnerCell`] reads.
    pub fn cell(&self) -> Option<OwnerCell<'_>> {
        OwnerCell::try_from(self.owner.as_str()).ok()
    }

    /// The names of the members it is meant for, while nobody took it.
    pub fn meant_for(&self) -> Vec<&str> {
        self.cell().map(OwnerCell::meant_for).unwrap_or_default()
    }

    /// Whether the owner cell names the member anywhere, as an owner, a peer or a reviewer.
    pub fn names(&self, name: &str) -> bool {
        !name.is_empty() && whole(&self.owner, name, name_char).is_some()
    }

    /// Whether its `after` cell names `other`, a row of its plan.
    pub fn waits_for(&self, other: &Row) -> bool {
        self.needs.iter().any(
            |need| matches!(&need.what, What::Row { task: None, id } if id == other.id()),
        )
    }

    /// The rows that its `after` cell names, itself being one of the task `own`.
    pub fn rows_before(&self, own: &TaskId) -> impl Iterator<Item = Subtask> {
        self.needs.iter().filter_map(|need| match &need.what {
            What::Row { task, id } => Some(Subtask {
                task: task.as_ref().unwrap_or(own).clone(),
                row: id.clone(),
            }),
            What::Request(_)
            | What::Release(_)
            | What::Draft(_)
            | What::Run(_)
            | What::Question { .. } => None,
        })
    }

    /// Whether its text says that it comes after `other`: `once Core has merged`.
    fn says_after(&self, other: &Row) -> bool {
        let mut named = BEHIND.captures_iter(&self.label);
        named.any(|found| {
            found
                .name("row")
                .is_some_and(|row| Row::id_of(row.as_str()) == other.id())
        })
    }

    /// Whether its name, with or without its id, starts with `release` or `report`.
    fn comes_last(&self) -> bool {
        let named = self.label.trim_start();
        let rest = named
            .split_once(char::is_whitespace)
            .map_or("", |(_, rest)| rest);
        LAST.is_match(named) || LAST.is_match(rest)
    }

    /// What of it says who does which part of the work, and when.
    fn split(&self) -> (&str, &str, Option<Points>, &[Need]) {
        (&self.owner, &self.files, self.points, &self.needs)
    }

    /// Its state where that holds the row: `held (…)`, or any other word than those for work that goes on. Not
    /// `waiting`, which [`Row::held`] reads with what the row names.
    pub fn on_hold(&self) -> Option<&str> {
        let state = self
            .state
            .as_deref()
            .filter(|state| !AT_WORK.is_match(state));
        state.filter(|_| !self.is_waiting())
    }

    /// The request whose review is the row's whole work: the first that its label links, where its files cell ends with
    /// `none, a review`.
    pub fn review_of(&self) -> Option<PullRequestRef> {
        let reads = READS_ALONE.is_match(&self.files);
        reads
            .then(|| PullRequestRef::linked(&self.label).next())
            .flatten()
    }

    /// Whether the files cell names the repository, in any case, by its `owner/name` or its name alone, though not as
    /// a folder of a path; a link names none.
    pub fn names_repo(&self, repo: &Repo) -> bool {
        let files = LINK.replace_all(&self.files, "").to_lowercase();
        [repo.as_str(), repo.name()]
            .iter()
            .any(|name| whole(&files, name, path_char).is_some())
    }

    /// The repositories of a task's `repos` this row works in: the one repo of a single-repo task, else those its
    /// files cell names, or all of them where it names none.
    pub fn repos_in(&self, repos: &[Repo]) -> Vec<Repo> {
        match self.names_none_of(repos) {
            true => repos.to_vec(),
            false => repos
                .iter()
                .filter(|repo| self.names_repo(repo))
                .cloned()
                .collect(),
        }
    }

    /// The member `name` passed over for the row, which works in `repos`, by its `limits`; a row that is a review counts as
    /// the seat of its request too.
    pub fn over(
        &self,
        limits: &StaffLimits,
        name: &str,
        repos: &[Repo],
    ) -> Option<PassedOver> {
        let seat = || limits.over(name, Work::Seat(&self.review_of()?.repo));
        limits.over(name, Work::Row(repos)).or_else(seat)
    }

    /// Whether its files cell names none of `repos`.
    pub fn names_none_of(&self, repos: &[Repo]) -> bool {
        !repos.iter().any(|repo| self.names_repo(repo))
    }

    /// Whether it serves a feature that `other` serves too.
    pub fn shares_feature(&self, other: &Row) -> bool {
        self.features
            .iter()
            .any(|name| other.features.contains(name))
    }

    /// The name of the member whose take wrote the owner cell, while it reads as a take.
    pub fn taker(&self) -> Option<&str> {
        match self.cell()? {
            OwnerCell::Took { by, .. } => Some(by),
            _ => None,
        }
    }

    /// The member it named before the take that its owner cell reads as.
    pub fn taken_from(&self) -> Option<&str> {
        match self.cell()? {
            OwnerCell::Took { was, .. } => match OwnerCell::try_from(was) {
                Ok(OwnerCell::Wish(name)) => Some(name),
                _ => None,
            },
            _ => None,
        }
    }

    /// The one of its task's `takes` that wrote the owner cell; none where the plan names its owner itself.
    pub fn taken_in<'a>(&self, takes: &'a IndexMap<String, Take>) -> Option<&'a Take> {
        let take = takes.get(self.id())?;
        (self.taker() == Some(take.name.as_str())).then_some(take)
    }

    /// The file paths and globs the files cell names, links left out, as review rules match them.
    pub fn paths(&self) -> Vec<String> {
        let files = LINK.replace_all(&self.files, "");
        PATHS
            .find_iter(&files)
            .map(|m| m.as_str().to_owned())
            .collect()
    }

    /// Those paths, each with the name of the repository that stands before it in the cell; the only one of `repos`, those
    /// of its task, where none does, and nothing where that leaves it open.
    pub fn paths_in(&self, repos: &[Repo]) -> Vec<(Option<String>, String)> {
        let name = |repo: &str| repo.rsplit('/').next().unwrap_or(repo).to_lowercase();
        let known = |said: &str| {
            let said = said.to_lowercase();
            repos
                .iter()
                .any(|repo| repo.as_str() == said || repo.name() == said)
        };
        let mut within = match repos {
            [only] => Some(only.name().to_owned()),
            _ => None,
        };
        let files = LINK.replace_all(&self.files, "");
        let mut paths = Vec::new();
        for found in IN_TURN.captures_iter(&files) {
            let label = found.name("repo").map(|repo| repo.as_str());
            let said = label.unwrap_or_else(|| found.get_match().as_str());
            // The file of a folder may stand before a colon too: `docs/flow.md: `.
            let other = label
                .and_then(|label| label.split_once('/'))
                .is_some_and(|(_, name)| !name.contains('.'));
            if known(said) || other {
                within = Some(name(said));
            } else if PATHS.is_match(said) {
                paths.push((within.clone(), said.to_owned()));
            }
        }
        paths
    }

    /// Whether the row names the branch whole, as its owner cell or a stacked-on note does.
    pub fn names_branch(&self, branch: &str) -> bool {
        whole(&self.line, branch, path_char).is_some()
    }

    /// Of `names`, the one the owner cell names first: the row's author, ahead of its peers and reviewers.
    pub fn first_owner<'a>(
        &self,
        names: impl IntoIterator<Item = &'a str>,
    ) -> Option<&'a str> {
        names
            .into_iter()
            .filter(|n| !n.is_empty())
            .filter_map(|n| whole(&self.owner, n, name_char).map(|at| (at, n)))
            .min_by_key(|&(at, _)| at)
            .map(|(_, n)| n)
    }

    /// The role an open row is free for, from an owner cell that reads `free (<role>)` and nothing else.
    pub fn free_for(&self) -> Option<&str> {
        match self.cell().filter(|_| self.open())? {
            OwnerCell::Free(role) => Some(role),
            _ => None,
        }
    }

    /// The owner cell the member, by name, replaced when it took this open row, which an unassign writes back.
    pub fn took(&self, name: &str) -> Option<&str> {
        match self.cell().filter(|_| self.open())? {
            OwnerCell::Took { by, was } if by == name => Some(was),
            _ => None,
        }
    }

    /// The state cell in lower case; empty for none.
    fn standing(&self) -> String {
        self.state.as_deref().unwrap_or_default().to_lowercase()
    }

    /// Whether it names an owner and is not over.
    pub fn open(&self) -> bool {
        ANY_WORD.is_match(&self.owner) && !self.ended()
    }

    /// Whether nothing of it is left to do: its state is done or dropped, alone or with a note behind it, as
    /// `done (<link>)` has one.
    pub fn ended(&self) -> bool {
        CLOSED.iter().any(|closed| self.opens_with(closed))
    }

    /// Whether its state is `closed`, alone or with a note behind it.
    fn opens_with(&self, closed: &str) -> bool {
        let state = self.standing();
        let more = state.strip_prefix(closed);
        more.is_some_and(|more| !more.starts_with(name_char))
    }

    /// Whether it was given up: it is over and nothing of it was done.
    pub fn dropped(&self) -> bool {
        self.ended() && !self.done()
    }

    /// Whether it is over and was done.
    pub fn done(&self) -> bool {
        self.opens_with(DONE)
    }

    /// A label as one line of a list: its first [`LISTED`] characters, `…` where more were cut.
    pub fn cut(label: &str) -> String {
        label.beginning(LISTED)
    }

    /// The owner cell a take of this row by `name` writes.
    pub fn taken_by(&self, name: &str) -> String {
        let was = self.owner.as_str();
        OwnerCell::Took { by: name, was }.to_string()
    }

    /// The owner cell that puts `name` on this row, whoever has it: one who took it is replaced, and what the cell said
    /// before that take stays beside the name.
    pub fn given_to(&self, name: &str) -> String {
        match self.cell() {
            Some(OwnerCell::Took { by, .. }) if by == name => self.owner.clone(),
            Some(OwnerCell::Took { was, .. }) => {
                OwnerCell::Took { by: name, was }.to_string()
            }
            _ => self.taken_by(name),
        }
    }
}

impl fmt::Display for Row {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ({})", self.id(), self.owner)
    }
}

/// A table as markdown renders one: its header's cells lowercased, and its body lines with their index among the
/// text's lines.
#[derive(Clone, Debug)]
struct Table {
    /// The heading it stands under, as written; none above the first.
    under: Option<String>,
    /// The index of its `|---|` line.
    rule: usize,
    header: Vec<String>,
    body: Vec<(usize, String)>,
}

/// The heading it stands under, or its own header where none stands above it.
impl fmt::Display for Table {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.under {
            Some(under) => f.write_str(under.trim_start_matches('#').trim()),
            None => write!(f, "`| {} |`", self.header.join(" | ")),
        }
    }
}

/// A line of a table, its cells by the heading of their column.
#[derive(Clone, Debug)]
pub struct TableLine<'p> {
    table: &'p Table,
    text: &'p str,
    cells: Vec<String>,
}

impl TableLine<'_> {
    /// The cell under `heading`, in lower case; none in a table without that column.
    pub fn cell(&self, heading: &str) -> Option<&str> {
        let at = self.table.header.iter().position(|name| name == heading)?;
        self.cells.get(at).map(String::as_str)
    }

    /// Its cells that read otherwise than those of `old` under the same heading, each with that heading.
    fn unlike(&self, old: &TableLine<'_>) -> Vec<(String, String)> {
        let cells = self.table.header.iter().zip(&self.cells);
        cells
            .filter(|(heading, cell)| {
                old.cell(heading).unwrap_or_default() != cell.as_str()
            })
            .map(|(heading, cell)| (heading.clone(), cell.clone()))
            .collect()
    }

    /// Its cells, each behind the heading of its column.
    pub fn cells(&self) -> impl Iterator<Item = (&str, &str)> {
        let headings = self.table.header.iter().map(String::as_str);
        headings.zip(self.cells.iter().map(String::as_str))
    }

    /// The heading its table stands under, as written; empty above the first.
    pub fn under(&self) -> &str {
        self.table.under.as_deref().unwrap_or_default()
    }

    /// The whole line.
    pub fn text(&self) -> &str {
        self.text
    }
}

/// A plan's text, its tables read.
#[derive(Clone, Debug, Default)]
pub struct Plan {
    text: String,
    tables: Vec<Table>,
    /// Every other `|` line, which renders as text.
    loose: Vec<String>,
    /// Its rows, built at the first ask for one.
    rows: OnceLock<Vec<Row>>,
    /// Where the rows of each id stand among them, built at the first ask for one by its id.
    places: OnceLock<HashMap<String, Vec<usize>>>,
}

impl From<&str> for Plan {
    /// A table is a `|` line with its `|---|` rule on the next line, and runs to the first line that is not a `|`
    /// line; lines inside a fenced code block are text.
    fn from(text: &str) -> Plan {
        let lines: Vec<&str> = text.lines().collect();
        let (mut tables, mut loose, mut fence): (
            Vec<Table>,
            Vec<String>,
            Option<String>,
        ) = (vec![], vec![], None);
        let mut i = 0;
        while i < lines.len() {
            let line = lines[i];
            let mark = FENCE.captures(line);
            let run = mark.as_ref().and_then(|m| m.get(1));
            match (&fence, run) {
                (None, Some(run)) => fence = Some(run.as_str().to_owned()),
                (Some(open), Some(run))
                    if run.as_str().starts_with(&open[..1])
                        && run.len() >= open.len()
                        && line[run.end()..].trim().is_empty() =>
                {
                    fence = None
                }
                (None, None)
                    if ROW.is_match(line)
                        && lines.get(i + 1).is_some_and(|next| RULE.is_match(next)) =>
                {
                    let header =
                        cells(line).into_iter().map(|c| c.to_lowercase()).collect();
                    let (mut body, rule) = (Vec::new(), i + 1);
                    let heading =
                        lines[..i].iter().rev().find(|line| line.starts_with('#'));
                    let under = heading.map(|line| line.trim_end().to_owned());
                    i += 2;
                    while i < lines.len() && ROW.is_match(lines[i]) {
                        body.push((i, lines[i].to_owned()));
                        i += 1;
                    }
                    tables.push(Table {
                        under,
                        rule,
                        header,
                        body,
                    });
                    continue;
                }
                _ if ROW.is_match(line) => loose.push(line.to_owned()),
                _ => {}
            }
            i += 1;
        }
        Plan {
            text: text.to_owned(),
            tables,
            loose,
            rows: OnceLock::new(),
            places: OnceLock::new(),
        }
    }
}

impl Plan {
    /// Its text, as written.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Every line of its tables, in order.
    pub fn lines(&self) -> impl Iterator<Item = TableLine<'_>> {
        self.tables.iter().flat_map(|table| {
            table.body.iter().map(move |(_, text)| TableLine {
                table,
                text,
                cells: cells(text),
            })
        })
    }

    /// Whether the member `name` took the row with the id `id`, and that serves a feature of `row`.
    pub fn took_beside(&self, name: &str, id: &str, row: &Row) -> bool {
        self.every().iter().any(|one| {
            one.id() == id && one.taker() == Some(name) && one.shares_feature(row)
        })
    }

    /// Every row of its tables that have an `owner` column.
    pub fn rows(&self) -> Vec<Row> {
        self.every().to_vec()
    }

    /// The same, as the plan keeps them.
    pub fn every(&self) -> &[Row] {
        self.rows.get_or_init(|| self.build())
    }

    /// The rows whose id is `id`, in the plan's order.
    pub fn of_id(&self, id: &str) -> impl Iterator<Item = &Row> {
        let rows = self.every();
        let places = self.places.get_or_init(|| {
            let mut places: HashMap<String, Vec<usize>> = HashMap::new();
            for (place, row) in rows.iter().enumerate() {
                places.entry(row.id().to_owned()).or_default().push(place);
            }
            places
        });
        places
            .get(id)
            .into_iter()
            .flatten()
            .map(|place| &rows[*place])
    }

    /// Refused, with why, unless `row` is an open row of it that names `feature`, `T-0001/Talk`, for the task `own`: what
    /// is left to a row is left to one that builds it.
    pub fn left_to(&self, own: &str, row: &str, feature: &str) -> Result<(), String> {
        let open = self.open_rows();
        let Some(open) = open.iter().find(|one| one.id() == row) else {
            return Err(format!("{row} is no open row of {own}"));
        };
        match open
            .features
            .iter()
            .any(|one| one.qualified(own) == feature)
        {
            true => Ok(()),
            false => Err(format!(
                "{row} does not name {feature}: a point is left to a row that builds its feature"
            )),
        }
    }

    /// The features that the rows named `rows` of the task `own` name, each with its task: `T-0001/Talk`.
    pub fn features_of(&self, own: &str, rows: &[String]) -> BTreeSet<String> {
        let named = self
            .every()
            .iter()
            .filter(|row| rows.iter().any(|one| one == row.id()));
        named
            .flat_map(|row| row.features.iter().map(|feature| feature.qualified(own)))
            .collect()
    }

    fn build(&self) -> Vec<Row> {
        let mut found = Vec::new();
        for table in self
            .tables
            .iter()
            .filter(|t| t.header.iter().any(|h| h == "owner"))
        {
            for (_, line) in &table.body {
                let cells = cells(line);
                let cell: HashMap<&str, &str> = table
                    .header
                    .iter()
                    .map(String::as_str)
                    .zip(cells.iter().map(String::as_str))
                    .collect();
                let get = |name: &str| cell.get(name).map(|c| (*c).to_owned());
                let first = |names: &[&str]| {
                    names.iter().find_map(|name| get(name)).unwrap_or_default()
                };
                found.push(Row {
                    line: line.trim().to_owned(),
                    label: cells.first().cloned().unwrap_or_default(),
                    owner: get("owner").unwrap_or_default(),
                    state: table
                        .header
                        .iter()
                        .any(|h| h == "state")
                        .then(|| get("state").unwrap_or_default()),
                    files: first(&FILES),
                    needs: get(NEEDS)
                        .map(|cell| Need::listed(&cell))
                        .unwrap_or_default(),
                    shares: get(SHARES)
                        .map_or(Ok(Vec::new()), |cell| Share::listed(&cell)),
                    points: get(POINTS).and_then(|cell| cell.parse().ok()),
                    features: get(FEATURE)
                        .map(|cell| FeatureName::listed(&cell))
                        .unwrap_or_default(),
                    names_no_feature: get(FEATURE)
                        .is_none_or(|cell| FeatureName::is_silent(&cell)),
                    plain: Plain::of(get),
                });
            }
        }
        found
    }

    /// The rows a take names by the first words of their label: every such row when one or none is, else the open
    /// ones among them, since only an open row can be taken; all of them again when none is open.
    pub fn named(&self, words: &[&str]) -> Vec<Row> {
        let all: Vec<Row> = self.picked(|row| row.called(words));
        if all.len() < 2 {
            return all;
        }
        let open: Vec<Row> = all.iter().filter(|row| row.open()).cloned().collect();
        if open.is_empty() { all } else { open }
    }

    /// The rows that are open.
    pub fn open_rows(&self) -> Vec<Row> {
        self.picked(Row::open)
    }

    /// The open row with the id `id`; none for one that is over and for a name of no row.
    pub fn open_row(&self, id: &str) -> Option<Row> {
        self.of_id(id).find(|row| row.open()).cloned()
    }

    fn picked(&self, picks: impl Fn(&Row) -> bool) -> Vec<Row> {
        self.every()
            .iter()
            .filter(|row| picks(row))
            .cloned()
            .collect()
    }

    /// Ids of the rows that read otherwise here than in `planned`: changed, added or removed.
    pub fn differing(&self, planned: &Plan) -> Vec<String> {
        let (mine, theirs) = (self.rows(), planned.rows());
        let [ours, its] = [&mine, &theirs]
            .map(|rows| rows.iter().map(|r| r.line.as_str()).collect::<Counts<'_>>());
        let ids: BTreeSet<String> = mine
            .iter()
            .chain(&theirs)
            .filter(|r| ours.0.get(r.line.as_str()) != its.0.get(r.line.as_str()))
            .map(|r| r.id().to_owned())
            .collect();
        ids.into_iter().collect()
    }

    /// The table that holds `row`, one of its rows.
    fn table_of(&self, row: &Row) -> Option<&Table> {
        self.tables
            .iter()
            .find(|table| table.body.iter().any(|(_, at)| at.trim() == row.line))
    }

    /// The text with the owner cell of each table row whose line, as [`Row::line`] holds it, is a key replaced by
    /// its value; every other character stays as written.
    pub fn with_owners(&self, owners: &HashMap<String, String>) -> String {
        self.with_cells("owner", owners)
    }

    /// The text with the state cell of `row`, one of its rows, reading `state`; as it is where the row's table has no
    /// `state` column.
    pub fn with_state(&self, row: &Row, state: &str) -> String {
        self.with_cells(
            "state",
            &HashMap::from([(row.line.clone(), state.to_owned())]),
        )
    }

    /// The text with the cell under `heading` of the table line `line` reading `cell`; none where no table with that
    /// column holds the line.
    pub fn with_cell(&self, line: &str, heading: &str, cell: &str) -> Option<String> {
        let line = line.trim();
        let holds = |table: &Table| {
            let has = table.header.iter().any(|name| name == heading);
            has && table.body.iter().any(|(_, held)| held.trim() == line)
        };
        let written = HashMap::from([(line.to_owned(), cell.cell())]);
        self.tables
            .iter()
            .any(holds)
            .then(|| self.with_cells(heading, &written))
    }

    /// The text with the cell under `heading` of each table row whose line is a key of `written` replaced by its value.
    fn with_cells(&self, heading: &str, written: &HashMap<String, String>) -> String {
        let mut lines: Vec<String> =
            self.text.split_inclusive('\n').map(str::to_owned).collect();
        for table in &self.tables {
            let Some(column) = table.header.iter().position(|h| h == heading) else {
                continue;
            };
            for (i, line) in &table.body {
                let Some(cell) = written.get(line.trim()) else {
                    continue;
                };
                let Some(spliced) = spliced(line, column, cell) else {
                    continue;
                };
                let ending = &lines[*i][line.len()..];
                lines[*i] = format!("{spliced}{ending}");
            }
        }
        lines.concat()
    }

    /// The text with `cells` as the last row of the first table under `heading`, whose columns are `header`; that
    /// table and its heading are added at the end where the plan has none. Every other line stays as written.
    pub fn with_row(&self, heading: &str, header: &[&str], cells: &[&str]) -> String {
        let same = |table: &&Table| {
            table.under.as_deref() == Some(heading) && table.header == header
        };
        match self.tables.iter().find(same) {
            Some(table) => self.with_line_in(table, cells),
            None => {
                let rule = format!("|{}\n", "---|".repeat(header.len()));
                let text = self.text.trim_end();
                let gap = if text.is_empty() { "" } else { "\n\n" };
                format!(
                    "{text}{gap}{heading}\n\n{}{rule}{}",
                    table_row(header),
                    table_row(cells)
                )
            }
        }
    }

    /// The text with `cells` as the last row of `table`, one of its tables.
    fn with_line_in(&self, table: &Table, cells: &[&str]) -> String {
        let last = table.body.last().map_or(table.rule, |(at, _)| *at);
        let mut text = String::new();
        for (at, line) in self.text.split_inclusive('\n').enumerate() {
            text += line;
            if at == last {
                if !line.ends_with('\n') {
                    text.push('\n');
                }
                text += &table_row(cells);
            }
        }
        text
    }

    /// The text with a row more, `cells` by the headings they stand under and `label` in its first column: the last of
    /// the last table that has a column for each of them, or of one added at the end. `more` are cells that such a table
    /// may have no column for, which leaves them out. A column that neither names is empty.
    pub fn with_new_row(
        &self,
        label: &str,
        cells: &[(&str, &str)],
        more: &[(&str, &str)],
    ) -> String {
        let heads = |name: &str, held: &str| {
            name == held || [name, held].iter().all(|name| FILES.contains(name))
        };
        let has = |table: &&Table| {
            let mut names = cells.iter().map(|(name, _)| *name);
            names.all(|name| table.header.iter().any(|held| heads(name, held)))
        };
        let Some(table) = self.tables.iter().rfind(has) else {
            let all = || cells.iter().chain(more);
            let header: Vec<&str> = iter::once("task")
                .chain(all().map(|(name, _)| *name))
                .collect();
            let row: Vec<&str> = iter::once(label)
                .chain(all().map(|(_, cell)| *cell))
                .collect();
            return self.with_row("## Rows", &header, &row);
        };
        let given =
            |held: &str| cells.iter().chain(more).find(|(name, _)| heads(name, held));
        let rest = table.header.iter().skip(1);
        let rest = rest.map(|held| given(held).map_or("", |(_, cell)| *cell));
        self.with_line_in(table, &iter::once(label).chain(rest).collect::<Vec<_>>())
    }

    /// The text with the first table row whose line, as [`Row::line`] holds it, is `line` replaced by `with`.
    pub fn with_line(&self, line: &str, with: &str) -> String {
        let mut left = Some(with);
        let mut text = String::new();
        for held in self.text.split_inclusive('\n') {
            match left.take_if(|_| held.trim() == line) {
                Some(with) => {
                    text += with;
                    text += &held[held.trim_end_matches(['\r', '\n']).len()..];
                }
                None => text += held,
            }
        }
        text
    }

    /// Each table row whose cell count differs from its header's, by its first words and both counts: a `|` left
    /// unescaped inside a cell splits it, so every cell after it reads from the wrong column.
    pub fn misshapen(&self) -> Vec<String> {
        Plan::split(self.tables.iter())
    }

    /// Those of [`Plan::misshapen`] in its tables with a column of that heading.
    pub(crate) fn misshapen_with(&self, heading: &str) -> Vec<String> {
        let with = |table: &&Table| table.header.iter().any(|name| name == heading);
        Plan::split(self.tables.iter().filter(with))
    }

    fn split<'t>(tables: impl Iterator<Item = &'t Table>) -> Vec<String> {
        let mut found = Vec::new();
        for table in tables {
            for (_, line) in &table.body {
                let cells = cells(line);
                if cells.len() != table.header.len() {
                    found.push(format!(
                        "\"{}\" has {} cells and its header {}",
                        first_words(&cells),
                        cells.len(),
                        table.header.len()
                    ));
                }
            }
        }
        found
    }

    /// Each open row whose owner cell starts `free (` but holds more than `free (<role>)`: neither `co take` nor the
    /// offer of a freed row reaches it.
    pub fn unbare_free(&self) -> Vec<Row> {
        self.rows()
            .into_iter()
            .filter(|r| {
                r.open() && r.owner.starts_with("free (") && r.free_for().is_none()
            })
            .collect()
    }

    /// The first words of each `|` line with an `owner` cell that renders as text, with no `|---|` rule under it or
    /// inside a code fence: its table's rows are never read.
    pub fn unread_tables(&self) -> Vec<String> {
        self.loose_with("owner").collect()
    }

    /// The first words of each `|` line that renders as text and has a cell reading `heading`.
    pub(crate) fn loose_with(&self, heading: &str) -> impl Iterator<Item = String> {
        self.loose
            .iter()
            .map(|line| {
                cells(line)
                    .into_iter()
                    .map(|c| c.to_lowercase())
                    .collect::<Vec<_>>()
            })
            .filter(move |cells| cells.iter().any(|c| c == heading))
            .map(|cells| format!("\"{}\"", first_words(&cells)))
    }

    /// The rows whose `owner` cell names a member by its session name, as written.
    pub fn rows_naming(&self, name: &str) -> Vec<String> {
        self.rows()
            .into_iter()
            .filter(|r| r.names(name))
            .map(|r| r.line)
            .collect()
    }

    /// The rows here done, with a note behind it or none, where `before` held one of the same id with something left to
    /// do, without those `before` already held as they read here.
    pub fn ended_since(&self, before: &Plan) -> Vec<Row> {
        let (old, open) = (before.rows(), before.open_rows());
        let mut rows = self.rows();
        rows.retain(|row| {
            row.done()
                && open.iter().any(|held| held.id() == row.id())
                && old.iter().all(|held| held.line != row.line)
        });
        rows
    }

    /// Each id that several rows carry here, more than in `before` and one of them open, with the line and the label of
    /// each of those rows.
    pub fn repeated_since(&self, before: &Plan) -> Vec<String> {
        let (rows, held) = (self.rows(), before.rows());
        let [Counts(ids), Counts(old)] =
            [&rows, &held].map(|rows| rows.iter().map(Row::id).collect());
        ids.into_iter()
            .filter(|(id, count)| {
                *count > 1.max(old.get(id).copied().unwrap_or_default())
            })
            .filter_map(|(id, _)| {
                let named: Vec<&Row> = rows.iter().filter(|row| row.id() == id).collect();
                named.iter().any(|row| row.open()).then(|| {
                    let lines: Vec<String> = self
                        .text
                        .lines()
                        .enumerate()
                        .filter_map(|(at, line)| {
                            let row = named.iter().find(|row| row.line == line.trim())?;
                            Some(format!("line {} \"{}\"", at + 1, Row::cut(&row.label)))
                        })
                        .collect();
                    format!("{id}: {}", lines.join(", "))
                })
            })
            .collect()
    }

    /// The open rows here that `before` did not hold open, or held with another owner, other files or points, or
    /// something else to wait for. A row is matched as [`Plan::new_to`] matches one.
    pub fn split_since(&self, before: &Plan) -> Vec<Row> {
        let old = before.open_rows();
        let key = Key::of(before, self);
        let held: BTreeMap<&str, &Row> =
            old.iter().map(|row| (key.row(row), row)).collect();
        let mut rows = self.open_rows();
        rows.retain(|row| {
            held.get(key.row(row))
                .is_none_or(|old| row.split() != old.split())
        });
        rows
    }

    /// The open rows here that `before` did not hold open and that wait for other open rows here, each with those
    /// rows' ids; without a release or a report, which has nothing to start with before the others end. A row is
    /// matched as [`Plan::new_to`] matches one.
    pub fn waiting_since(&self, before: &Plan) -> Vec<(Row, BTreeSet<String>)> {
        self.opened_behind(before, Row::waits_for)
    }

    /// The same rows, each with the other open rows here that its text says it comes after and its `after` cell leaves out.
    pub fn said_to_wait_since(&self, before: &Plan) -> Vec<(Row, BTreeSet<String>)> {
        self.opened_behind(before, |row, other| {
            row.id() != other.id() && row.says_after(other) && !row.waits_for(other)
        })
    }

    /// The open rows here that `before` did not hold open, each with the open rows here that it is `behind`; none that is
    /// behind no row.
    fn opened_behind(
        &self,
        before: &Plan,
        behind: impl Fn(&Row, &Row) -> bool,
    ) -> Vec<(Row, BTreeSet<String>)> {
        let (old, rows) = (before.open_rows(), self.open_rows());
        let key = Key::of(before, self);
        let held: BTreeSet<&str> = old.iter().map(|row| key.row(row)).collect();
        let opened = rows
            .iter()
            .filter(|row| !held.contains(key.row(row)) && !row.comes_last());
        opened
            .map(|row| {
                let first = rows.iter().filter(|other| behind(row, other));
                (
                    row.clone(),
                    first
                        .map(|other| other.id().to_owned())
                        .collect::<BTreeSet<_>>(),
                )
            })
            .filter(|(_, first)| !first.is_empty())
            .collect()
    }

    /// The rows with a cell that reads otherwise than in `before`, and those `before` did not hold, matched as
    /// [`Plan::new_to`] matches them. A closed row is among them only where `before` held it open; an empty cell of a
    /// column that `before` lacks is no change.
    pub fn changed_since(&self, before: &Plan) -> Vec<RowChange> {
        let (key, held) = (Key::of(before, self), before.owned_lines());
        let held: HashMap<&str, &(Row, TableLine<'_>)> =
            held.iter().map(|old| (key.row(&old.0), old)).collect();
        let changed = self.owned_lines().into_iter().filter_map(|(row, line)| {
            let old = held.get(key.row(&row));
            if row.ended() && !old.is_some_and(|(old, _)| old.open()) {
                return None;
            }
            let cells = old.map(|(_, old)| line.unlike(old));
            let same = cells.as_ref().is_some_and(Vec::is_empty);
            (!same).then_some(RowChange { row, cells })
        });
        changed.collect()
    }

    /// Each of its rows with its line.
    fn owned_lines(&self) -> Vec<(Row, TableLine<'_>)> {
        let owned = |line: &TableLine<'_>| {
            line.table.header.iter().any(|heading| heading == "owner")
        };
        self.rows()
            .into_iter()
            .zip(self.lines().filter(owned))
            .collect()
    }

    /// Whether an open row of `changed`, rows of this plan, names `name` in its owner cell where no open row of
    /// `before` did, or gives it as an owner where none did. A row is matched by its id, and by its label where
    /// either plan holds its id twice; a closed row is new to nobody, and an id a closed row held is new work.
    pub fn new_to(&self, before: &Plan, changed: &[Row], name: &str) -> bool {
        let old = before.open_rows();
        let key = Key::of(before, self);
        let named: BTreeSet<&str> = old
            .iter()
            .filter(|r| r.names(name))
            .map(|r| key.row(r))
            .collect();
        let owned: BTreeSet<&str> = old
            .iter()
            .filter(|r| r.owned_by(name))
            .map(|r| key.row(r))
            .collect();
        changed
            .iter()
            .filter(|r| r.open() && r.names(name))
            .any(|r| {
                !named.contains(key.row(r))
                    || r.owned_by(name) && !owned.contains(key.row(r))
            })
    }
}

/// A row of a plan that reads otherwise than in the plan before.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RowChange {
    /// The row as it reads now.
    pub row: Row,
    /// Its changed cells, each with the heading of its column; none for a row the plan before did not hold.
    pub cells: Option<Vec<(String, String)>>,
}

impl RowChange {
    /// What of it whoever builds the row has to hear; none where only its place among the others changed.
    pub fn to_build(mut self) -> Option<RowChange> {
        if let Some(cells) = &mut self.cells {
            cells.retain(|(heading, _)| !ORDERS.contains(&heading.as_str()));
        }
        let nothing = self.cells.as_ref().is_some_and(Vec::is_empty);
        (!nothing).then_some(self)
    }
}

/// Its changed cells, one a line behind the row's id, or the whole row where the plan before did not hold it.
impl fmt::Display for RowChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(cells) = &self.cells else {
            return writeln!(f, "{}", self.row.line);
        };
        for (heading, cell) in cells {
            let cell = if cell.is_empty() { "(empty)" } else { cell };
            writeln!(f, "{}, {heading}: {cell}", self.row.id())?;
        }
        Ok(())
    }
}

/// What tells a row of two plans apart: its id, or its label where either plan holds its id twice.
struct Key {
    twice: BTreeSet<String>,
}

impl Key {
    fn of(one: &Plan, other: &Plan) -> Key {
        let twice = |plan: &Plan| {
            plan.rows()
                .iter()
                .map(Row::id)
                .collect::<Counts<'_>>()
                .twice()
        };
        Key {
            twice: twice(one).into_iter().chain(twice(other)).collect(),
        }
    }

    fn row<'a>(&self, row: &'a Row) -> &'a str {
        match self.twice.contains(row.id()) {
            true => &row.label,
            false => row.id(),
        }
    }
}

/// How many times each text comes, of the ids or the lines of a plan's rows.
struct Counts<'r>(BTreeMap<&'r str, usize>);

impl Counts<'_> {
    /// Those that come more than once.
    fn twice(self) -> BTreeSet<String> {
        self.0
            .into_iter()
            .filter(|&(_, n)| n > 1)
            .map(|(text, _)| text.to_owned())
            .collect()
    }
}

impl<'r> FromIterator<&'r str> for Counts<'r> {
    fn from_iter<I: IntoIterator<Item = &'r str>>(texts: I) -> Self {
        let mut counts = BTreeMap::new();
        for text in texts {
            *counts.entry(text).or_default() += 1;
        }
        Counts(counts)
    }
}

/// `cells` as a line of a table, each on one line and its pipes escaped.
fn table_row(cells: &[&str]) -> String {
    let cells: Vec<String> = cells.iter().map(|cell| cell.cell()).collect();
    format!("| {} |\n", cells.join(" | "))
}

/// `line` with its cell at `column` reading `cell`; none where it has no such cell.
fn spliced(line: &str, column: usize, cell: &str) -> Option<String> {
    let edges: Vec<usize> = pipes(line).collect();
    let (start, end) = (*edges.get(column)?, *edges.get(column + 1)?);
    Some(format!("{} {cell} {}", &line[..start + 1], &line[end..]))
}

/// Where each pipe markdown does not escape as `\|` stands in `line`.
fn pipes(line: &str) -> impl Iterator<Item = usize> + '_ {
    line.char_indices()
        .filter(|&(at, c)| c == '|' && !line[..at].ends_with('\\'))
        .map(|(at, _)| at)
}

/// A row's cells, split at each unescaped pipe; one edge pipe on each side opens and closes the row, so `| a ||`
/// holds an empty last cell.
fn cells(row: &str) -> Vec<String> {
    let mut line = row.trim();
    line = line.strip_prefix('|').unwrap_or(line);
    if line.ends_with('|') && !line.ends_with("\\|") {
        line = &line[..line.len() - 1];
    }
    let mut found = Vec::new();
    let mut start = 0;
    for at in pipes(line) {
        found.push(line[start..at].trim().to_owned());
        start = at + 1;
    }
    found.push(line[start..].trim().to_owned());
    found
}

/// A row's first six words, which name it in a refusal.
fn first_words(cells: &[String]) -> String {
    cells
        .first()
        .map(|c| c.split_whitespace().take(6).collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}
