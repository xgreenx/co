//! The rows of a task's `plan.md` tables: each row's label, owner cell and state.

mod after;
mod label;
mod owner;
mod points;
mod state;
mod typed;
mod waits;

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt;
use std::iter;
use std::sync::LazyLock;

use co_core::{Beginning as _, Cell as _, DecisionId, pattern};
use indexmap::IndexMap;
use jiff::civil::Date;
use regex::{Captures, Regex};

pub use after::{Became, Cell, Given, HandState, Ordered, Split, Ungiven, Unstated};
pub use label::{Label, unmarked};
use owner::OwnPart as _;
pub use owner::{NoOwner, OwnerCell};
pub use points::{OffScale, Points};
pub use state::RowState;
pub use typed::{Typed, Untyped};
pub use waits::{Need, Needed, Outside, Stands, Wait, Waits, What};

use crate::spec::FeatureName;
use crate::task::Take;

/// The `state` of a plan row whose work is over; any other value, an empty cell included, leaves it open.
const CLOSED: [&str; 2] = [DONE, DROPPED];
/// The `state` of a plan row whose work is in.
const DONE: &str = "done";
/// The `state` of a plan row nobody does.
const DROPPED: &str = "dropped";

/// A markdown table row, and the separator under its header.
static ROW: LazyLock<Regex> = pattern!(r"^\s*\|.*\|\s*$");
static RULE: LazyLock<Regex> = pattern!(r"^\s*\|[\s:|]*-[\s:|-]*\|\s*$");
/// A fenced code block's opening or closing line: its run of three or more backticks or tildes, which a closing line
/// matches in character and at least in length.
static FENCE: LazyLock<Regex> = pattern!(r"^\s{0,3}(`{3,}|~{3,})");
/// A markdown link with its text, or a bare URL: it points at a repository without saying the row works in it.
static LINK: LazyLock<Regex> = pattern!(r"\[[^\]]*\]\([^)]*\)|<?https?://[^\s>]+>?");
/// A path or glob in a files cell, `build/co/task.py` or `docs/*.md`, or a file name with its extension.
static PATHS: LazyLock<Regex> = pattern!(r"[\w.*-]+(?:/[\w.*-]+)+|[\w-]+\.[A-Za-z]\w*");
/// Parenthesised text in an owner cell, a note beside its owners.
static PARENS: LazyLock<Regex> = pattern!(r"\([^()]*\)");
/// A day a row is due on, `due 2026-12-24` in any case, bold and italic marks between the two passed over, or a day
/// written short or wrong in its place, such as `due 12-24`.
static DUE: LazyLock<Regex> = pattern!(r"(?i)\bdue[\s*_]+((?:\d{4}-)?\d{1,2}-\d{1,2})\b");
/// What a cell on the rows beside a row says of rows it does not wait for: `before C1`, `every row but Core`, `not with
/// M`.
static NOT_FIRST: LazyLock<Regex> = pattern!(r"(?i)\b(?:before|but|not)\b[^;]*");
/// The names of the column on the rows beside a row.
const BESIDE: [&str; 5] = [
    "runs in parallel with",
    "parallel with",
    WAITED_FOR[0],
    WAITED_FOR[1],
    WAITED_FOR[2],
];
/// Those under which each row a cell names comes first.
const WAITED_FOR: [&str; 3] = ["waits for", "after", "starts after"];
/// The column that lists what a row waits for, each by its name alone.
const NEEDS: &str = WAITED_FOR[1];
/// The column of how much work a row is.
const POINTS: &str = "points";
/// The column of which features of its task a row serves.
pub(crate) const FEATURE: &str = "feature";
/// The columns whose text says nothing of a row's order, beside its first: the files it owns.
const FILES: [&str; 2] = ["files it owns", "files"];
/// What a cell says a row comes after, to the end of the clause: `after Mark and Runs`, `waits on Mark`.
static AFTER: LazyLock<Regex> = pattern!(r"(?i)\b(?:after|waits? (?:for|on))\b([^;]*)");
/// The names such a clause starts with, up to the first word that joins no further one: `Mark, Runs and Core merge`.
static NAMED: LazyLock<Regex> = pattern!(
    r"^\W*(?:(?:rows?|tasks?|both) )?[\w-]+(?:[*_`]*(?:\s*[,/&+–]\s*(?:and )?|\s+and\s+)(?:rows? )?[*_`]*[\w-]+)*"
);
/// A row's name that calls it a release or a report, whose own work starts once the others' is in.
static LAST: LazyLock<Regex> = pattern!(r"(?i)^\W*(?:release|report)\b");
/// The state of an open row somebody can work on or has in a pull request: `open` or a word for work that goes on, alone
/// or with the request's link.
static AT_WORK: LazyLock<Regex> =
    pattern!(r"(?i)^(?:(?:open|working|in work|in progress|(?:in )?review)(?:\s*\(.*https?://\S+/pull/\d.*)?)?$");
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
        .find(|(at, _)| !text[..*at].ends_with(beside) && !text[at + name.len()..].starts_with(beside))
        .map(|(at, _)| at)
}

/// What the cell under `name` says the row comes after.
fn clauses(name: &str, cell: &str) -> Vec<After> {
    let cell = LINK.replace_all(cell, "");
    let cell = match WAITED_FOR.contains(&name) {
        true => format!("after {cell}"),
        false => cell.into_owned(),
    };
    let clause = |found: Captures<'_>| {
        let text = found.get(1)?.as_str();
        let clause = PARENS.replace_all(text, "");
        NAMED.find(&clause).map(|names| After {
            names: names.as_str().to_owned(),
            text: text.trim().to_owned(),
        })
    };
    AFTER.captures_iter(&cell).filter_map(clause).collect()
}

/// One clause of a row's cells on what it comes after, links left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct After {
    /// The names it starts with, notes in parentheses left out.
    names: String,
    /// The whole of it, to its `;`.
    pub text: String,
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
    /// The `runs in parallel with` cell without its notes in parentheses, the rows it goes before and the one it cannot
    /// run beside: the rows it runs beside, or those it waits for. Empty in a table without one.
    beside: String,
    /// What its cells, but for the first and the files, say it comes after.
    pub after: Vec<After>,
    /// What its `after` column lists; empty in a table without one.
    pub needs: Vec<Need>,
    /// How much work it is; none where its `points` cell says none of the scale, or its table has no such column.
    pub points: Option<Points>,
    /// The features it serves; empty in a table without that column.
    pub features: Vec<FeatureName>,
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

    /// Whether the label starts with `words`, each read as [`Row::id_of`] reads a word, so `alert: the` names
    /// `**alert: the fee page**`.
    pub fn called(&self, words: &[&str]) -> bool {
        let label: Vec<&str> = self.label.split_whitespace().map(Row::id_of).collect();
        !words.is_empty() && label.starts_with(&words.iter().map(|w| Row::id_of(w)).collect::<Vec<_>>())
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

    /// Whose the row is; none where its owner cell says it in no form [`OwnerCell`] reads.
    pub fn cell(&self) -> Option<OwnerCell<'_>> {
        OwnerCell::try_from(self.owner.as_str()).ok()
    }

    /// Whether the owner cell names the member anywhere, as an owner, a peer or a reviewer.
    pub fn names(&self, name: &str) -> bool {
        !name.is_empty() && whole(&self.owner, name, name_char).is_some()
    }

    /// Whether its `runs in parallel with` cell names `other`, by its id.
    fn beside_names(&self, other: &Row) -> bool {
        other.named_in(&self.beside)
    }

    /// Whether it says that it comes after `other`, another row of its plan.
    fn comes_after(&self, other: &Row) -> bool {
        self.after.iter().any(|clause| other.named_in(&clause.names)) && self.id() != other.id()
    }

    /// Whether `prose` names it. An id in small letters alone is the first word of a label without a name, such as
    /// `the`, and says nothing there.
    fn named_in(&self, prose: &str) -> bool {
        if prose.is_empty() {
            return false;
        }
        let id = self.id();
        !id.chars().all(char::is_lowercase) && whole(prose, id, name_char).is_some()
    }

    /// Whether it waits for `other`, a row of its plan: it says so, or names that row beside it and is not named back,
    /// as two rows that run side by side name each other.
    fn waits_for(&self, other: &Row) -> bool {
        self.comes_after(other) || self.beside_names(other) && self.id() != other.id() && !other.beside_names(self)
    }

    /// Whether its name, with or without its id, starts with `release` or `report`.
    fn comes_last(&self) -> bool {
        let named = self.label.trim_start();
        let rest = named.split_once(char::is_whitespace).map_or("", |(_, rest)| rest);
        LAST.is_match(named) || LAST.is_match(rest)
    }

    /// Its state where a person holds the row by it: `parked (…)`, `held`, or `open (…)` with what it waits for. Not
    /// `waiting`, which [`Row::wait`] reads with what the row names.
    pub fn on_hold(&self) -> Option<&str> {
        let state = self.state.as_deref().filter(|state| !AT_WORK.is_match(state));
        state.filter(|_| !self.is_waiting())
    }

    /// The ids of the rows it waits for among `rows`, the open ones of its plan.
    pub fn first_of<'a>(&self, rows: &'a [Row]) -> Vec<&'a str> {
        let first = rows.iter().filter(|other| self.waits_for(other));
        first.map(Row::id).collect()
    }

    /// Whether the files cell names the repository, in any case, by its `owner/name` or its name alone, though not as
    /// a folder of a path; a link names none.
    pub fn names_repo(&self, repo: &str) -> bool {
        let repo = repo.to_lowercase();
        let name = repo.rsplit('/').next().unwrap_or(&repo);
        let files = LINK.replace_all(&self.files, "").to_lowercase();
        [&repo, name]
            .iter()
            .any(|name| whole(&files, name, path_char).is_some())
    }

    /// The repositories of a task's `repos` this row works in: the one repo of a single-repo task, else those its
    /// files cell names, or all of them where it names none.
    pub fn repos_in(&self, repos: &[String]) -> Vec<String> {
        match self.names_none_of(repos) {
            true => repos.to_vec(),
            false => repos.iter().filter(|repo| self.names_repo(repo)).cloned().collect(),
        }
    }

    /// Whether it cites the decision `id`: the id with no digit after it.
    pub fn cites(&self, id: DecisionId) -> bool {
        let id = id.to_string();
        let mut found = self.line.match_indices(&id);
        found.any(|(at, _)| !self.line[at + id.len()..].starts_with(|c: char| c.is_ascii_digit()))
    }

    /// Whether its files cell names none of `repos`.
    pub fn names_none_of(&self, repos: &[String]) -> bool {
        !repos.iter().any(|repo| self.names_repo(repo))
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
        PATHS.find_iter(&files).map(|m| m.as_str().to_owned()).collect()
    }

    /// Whether the row names the branch whole, as its owner cell or a stacked-on note does.
    pub fn names_branch(&self, branch: &str) -> bool {
        whole(&self.line, branch, path_char).is_some()
    }

    /// Of `names`, the one the owner cell names first: the row's author, ahead of its peers and reviewers.
    pub fn first_owner<'a>(&self, names: impl IntoIterator<Item = &'a str>) -> Option<&'a str> {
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

    /// A row that names an owner is open until its state is one of the closed states.
    pub fn open(&self) -> bool {
        ANY_WORD.is_match(&self.owner) && !self.closed()
    }

    /// Whether it is open with something left to do: one that is done or dropped with a note behind it has nothing.
    pub fn unfinished(&self) -> bool {
        self.open() && !self.half_closed()
    }

    /// Whether its state is one of the closed states, done or dropped.
    pub fn closed(&self) -> bool {
        CLOSED.contains(&self.standing().as_str())
    }

    /// Whether its state opens with a closed state and holds more, as `done (<link>)` does: the row stays open.
    pub fn half_closed(&self) -> bool {
        CLOSED.iter().any(|closed| self.opens_with(closed))
    }

    /// Whether it is half closed as done.
    pub fn half_done(&self) -> bool {
        self.opens_with(DONE)
    }

    /// Whether its state opens with `closed` and holds more.
    fn opens_with(&self, closed: &str) -> bool {
        let state = self.standing();
        let more = state.strip_prefix(closed);
        more.is_some_and(|more| more.starts_with(|c| !name_char(c)))
    }

    /// Whether it is closed as done.
    pub fn done(&self) -> bool {
        self.standing() == DONE
    }

    /// Each day its text says it is due, as written, and the day it names; none for a day with no year or in no
    /// calendar. A done row's too, since what is left of its work may wait for a day; a dropped row's none.
    fn dues(&self) -> impl Iterator<Item = (&str, Option<Date>)> {
        DUE.captures_iter(&self.line)
            .filter(|_| self.standing() != DROPPED)
            .filter_map(|found| found.get(1))
            .map(|day| (day.as_str(), day.as_str().parse().ok()))
    }

    /// The days its text says it is due, each `due 2026-12-24` in any of its cells, unless the row is dropped.
    pub fn due(&self) -> BTreeSet<Date> {
        self.dues().filter_map(|(_, day)| day).collect()
    }

    /// Each day after a `due` in its text that names none, as written: `12-24`, which has no year.
    pub fn undated(&self) -> BTreeSet<&str> {
        self.dues()
            .filter(|(_, day)| day.is_none())
            .map(|(text, _)| text)
            .collect()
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
#[derive(Clone, Debug)]
pub struct Plan {
    text: String,
    tables: Vec<Table>,
    /// Every other `|` line, which renders as text.
    loose: Vec<String>,
}

impl From<&str> for Plan {
    /// A table is a `|` line with its `|---|` rule on the next line, and runs to the first line that is not a `|`
    /// line; lines inside a fenced code block are text.
    fn from(text: &str) -> Plan {
        let lines: Vec<&str> = text.lines().collect();
        let (mut tables, mut loose, mut fence): (Vec<Table>, Vec<String>, Option<String>) = (vec![], vec![], None);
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
                (None, None) if ROW.is_match(line) && lines.get(i + 1).is_some_and(|next| RULE.is_match(next)) => {
                    let header = cells(line).into_iter().map(|c| c.to_lowercase()).collect();
                    let (mut body, rule) = (Vec::new(), i + 1);
                    let heading = lines[..i].iter().rev().find(|line| line.starts_with('#'));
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
        }
    }
}

impl Plan {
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

    /// Every row of its tables that have an `owner` column.
    pub fn rows(&self) -> Vec<Row> {
        let mut found = Vec::new();
        for table in self.tables.iter().filter(|t| t.header.iter().any(|h| h == "owner")) {
            for (_, line) in &table.body {
                let cells = cells(line);
                let cell: HashMap<&str, &str> = table
                    .header
                    .iter()
                    .map(String::as_str)
                    .zip(cells.iter().map(String::as_str))
                    .collect();
                let get = |name: &str| cell.get(name).map(|c| (*c).to_owned());
                let first = |names: &[&str]| names.iter().find_map(|name| get(name)).unwrap_or_default();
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
                    beside: NOT_FIRST
                        .replace_all(&PARENS.replace_all(&first(&BESIDE), ""), "")
                        .into_owned(),
                    after: table
                        .header
                        .iter()
                        .zip(&cells)
                        .skip(1)
                        .filter(|(name, _)| !FILES.contains(&name.as_str()))
                        .flat_map(|(name, cell)| clauses(name, cell))
                        .collect(),
                    needs: get(NEEDS).map(|cell| Need::listed(&cell)).unwrap_or_default(),
                    points: get(POINTS).and_then(|cell| cell.parse().ok()),
                    features: get(FEATURE).map(|cell| FeatureName::listed(&cell)).unwrap_or_default(),
                });
            }
        }
        found
    }

    /// The rows a take names by the first words of their label: every such row when one or none is, else the open
    /// ones among them, since only an open row can be taken; all of them again when none is open.
    pub fn named(&self, words: &[&str]) -> Vec<Row> {
        let all: Vec<Row> = self.rows().into_iter().filter(|row| row.called(words)).collect();
        if all.len() < 2 {
            return all;
        }
        let open: Vec<Row> = all.iter().filter(|row| row.open()).cloned().collect();
        if open.is_empty() { all } else { open }
    }

    /// The rows that are open.
    pub fn open_rows(&self) -> Vec<Row> {
        self.rows().into_iter().filter(Row::open).collect()
    }

    /// The open rows with something left to do ([`Row::unfinished`]).
    pub fn unfinished(&self) -> Vec<Row> {
        self.rows().into_iter().filter(Row::unfinished).collect()
    }

    /// The unfinished row with the id `id`; none for a closed one and for a name of no row.
    pub fn unfinished_row(&self, id: &str) -> Option<Row> {
        self.rows().into_iter().find(|row| row.unfinished() && row.id() == id)
    }

    /// Ids of the rows that read otherwise here than in `planned`: changed, added or removed.
    pub fn differing(&self, planned: &Plan) -> Vec<String> {
        let (mine, theirs) = (self.rows(), planned.rows());
        let [ours, its] = [&mine, &theirs].map(|rows| rows.iter().map(|r| r.line.as_str()).collect::<Counts<'_>>());
        let ids: BTreeSet<String> = mine
            .iter()
            .chain(&theirs)
            .filter(|r| ours.0.get(r.line.as_str()) != its.0.get(r.line.as_str()))
            .map(|r| r.id().to_owned())
            .collect();
        ids.into_iter().collect()
    }

    /// The text with the owner cell of each table row whose line, as [`Row::line`] holds it, is a key replaced by
    /// its value; every other character stays as written.
    pub fn with_owners(&self, owners: &HashMap<String, String>) -> String {
        self.with_cells("owner", owners)
    }

    /// The text with the state cell of `row`, one of its rows, reading `state`; as it is where the row's table has no
    /// `state` column.
    pub fn with_state(&self, row: &Row, state: &str) -> String {
        self.with_cells("state", &HashMap::from([(row.line.clone(), state.to_owned())]))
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
        let mut lines: Vec<String> = self.text.split_inclusive('\n').map(str::to_owned).collect();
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
        let same = |table: &&Table| table.under.as_deref() == Some(heading) && table.header == header;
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
    /// the last table that has a column for each of them, or of one added at the end. A column that `cells` leaves out
    /// is empty.
    pub fn with_new_row(&self, label: &str, cells: &[(&str, &str)]) -> String {
        let heads = |name: &str, held: &str| name == held || [name, held].iter().all(|name| FILES.contains(name));
        let has = |table: &&Table| {
            let mut names = cells.iter().map(|(name, _)| *name);
            names.all(|name| table.header.iter().any(|held| heads(name, held)))
        };
        let Some(table) = self.tables.iter().rfind(has) else {
            let header: Vec<&str> = iter::once("task").chain(cells.iter().map(|(name, _)| *name)).collect();
            let row: Vec<&str> = iter::once(label).chain(cells.iter().map(|(_, cell)| *cell)).collect();
            return self.with_row("## Rows", &header, &row);
        };
        let given = |held: &str| cells.iter().find(|(name, _)| heads(name, held));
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
            .filter(|r| r.open() && r.owner.starts_with("free (") && r.free_for().is_none())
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
            .map(|line| cells(line).into_iter().map(|c| c.to_lowercase()).collect::<Vec<_>>())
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
        let (old, unfinished) = (before.rows(), before.unfinished());
        let mut rows = self.rows();
        rows.retain(|row| {
            (row.done() || row.half_done())
                && unfinished.iter().any(|held| held.id() == row.id())
                && old.iter().all(|held| held.line != row.line)
        });
        rows
    }

    /// Each id that several rows carry here, more than in `before` and one of them open, with the line and the label of
    /// each of those rows.
    pub fn repeated_since(&self, before: &Plan) -> Vec<String> {
        let (rows, held) = (self.rows(), before.rows());
        let [Counts(ids), Counts(old)] = [&rows, &held].map(|rows| rows.iter().map(Row::id).collect());
        ids.into_iter()
            .filter(|(id, count)| *count > 1.max(old.get(id).copied().unwrap_or_default()))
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

    /// The open rows here that `before` did not hold open and that come after other open rows here, each with those
    /// rows' ids; without a release or a report, which has nothing to start with before the others end. A row is
    /// matched as [`Plan::new_to`] matches one.
    pub fn waiting_since(&self, before: &Plan) -> Vec<(Row, BTreeSet<String>)> {
        let (old, rows) = (before.open_rows(), self.open_rows());
        let key = Key::of(before, self);
        let held: BTreeSet<&str> = old.iter().map(|row| key.row(row)).collect();
        let opened = rows
            .iter()
            .filter(|row| !held.contains(key.row(row)) && !row.comes_last());
        opened
            .map(|row| {
                let first = rows.iter().filter(|other| row.comes_after(other));
                (
                    row.clone(),
                    first.map(|other| other.id().to_owned()).collect::<BTreeSet<_>>(),
                )
            })
            .filter(|(_, first)| !first.is_empty())
            .collect()
    }

    /// Whether an open row of `changed`, rows of this plan, names `name` in its owner cell where no open row of
    /// `before` did, or gives it as an owner where none did. A row is matched by its id, and by its label where
    /// either plan holds its id twice; a closed row is new to nobody, and an id a closed row held is new work.
    pub fn new_to(&self, before: &Plan, changed: &[Row], name: &str) -> bool {
        let old = before.open_rows();
        let key = Key::of(before, self);
        let named: BTreeSet<&str> = old.iter().filter(|r| r.names(name)).map(|r| key.row(r)).collect();
        let owned: BTreeSet<&str> = old.iter().filter(|r| r.owned_by(name)).map(|r| key.row(r)).collect();
        changed
            .iter()
            .filter(|r| r.open() && r.names(name))
            .any(|r| !named.contains(key.row(r)) || r.owned_by(name) && !owned.contains(key.row(r)))
    }
}

/// What tells a row of two plans apart: its id, or its label where either plan holds its id twice.
struct Key {
    twice: BTreeSet<String>,
}

impl Key {
    fn of(one: &Plan, other: &Plan) -> Key {
        let twice = |plan: &Plan| plan.rows().iter().map(Row::id).collect::<Counts<'_>>().twice();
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
