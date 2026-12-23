//! `co recall`: the record a bare id names, whole, then the records that carry the owner's words on a re-ask's terms
//! and their words, best first.

use co_core::company::OWNER;
use co_core::{DecisionId, PyLines, Refusal, STOPWORDS};
use co_store::task::{TaskFile, Tasks};
use regex::{Regex, RegexSet, RegexSetBuilder};
use serde::Deserialize;
use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::str::FromStr;
use std::sync::LazyLock;
use thiserror::Error;

use super::asker::{Asker, Nearness, State};
use super::{Decision, Ledger, WORDS_DECIDE};
use crate::log::{Log, LogError};
use crate::needs::ANSWERED;
use crate::text::Words;

/// The owner's dated quote as the store records it: `<owner>, 2026-01-31 ~10:00 UTC: "keep both shelves"`.
pub(crate) static OWNER_QUOTE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
        r#"{}\b[^"\n]{{0,80}}?\b(20\d\d-\d\d-\d\d)[^"\n]{{0,60}}?"([^"\n]{{2,}})""#,
        regex::escape(OWNER)
    ))
    .expect("the quote pattern is a valid regex")
});

/// A date in a line, which dates the line.
static DATE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(20\d\d-\d\d-\d\d)\b").expect("the date pattern is a valid regex"));

/// A hit prints this many of its lines.
const LINES: usize = 3;

/// The company's decision record, whose entries recall reads as the ledger's.
const DECISIONS_MD: &str = "docs/decisions.md";

/// Where a record comes from, which ranks hits that match as many terms: the ledger and `docs/decisions.md` first,
/// then the task files, then meetings, then messages and threads, which only relay the owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    /// The ledger's rows and `docs/decisions.md`'s entries.
    Ledger,
    /// A task's intake, plan, discovery and questions.
    TaskFiles,
    /// A task's meetings, whose decision lines print.
    Meetings,
    /// Messages and review threads.
    Relays,
}

/// A searched record: a task file, one `## ` section of a questions.md or meetings.md, a `docs/decisions.md` entry, a
/// message or a thread; its numbered lines and the task title it is matched with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    /// Where it comes from.
    pub tier: Tier,
    /// Its task, `""` for none.
    pub task: String,
    /// Its task's title, matched with its lines.
    pub title: String,
    /// Its file, or the message it is.
    pub file: String,
    /// Its section's heading, `""` for a whole file.
    pub heading: String,
    /// Its lines, each with its number in the file.
    pub lines: Vec<Numbered>,
}

/// How much of a search a text holds: the terms it holds as phrases, then the distinct words of all terms it holds.
/// The more phrases rank first, so an exact phrase beats a record that only shares its words.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Matched {
    phrases: usize,
    words: usize,
}

/// A record that matches: its tier, how much of the search it holds and how much its title does, its newest date,
/// and the lines it prints.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    /// Whether it is a decision that holds.
    state: State,
    tier: Tier,
    near: Nearness,
    matched: Matched,
    titled: Matched,
    newest: String,
    head: String,
    lines: Vec<String>,
    /// The quotes it holds, folded.
    quotes: BTreeSet<String>,
    /// The quotes on each printed line, so a quote the ledger records leaves the line that copies it.
    line_quotes: Vec<BTreeSet<String>>,
}

/// The hits of one search, best first, and how much a record could hold: every term and every word.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hits {
    hits: Vec<Hit>,
    of: Matched,
}

/// How much of the search a printed record holds, which ends its head line: `[exact phrase]` for a one-term search,
/// `[2 of 5 words]` when it holds only words, `[1 of 2 terms, 3 of 6 words]` for several terms. A record holding
/// only some words is weak evidence that the owner ruled on the question. A record a bare id names holds no score and
/// gets none: it is the id's own.
struct Strength {
    held: Matched,
    of: Matched,
}

/// A re-ask's terms, each matched as a phrase and by its words, in any case; and the records its bare ids name.
#[derive(Clone, Debug)]
pub struct Recall {
    /// Each term as a phrase.
    phrases: RegexSet,
    /// Each distinct word of the terms, stop words left out, matched whole.
    words: RegexSet,
    /// The records the terms that are bare ids name, in the terms' order.
    named: Vec<Named>,
}

/// A term that is a bare id: a ledger decision's, `P-0001`, or a `docs/decisions.md` entry's, `D-001`.
#[derive(Clone, Debug, PartialEq, Eq)]
enum Named {
    /// A ledger decision.
    Decision(DecisionId),
    /// A `docs/decisions.md` entry, by the id its heading starts with.
    Entry(String),
}

/// A term that is no decision's id nor an entry's.
#[derive(Debug, Error)]
#[error("{0:?} is no P-… or D-… id")]
struct NotNamed(String);

/// A message of the messages log, as recall reads it: a `sent` one relays the owner.
#[derive(Debug, Deserialize)]
struct Relayed {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    address: String,
    #[serde(default)]
    text: String,
}

impl Unit {
    /// A task file's units: a questions.md or meetings.md as its `## ` sections, which leave out the lines above the
    /// first, any other file whole; none for an empty file.
    pub fn of_file(task: &str, title: &str, file: TaskFile, text: &str) -> Vec<Unit> {
        let lines = text.py_lines();
        if lines.is_empty() {
            return Vec::new();
        }
        let tier = match file {
            TaskFile::Meetings => Tier::Meetings,
            _ => Tier::TaskFiles,
        };
        let unit = |heading: &str, from: usize, to: usize| Unit {
            tier,
            task: task.to_owned(),
            title: title.to_owned(),
            file: file.name().to_owned(),
            heading: heading.to_owned(),
            lines: (from..to).map(|n| (n + 1, lines[n].to_owned())).collect(),
        };
        if !matches!(file, TaskFile::Questions | TaskFile::Meetings) {
            return vec![unit("", 0, lines.len())];
        }
        let cuts: Vec<usize> = (0..lines.len()).filter(|&n| lines[n].starts_with("## ")).collect();
        let ends = cuts.iter().skip(1).copied().chain([lines.len()]);
        cuts.iter()
            .zip(ends)
            .map(|(&from, to)| unit(lines[from].strip_prefix("## ").unwrap_or(lines[from]).trim(), from, to))
            .collect()
    }

    /// A review thread of `task`, whole.
    pub fn of_thread(task: &str, name: &str, text: &str) -> Unit {
        Unit {
            tier: Tier::Relays,
            task: task.to_owned(),
            title: String::new(),
            file: format!("threads/{name}"),
            heading: String::new(),
            lines: numbered(text),
        }
    }

    /// Each top-level `- **D-…` entry of `docs/decisions.md`'s text, with its sub-bullets.
    pub fn of_decisions_md(text: &str) -> Vec<Unit> {
        let lines = text.py_lines();
        let starts: Vec<usize> = (0..lines.len()).filter(|&n| lines[n].starts_with("- **D-")).collect();
        let ends = starts.iter().skip(1).copied().chain([lines.len()]);
        starts
            .iter()
            .zip(ends)
            .map(|(&from, to)| {
                let entry = lines[from].strip_prefix("- **").unwrap_or(lines[from]);
                Unit {
                    tier: Tier::Ledger,
                    task: String::new(),
                    title: String::new(),
                    file: DECISIONS_MD.to_owned(),
                    heading: entry.split_once("**").map_or(entry, |(heading, _)| heading).to_owned(),
                    lines: (from..to).map(|n| (n + 1, lines[n].to_owned())).collect(),
                }
            })
            .collect()
    }

    /// Each message the messages log's text holds as sent.
    pub fn of_messages(log: &str) -> Result<Vec<Unit>, LogError> {
        let messages: Vec<Relayed> = Log { folder: "messages" }.rows(log)?;
        Ok(messages
            .into_iter()
            .filter(|m| m.kind == "sent")
            .map(|m| Unit::of_message(&m.id, &format!("{} to {}", m.name, m.address), &m.text))
            .collect())
    }

    /// The message `id`, headed by who sent it to which address: the same unit wherever co read it, so a message
    /// read twice is one `file`.
    pub fn of_message(id: &str, heading: &str, text: &str) -> Unit {
        Unit {
            tier: Tier::Relays,
            task: String::new(),
            title: String::new(),
            file: format!("message {id}"),
            heading: heading.to_owned(),
            lines: numbered(text),
        }
    }

    /// The task title `status.md`'s text gives, its first line less `# ` and the task id.
    pub fn title(task: &str, status: &str) -> String {
        let first = status.py_lines().first().copied().unwrap_or_default();
        let first = first.strip_prefix("# ").unwrap_or(first);
        first.strip_prefix(task).unwrap_or(first).trim().to_owned()
    }

    /// Its head line in `co recall`: its task, heading or title, and file.
    fn head(&self) -> String {
        let named = match self.heading.is_empty() {
            true => &self.title,
            false => &self.heading,
        };
        let file = format!("({})", self.file);
        [self.task.as_str(), named.as_str(), file.as_str()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join(" ")
    }

    /// Its lines in one text, after its title.
    fn text(&self) -> String {
        [self.title.as_str()]
            .into_iter()
            .chain(self.lines.iter().map(|(_, line)| line.as_str()))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// The id a `docs/decisions.md` entry's heading starts with, `D-001`; none for any other record.
    fn entry(&self) -> Option<&str> {
        match self.file == DECISIONS_MD {
            true => self.heading.split_whitespace().next(),
            false => None,
        }
    }

    /// This `docs/decisions.md` entry as its bare id `id` prints it: every line, then the head of each other entry
    /// that names `id`, as one that amends or supersedes it does.
    fn whole(&self, id: &str, units: &[Unit]) -> Hit {
        let named = Regex::new(&format!(r"\b{}\b", regex::escape(id))).expect("an escaped id is a valid regex");
        let citing = units
            .iter()
            .filter(|unit| unit.entry().is_some_and(|other| other != id) && named.is_match(&unit.text()))
            .map(|unit| format!("named by {}", unit.head()));
        Hit {
            state: State::Unknown,
            tier: Tier::Ledger,
            near: Nearness::Company,
            matched: Matched::default(),
            titled: Matched::default(),
            newest: self
                .lines
                .iter()
                .map(|(_, line)| newest(line))
                .max()
                .unwrap_or_default(),
            head: self.head(),
            lines: self
                .lines
                .iter()
                .map(|(n, line)| format!(":{n} {}", line.trim()))
                .chain(citing)
                .collect(),
            quotes: self
                .lines
                .iter()
                .flat_map(|(_, line)| OWNER_QUOTE.captures_iter(line))
                .filter_map(|q| q.get(2))
                .map(|q| q.as_str().folded())
                .collect(),
            line_quotes: Vec::new(),
        }
    }
}

/// A line with its number in its file, from 1.
type Numbered = (usize, String);

/// Each line of `text` with its number from 1.
fn numbered(text: &str) -> Vec<(usize, String)> {
    text.py_lines()
        .into_iter()
        .enumerate()
        .map(|(n, line)| (n + 1, line.to_owned()))
        .collect()
}

/// The newest date in `line`, `""` for none.
fn newest(line: &str) -> String {
    DATE.captures_iter(line)
        .filter_map(|found| found.get(1))
        .map(|date| date.as_str())
        .max()
        .unwrap_or_default()
        .to_owned()
}

impl Hit {
    /// Better first: what is not over, then more terms as phrases, then more distinct
    /// words, then the earlier tier, then
    /// the more local decision, then more of the search in the title.
    fn rank(&self) -> (bool, Reverse<Matched>, Tier, Nearness, Reverse<Matched>) {
        (
            self.state.over().is_some(),
            Reverse(self.matched),
            self.tier,
            self.near,
            Reverse(self.titled),
        )
    }

    /// This hit less its lines whose quotes the ledger records; none when no line is left.
    fn without(self, held: &HashMap<String, DecisionId>) -> Option<Hit> {
        if self.line_quotes.is_empty() {
            return Some(self);
        }
        let (lines, line_quotes): (Vec<String>, Vec<BTreeSet<String>>) = self
            .lines
            .into_iter()
            .zip(self.line_quotes)
            .filter(|(_, quotes)| quotes.is_empty() || !quotes.iter().all(|q| held.contains_key(q)))
            .unzip();
        if lines.is_empty() {
            return None;
        }
        let quotes = line_quotes.iter().flatten().cloned().collect();
        Some(Hit {
            lines,
            line_quotes,
            quotes,
            ..self
        })
    }
}

impl Hits {
    /// Whether no record matched.
    pub fn is_empty(&self) -> bool {
        self.hits.is_empty()
    }

    /// The first `limit` hits as `co recall` prints them, each head line ending in its strength, or that none
    /// matches; above them, once, that the owner's words decide, when one is a decision that holds. Then the ids of
    /// up to `limit` decisions that are over and left out, though they hold as much of the
    /// search as the last one printed.
    pub fn text(&self, limit: usize) -> String {
        let (shown, rest) = self.hits.split_at(limit.min(self.hits.len()));
        let Some(last) = shown.last() else {
            return format!("none: no record of {OWNER}'s words matches\n");
        };
        let left: Vec<String> = rest
            .iter()
            .filter(|hit| hit.matched >= last.matched)
            .filter_map(|hit| hit.state.over())
            .take(limit)
            .map(|id| id.to_string())
            .collect();
        let left = match left.is_empty() {
            true => String::new(),
            false => format!("over, and matching as well: {}\n", left.join(", ")),
        };
        let hits: String = shown
            .iter()
            .map(|hit| {
                let lines: String = hit.lines.iter().map(|line| format!("    {line}\n")).collect();
                let strength = Strength {
                    held: hit.matched,
                    of: self.of,
                };
                format!("{}{strength}\n{lines}", hit.head)
            })
            .collect();
        let decide = match shown.iter().any(|hit| hit.state == State::Holds) {
            true => format!("{}\n", *WORDS_DECIDE),
            false => String::new(),
        };
        decide + &hits + &left
    }
}

impl fmt::Display for Strength {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Strength { held, of } = self;
        match (of.phrases, held.phrases) {
            _ if *held == Matched::default() => Ok(()),
            (1, 1) => write!(f, " [exact phrase]"),
            (1, _) => write!(f, " [{} of {} words]", held.words, of.words),
            _ if of.words == 0 => write!(f, " [{} of {} terms]", held.phrases, of.phrases),
            _ => write!(
                f,
                " [{} of {} terms, {} of {} words]",
                held.phrases, of.phrases, held.words, of.words
            ),
        }
    }
}

impl FromStr for Named {
    type Err = NotNamed;

    fn from_str(term: &str) -> Result<Named, NotNamed> {
        if let Ok(id) = term.parse() {
            return Ok(Named::Decision(id));
        }
        let digits = term.strip_prefix("D-").unwrap_or_default();
        match !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            true => Ok(Named::Entry(term.to_owned())),
            false => Err(NotNamed(term.to_owned())),
        }
    }
}

impl Named {
    /// The record this id names, whole, for `asker`; none when no record has the id.
    fn hit(&self, ledger: &Ledger, units: &[Unit], asker: &Asker<'_, impl Tasks + ?Sized>) -> Option<Hit> {
        match self {
            Named::Decision(id) => ledger.whole(*id, asker),
            Named::Entry(id) => units
                .iter()
                .find(|unit| unit.entry() == Some(id.as_str()))
                .map(|entry| entry.whole(id, units)),
        }
    }
}

impl Ledger {
    /// Decision `id` as its bare id prints it for `asker`: its line and how it stands; all of the owner's words
    /// when they run past their first line;
    /// the decisions it superseded; then those that superseded it, nearest first, down to the current one. None when
    /// the ledger records no decision `id`.
    fn whole(&self, id: DecisionId, asker: &Asker<'_, impl Tasks + ?Sized>) -> Option<Hit> {
        let decision = self.recorded(id)?;
        let standing = asker.standing(self, decision);
        let older = self.replaced(id);
        let newer = self.replacing(id);
        let mut lines = Vec::new();
        let said = decision.words.py_lines();
        if said.iter().filter(|line| !line.trim().is_empty()).count() > 1 {
            lines.push(format!("words: \"{}\"", decision.words.one_line()));
        }
        lines.extend(older.iter().map(|o| format!("supersedes {}", o.line())));
        lines.extend(newer.iter().map(|n| format!("superseded by {}", n.line())));
        Some(Hit {
            state: standing.state,
            tier: Tier::Ledger,
            near: standing.near,
            matched: Matched::default(),
            titled: Matched::default(),
            newest: decision.said.to_string(),
            head: standing.line(decision),
            lines,
            quotes: [decision]
                .into_iter()
                .chain(older)
                .chain(newer)
                .map(|d| d.words.folded())
                .collect(),
            line_quotes: Vec::new(),
        })
    }
}

impl Recall {
    /// The search for `terms`, in any case: each as a phrase, and each word of every term whole, less the stop words
    /// and the punctuation around it; a term that is a bare P-… or D-… id also names its record. Blank terms count for
    /// nothing; a search with no term, or terms too long to compile, is refused.
    pub fn new<'t>(terms: impl IntoIterator<Item = &'t str>) -> Result<Recall, Refusal> {
        let terms: Vec<&str> = terms
            .into_iter()
            .map(str::trim)
            .filter(|term| !term.is_empty())
            .collect();
        if terms.is_empty() {
            return Err(Refusal::new("recall needs a term"));
        }
        let words: BTreeSet<String> = terms
            .iter()
            .flat_map(|term| term.split_whitespace())
            .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()).to_lowercase())
            .filter(|word| !word.is_empty() && !STOPWORDS.contains(&word.as_str()))
            .collect();
        let set = |patterns: Vec<String>| {
            RegexSetBuilder::new(patterns)
                .case_insensitive(true)
                .build()
                .map_err(|e| Refusal::new(format!("recall's terms do not compile: {e}")))
        };
        Ok(Recall {
            phrases: set(terms.iter().map(|term| regex::escape(term)).collect())?,
            words: set(words
                .iter()
                .map(|word| format!(r"\b{}\b", regex::escape(word)))
                .collect())?,
            named: terms.iter().filter_map(|term| term.parse().ok()).collect(),
        })
    }

    /// How much of the search `text` holds.
    fn score(&self, text: &str) -> Matched {
        Matched {
            phrases: self.phrases.matches(text).iter().count(),
            words: self.words.matches(text).iter().count(),
        }
    }

    /// The records the bare ids name, each whole, then every record that holds a term or a word of one and carries the
    /// owner's words, best first: the decisions that are over last, then terms as
    /// phrases, then distinct words, then the
    /// tier, then the decision nearest to `asker`'s work, then the search in the title, then newest. `units` come
    /// in the order ties keep: `docs/decisions.md`, the task files, meetings, then messages
    /// and threads. A quote the ledger records prints as its current decision, at the best rank of any record that
    /// holds it, `title` naming each decision's task; any other quote prints once, under the best-ranked record that
    /// holds it, and a named record prints once, first.
    pub fn search(
        &self,
        ledger: &Ledger,
        units: &[Unit],
        title: impl Fn(&str) -> String,
        asker: &Asker<'_, impl Tasks + ?Sized>,
    ) -> Hits {
        let named: Vec<Hit> = self
            .named
            .iter()
            .filter_map(|named| named.hit(ledger, units, asker))
            .collect();
        let others: Vec<Hit> = units.iter().filter_map(|unit| self.hit(unit)).collect();
        let held = ledger.quotes();
        let mut best: HashMap<DecisionId, &Hit> = HashMap::new();
        for hit in &others {
            let ids: BTreeSet<DecisionId> = hit.quotes.iter().filter_map(|q| held.get(q).copied()).collect();
            for id in ids {
                if best
                    .get(&id)
                    .is_none_or(|b| (hit.matched, hit.titled) > (b.matched, b.titled))
                {
                    best.insert(id, hit);
                }
            }
        }
        let mut hits = self.ledger_hits(ledger, &best, title, asker);
        hits.extend(others.into_iter().filter_map(|hit| hit.without(&held)));
        hits.sort_by(|a, b| b.newest.cmp(&a.newest));
        hits.sort_by_key(Hit::rank);
        let heads: BTreeSet<String> = named.iter().map(|hit| hit.head.clone()).collect();
        let mut printed: BTreeSet<String> = BTreeSet::new();
        let mut kept: Vec<Hit> = Vec::new();
        for hit in named {
            if kept.iter().all(|k| k.head != hit.head) {
                printed.extend(hit.quotes.iter().cloned());
                kept.push(hit);
            }
        }
        for hit in hits {
            let quoted = !hit.quotes.is_empty() && hit.quotes.iter().all(|q| printed.contains(q));
            if quoted || heads.contains(&hit.head) {
                continue;
            }
            printed.extend(hit.quotes.iter().cloned());
            kept.push(hit);
        }
        Hits {
            hits: kept,
            of: Matched {
                phrases: self.phrases.len(),
                words: self.words.len(),
            },
        }
    }

    /// The unit's hit, when it matches a term and holds lines to print: the owner's for most units, the decisions for a
    /// meeting.
    fn hit(&self, unit: &Unit) -> Option<Hit> {
        match unit.tier {
            Tier::Meetings => self.meeting(unit),
            _ => self.said(unit),
        }
    }

    /// A matched record that holds the owner's lines prints them: its answers first, then the lines that hold the most
    /// of the search, newest first.
    fn said(&self, unit: &Unit) -> Option<Hit> {
        let said: Vec<&Numbered> = unit
            .lines
            .iter()
            .filter(|(_, line)| OWNER_QUOTE.is_match(line) || ANSWERED.is_match(line))
            .collect();
        let matched = self.score(&unit.text());
        if said.is_empty() || matched == Matched::default() {
            return None;
        }
        let (answers, mut rest): (Vec<&Numbered>, Vec<&Numbered>) =
            said.iter().copied().partition(|(_, line)| ANSWERED.is_match(line));
        rest.sort_by_key(|(n, line)| Reverse((newest(line), *n)));
        rest.sort_by_key(|(_, line)| Reverse(self.score(line)));
        let shown: Vec<&Numbered> = answers.into_iter().chain(rest).take(LINES).collect();
        let line_quotes: Vec<BTreeSet<String>> = shown
            .iter()
            .map(|(_, line)| {
                OWNER_QUOTE
                    .captures_iter(line)
                    .filter_map(|q| q.get(2))
                    .map(|q| q.as_str().folded())
                    .collect()
            })
            .collect();
        Some(Hit {
            state: State::Unknown,
            tier: unit.tier,
            near: match unit.entry() {
                Some(_) => Nearness::Company,
                None => Nearness::Elsewhere,
            },
            matched,
            titled: self.score(&unit.title),
            newest: said.iter().map(|(_, line)| newest(line)).max().unwrap_or_default(),
            head: unit.head(),
            lines: shown.iter().map(|(n, line)| format!(":{n} {}", line.trim())).collect(),
            quotes: line_quotes.iter().flatten().cloned().collect(),
            line_quotes,
        })
    }

    /// A matched meeting prints its decision lines.
    fn meeting(&self, unit: &Unit) -> Option<Hit> {
        let matched = self.score(&unit.text());
        let decided: Vec<&Numbered> = unit
            .lines
            .iter()
            .filter(|(_, line)| line.starts_with("Decision:") || line.starts_with("- **Decided**"))
            .collect();
        if matched == Matched::default() || decided.is_empty() {
            return None;
        }
        Some(Hit {
            state: State::Unknown,
            tier: Tier::Meetings,
            near: Nearness::Elsewhere,
            matched,
            titled: self.score(&unit.title),
            newest: decided.iter().map(|(_, line)| newest(line)).max().unwrap_or_default(),
            head: format!("{} {} ({})", unit.task, unit.heading, unit.file),
            lines: decided
                .iter()
                .map(|(n, line)| format!(":{n} {}", line.trim()))
                .collect(),
            quotes: BTreeSet::new(),
            line_quotes: Vec::new(),
        })
    }

    /// Each current decision that matches, through its own text, the decisions it superseded, or the best record
    /// that copies its words; a superseded decision prints under it.
    fn ledger_hits(
        &self,
        ledger: &Ledger,
        best: &HashMap<DecisionId, &Hit>,
        title: impl Fn(&str) -> String,
        asker: &Asker<'_, impl Tasks + ?Sized>,
    ) -> Vec<Hit> {
        let mut titles: HashMap<&str, String> = HashMap::new();
        let mut hits = Vec::new();
        for decision in ledger.current() {
            let task = decision.task.as_deref().unwrap_or_default();
            let named = titles.entry(task).or_insert_with(|| match task {
                "" => String::new(),
                task => title(task),
            });
            let older = ledger.replaced(decision.id);
            let chain: Vec<&Decision> = [decision].into_iter().chain(older).collect();
            let own = [named.clone()]
                .into_iter()
                .chain(chain.iter().map(|d| {
                    let asked = d.asked.as_deref().unwrap_or_default();
                    format!("{}\n{asked}\n{}", d.settles, d.words)
                }))
                .collect::<Vec<_>>()
                .join("\n");
            let own = (self.score(&own), self.score(named));
            let copy = best
                .get(&decision.id)
                .map_or(Default::default(), |hit| (hit.matched, hit.titled));
            let (matched, titled) = own.max(copy);
            if matched > Matched::default() {
                let standing = asker.standing(ledger, decision);
                hits.push(Hit {
                    state: standing.state,
                    tier: Tier::Ledger,
                    near: standing.near,
                    matched,
                    titled,
                    newest: decision.said.to_string(),
                    head: standing.line(decision),
                    lines: older.iter().map(|o| format!("supersedes {}", o.line())).collect(),
                    quotes: chain.iter().map(|d| d.words.folded()).collect(),
                    line_quotes: Vec::new(),
                });
            }
        }
        hits
    }
}
