//! `co recall`: the record a bare id names, whole, then the records that carry the owner's words on a re-ask's terms
//! and their words, best first.

use co_core::company::OWNER;
use co_core::{DecisionId, Guide, Okapi, Refusal, STOPWORDS, pattern};
use co_store::task::{TaskFile, Tasks};
use regex::{Regex, RegexBuilder, RegexSet, RegexSetBuilder};
use serde::Deserialize;
use std::cmp::{Ordering, Reverse};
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
pub(crate) static OWNER_QUOTE: LazyLock<Regex> = pattern!(&format!(
    r#"{}\b[^"\n]{{0,80}}?\b(20\d\d-\d\d-\d\d)[^"\n]{{0,60}}?"([^"\n]{{2,}})""#,
    regex::escape(OWNER)
));

/// A date in a line, which dates the line.
static DATE: LazyLock<Regex> = pattern!(r"\b(20\d\d-\d\d-\d\d)\b");

/// A Markdown heading of any level, and its text.
static HEADING: LazyLock<Regex> = pattern!(r"^#{1,6}\s+(.*\S)");

/// A hit prints this many of its lines.
const LINES: usize = 3;

/// The company's decision record, whose entries recall reads as the ledger's.
const DECISIONS_MD: &str = "docs/decisions.md";

/// Where a record comes from, which ranks hits that match as many terms: the ledger and `docs/decisions.md` first,
/// then the task files, then meetings, then the company's own texts, then messages and threads, which only relay the
/// owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    /// The ledger's rows and `docs/decisions.md`'s entries.
    Ledger,
    /// A task's intake, plan, discovery and questions.
    TaskFiles,
    /// A task's meetings, whose decision lines print.
    Meetings,
    /// The company's own texts, whose matching lines print, the owner's or not.
    Guides,
    /// Messages and review threads.
    Relays,
}

/// A searched record: a task file, one `## ` section of a questions.md or meetings.md, a `docs/decisions.md` entry, a
/// section of one of the company's own texts, a message or a thread; its numbered lines and the task title it is matched
/// with.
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
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Matched {
    phrases: usize,
    words: usize,
}

/// What a search finds in a record's text.
struct Looked {
    phrases: usize,
    /// How often it holds each word of the search.
    counts: Vec<usize>,
    /// How many words it has.
    length: usize,
}

/// How well a record answers a search. The more phrases rank first, so an exact phrase beats a record that only shares
/// its words; then the words it holds, each by how few records hold it and how long this one is.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Answer {
    matched: Matched,
    weight: f64,
}

/// The records of one search, against which each is weighed.
struct Records {
    texts: Okapi,
    /// How many hold each word of the search.
    holding: Vec<usize>,
}

/// A record that matches: its tier, how well it answers the search, its newest date, and the lines it prints.
#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    /// Whether it is a decision that holds.
    state: State,
    tier: Tier,
    near: Nearness,
    answer: Answer,
    newest: String,
    head: String,
    lines: Vec<String>,
    /// The quotes it holds, folded.
    quotes: BTreeSet<String>,
    /// The quotes on each printed line, so a quote the ledger records leaves the line that copies it.
    line_quotes: Vec<BTreeSet<String>>,
}

/// The hits of one search, best first, and how much a record could hold: every term and every word.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hits {
    hits: Vec<Hit>,
    /// How many of them, the first, its bare ids name.
    named: usize,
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
    /// Each of those words alone, in the same order.
    each: Vec<Regex>,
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
        let lines: Vec<&str> = text.lines().collect();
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
        let lines: Vec<&str> = text.lines().collect();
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

    /// The sections of one of the company's own texts, each from a heading of any level to the next, and the lines above
    /// the first; none for `docs/decisions.md`, whose entries are records of their own.
    pub fn of_guide(guide: &Guide) -> Vec<Unit> {
        let mut units: Vec<Unit> = Vec::new();
        if guide.file == DECISIONS_MD {
            return units;
        }
        let mut code = false;
        for (n, line) in numbered(&guide.text) {
            code ^= line.trim_start().starts_with("```");
            let heading = HEADING.captures(&line).filter(|_| !code).and_then(|found| found.get(1));
            match units.last_mut() {
                Some(section) if heading.is_none() => section.lines.push((n, line)),
                _ => units.push(Unit {
                    tier: Tier::Guides,
                    task: String::new(),
                    title: String::new(),
                    file: guide.file.clone(),
                    heading: heading.map_or_else(String::new, |heading| heading.as_str().to_owned()),
                    lines: vec![(n, line)],
                }),
            }
        }
        units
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
        let first = status.lines().next().unwrap_or_default();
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
        #[expect(clippy::expect_used, reason = "an escaped id always makes a pattern")]
        let named = Regex::new(&format!(r"\b{}\b", regex::escape(id))).expect("an escaped id is a valid regex");
        let citing = units
            .iter()
            .filter(|unit| unit.entry().is_some_and(|other| other != id) && named.is_match(&unit.text()))
            .map(|unit| format!("named by {}", unit.head()));
        Hit {
            state: State::Unknown,
            tier: Tier::Ledger,
            near: Nearness::Company,
            answer: Answer::default(),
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
    text.lines()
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
    /// Better first: what is not over, then what answers the search better, then the earlier tier, then the more local
    /// decision, then the newer.
    fn better(&self, other: &Hit) -> Ordering {
        let over = |hit: &Hit| hit.state.over().is_some();
        over(self)
            .cmp(&over(other))
            .then_with(|| other.answer.total_cmp(&self.answer))
            .then_with(|| (self.tier, self.near).cmp(&(other.tier, other.near)))
            .then_with(|| other.newest.cmp(&self.newest))
    }

    /// The place among the printed: what is not over, then more terms as phrases, then the earlier tier, then the more
    /// local decision.
    fn printed(&self) -> (bool, Reverse<usize>, Tier, Nearness) {
        (
            self.state.over().is_some(),
            Reverse(self.answer.matched.phrases),
            self.tier,
            self.near,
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

    /// The best `limit` hits as `co recall` prints them, the decisions first and of
    /// those the most local ones, each head
    /// line ending in its strength, or that none matches; above them, once, that the
    /// owner's words decide, when one is a
    /// decision that holds. Then the ids of up to `limit` decisions that are over and left out, though they answer the
    /// search as well as the last of the best.
    pub fn text(&self, limit: usize) -> String {
        let (shown, rest) = self.hits.split_at(limit.min(self.hits.len()));
        let Some(last) = shown.last() else {
            return format!("none: no record of {OWNER}'s words matches\n");
        };
        let left: Vec<String> = rest
            .iter()
            .filter(|hit| hit.answer.total_cmp(&last.answer).is_ge())
            .filter_map(|hit| hit.state.over())
            .take(limit)
            .map(|id| id.to_string())
            .collect();
        let left = match left.is_empty() {
            true => String::new(),
            false => format!("over, and matching as well: {}\n", left.join(", ")),
        };
        let mut shown: Vec<&Hit> = shown.iter().collect();
        let named = self.named.min(shown.len());
        shown[named..].sort_by_key(|hit| hit.printed());
        let hits: String = shown
            .iter()
            .map(|hit| {
                let lines: String = hit.lines.iter().map(|line| format!("    {line}\n")).collect();
                let strength = Strength {
                    held: hit.answer.matched,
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
        let said: Vec<&str> = decision.words.lines().collect();
        if said.iter().filter(|line| !line.trim().is_empty()).count() > 1 {
            lines.push(format!("words: \"{}\"", decision.words.one_line()));
        }
        lines.extend(older.iter().map(|o| format!("supersedes {}", o.line())));
        lines.extend(newer.iter().map(|n| format!("superseded by {}", n.line())));
        Some(Hit {
            state: standing.state,
            tier: Tier::Ledger,
            near: standing.near,
            answer: Answer::default(),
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

impl Answer {
    /// Whether the record holds anything of the search.
    fn matches(&self) -> bool {
        self.matched != Matched::default()
    }

    /// The order by phrases, then by weight.
    fn total_cmp(&self, other: &Answer) -> Ordering {
        let phrases = self.matched.phrases.cmp(&other.matched.phrases);
        phrases.then_with(|| self.weight.total_cmp(&other.weight))
    }
}

impl Records {
    /// The records `looked` at for `words` words.
    fn of(looked: &[Looked], words: usize) -> Records {
        let holding = |word: usize| looked.iter().filter(|record| record.counts[word] > 0).count();
        Records {
            texts: Okapi::of(looked.iter().map(|record| record.length)),
            holding: (0..words).map(holding).collect(),
        }
    }

    /// How well the record `looked` at answers the search.
    fn answer(&self, looked: &Looked) -> Answer {
        let held = looked.counts.iter().zip(&self.holding).filter(|(count, _)| **count > 0);
        Answer {
            matched: Matched {
                phrases: looked.phrases,
                words: held.clone().count(),
            },
            weight: held
                .map(|(&count, &holding)| self.texts.weight(holding, count, looked.length))
                .sum(),
        }
    }
}

/// A current decision as a search reads it: its task's title, what it and those it superseded settle, were asked and
/// say.
struct Sought<'l> {
    decision: &'l Decision,
    text: String,
}

impl<'l> Sought<'l> {
    /// Each current decision of `ledger`, `title` naming its task.
    fn of(ledger: &'l Ledger, title: impl Fn(&str) -> String) -> Vec<Sought<'l>> {
        let mut titles: HashMap<&str, String> = HashMap::new();
        let current = ledger.current().map(|decision| {
            let task = decision.task.as_deref().unwrap_or_default();
            let named = titles.entry(task).or_insert_with(|| match task {
                "" => String::new(),
                task => title(task),
            });
            let chain = [decision].into_iter().chain(ledger.replaced(decision.id));
            let said = chain.map(|one| {
                let asked = one.asked.as_deref().unwrap_or_default();
                format!("{}\n{asked}\n{}", one.settles, one.words)
            });
            let text = [named.clone()].into_iter().chain(said).collect::<Vec<_>>().join("\n");
            Sought { decision, text }
        });
        current.collect()
    }

    /// Its hit, with those it superseded under it.
    fn hit(&self, answer: Answer, ledger: &Ledger, asker: &Asker<'_, impl Tasks + ?Sized>) -> Hit {
        let decision = self.decision;
        let older = ledger.replaced(decision.id);
        let standing = asker.standing(ledger, decision);
        Hit {
            state: standing.state,
            tier: Tier::Ledger,
            near: standing.near,
            answer,
            newest: decision.said.to_string(),
            head: standing.line(decision),
            lines: older.iter().map(|o| format!("supersedes {}", o.line())).collect(),
            quotes: [decision].into_iter().chain(older).map(|d| d.words.folded()).collect(),
            line_quotes: Vec::new(),
        }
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
        let one = |pattern: &str| {
            RegexBuilder::new(pattern)
                .case_insensitive(true)
                .build()
                .map_err(|e| Refusal::new(format!("recall's terms do not compile: {e}")))
        };
        let patterns: Vec<String> = words
            .iter()
            .map(|word| format!(r"\b{}\b", regex::escape(word)))
            .collect();
        Ok(Recall {
            phrases: set(terms.iter().map(|term| regex::escape(term)).collect())?,
            words: set(patterns.clone())?,
            each: patterns.iter().map(|word| one(word)).collect::<Result<_, _>>()?,
            named: terms.iter().filter_map(|term| term.parse().ok()).collect(),
        })
    }

    /// What `text` holds of the search.
    fn look(&self, text: &str) -> Looked {
        let mut counts = vec![0; self.words.len()];
        for word in self.words.matches(text).iter() {
            counts[word] = self.each[word].find_iter(text).count();
        }
        Looked {
            phrases: self.phrases.matches(text).iter().count(),
            counts,
            length: text.split_whitespace().count(),
        }
    }

    /// How much of the search the line `text` holds.
    fn score(&self, text: &str) -> Matched {
        Matched {
            phrases: self.phrases.matches(text).iter().count(),
            words: self.words.matches(text).iter().count(),
        }
    }

    /// The records the bare ids name, each whole, then every record that holds a term or a word of one and carries the
    /// owner's words or is the company's own text, best first: the decisions that are over last, then terms as
    /// phrases, then words by how few records
    /// hold them and how long the record is, then the tier, then the decision nearest to `asker`'s work, then newest.
    /// `units` come in the order ties keep: `docs/decisions.md`, the task files, meetings, the company's own texts, then
    /// messages and threads. A
    /// quote the ledger records prints as its current decision, at the best rank of any record that holds it, `title`
    /// naming each decision's task; any other quote prints once, under the best-ranked
    /// record that holds it, and a named
    /// record prints once, first.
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
        let decisions = Sought::of(ledger, title);
        let looked: Vec<Looked> = units
            .iter()
            .map(|unit| self.look(&unit.text()))
            .chain(decisions.iter().map(|sought| self.look(&sought.text)))
            .collect();
        let records = Records::of(&looked, self.words.len());
        let (of_units, of_decisions) = looked.split_at(units.len());
        let others: Vec<Hit> = units
            .iter()
            .zip(of_units)
            .filter_map(|(unit, looked)| self.hit(unit, records.answer(looked)))
            .collect();
        let held = ledger.quotes();
        let mut best: HashMap<DecisionId, &Hit> = HashMap::new();
        for hit in &others {
            let ids: BTreeSet<DecisionId> = hit.quotes.iter().filter_map(|q| held.get(q).copied()).collect();
            for id in ids {
                if best.get(&id).is_none_or(|b| hit.answer.total_cmp(&b.answer).is_gt()) {
                    best.insert(id, hit);
                }
            }
        }
        let answers = of_decisions.iter().map(|looked| records.answer(looked));
        let mut hits: Vec<Hit> = decisions
            .into_iter()
            .zip(answers)
            .filter_map(|(sought, own)| {
                let copy = best.get(&sought.decision.id).map(|hit| hit.answer);
                let answer = copy.filter(|copy| copy.total_cmp(&own).is_gt()).unwrap_or(own);
                answer.matches().then(|| sought.hit(answer, ledger, asker))
            })
            .collect();
        hits.extend(others.into_iter().filter_map(|hit| hit.without(&held)));
        hits.sort_by(Hit::better);
        let heads: BTreeSet<String> = named.iter().map(|hit| hit.head.clone()).collect();
        let mut printed: BTreeSet<String> = BTreeSet::new();
        let mut kept: Vec<Hit> = Vec::new();
        for hit in named {
            if kept.iter().all(|k| k.head != hit.head) {
                printed.extend(hit.quotes.iter().cloned());
                kept.push(hit);
            }
        }
        let named = kept.len();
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
            named,
            of: Matched {
                phrases: self.phrases.len(),
                words: self.words.len(),
            },
        }
    }

    /// The unit's hit, when it matches a term and holds lines to print: the owner's for most units, the decisions for a
    /// meeting.
    fn hit(&self, unit: &Unit, answer: Answer) -> Option<Hit> {
        match unit.tier {
            _ if !answer.matches() => None,
            Tier::Meetings => Recall::meeting(unit, answer),
            Tier::Guides => Some(self.guide(unit, answer)),
            _ => self.said(unit, answer),
        }
    }

    /// A matched record that holds the owner's lines prints them: its answers first, then the lines that hold the most
    /// of the search, newest first.
    fn said(&self, unit: &Unit, answer: Answer) -> Option<Hit> {
        let said: Vec<&Numbered> = unit
            .lines
            .iter()
            .filter(|(_, line)| OWNER_QUOTE.is_match(line) || ANSWERED.is_match(line))
            .collect();
        if said.is_empty() {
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
            answer,
            newest: said.iter().map(|(_, line)| newest(line)).max().unwrap_or_default(),
            head: unit.head(),
            lines: shown.iter().map(|(n, line)| format!(":{n} {}", line.trim())).collect(),
            quotes: line_quotes.iter().flatten().cloned().collect(),
            line_quotes,
        })
    }

    /// A matched section of the company's own texts prints the lines that hold the most of the search, in their order.
    fn guide(&self, unit: &Unit, answer: Answer) -> Hit {
        let scored = unit.lines.iter().map(|line| (self.score(&line.1), line));
        let mut shown: Vec<(Matched, &Numbered)> = scored.filter(|(held, _)| *held != Matched::default()).collect();
        shown.sort_by_key(|(held, _)| Reverse(*held));
        shown.truncate(LINES);
        shown.sort_by_key(|(_, (n, _))| *n);
        Hit {
            state: State::Unknown,
            tier: Tier::Guides,
            near: Nearness::Company,
            answer,
            newest: String::new(),
            head: unit.head(),
            lines: shown
                .iter()
                .map(|(_, (n, line))| format!(":{n} {}", line.trim()))
                .collect(),
            quotes: BTreeSet::new(),
            line_quotes: Vec::new(),
        }
    }

    /// A matched meeting prints its decision lines.
    fn meeting(unit: &Unit, answer: Answer) -> Option<Hit> {
        let decided: Vec<&Numbered> = unit
            .lines
            .iter()
            .filter(|(_, line)| line.starts_with("Decision:") || line.starts_with("- **Decided**"))
            .collect();
        if decided.is_empty() {
            return None;
        }
        Some(Hit {
            state: State::Unknown,
            tier: Tier::Meetings,
            near: Nearness::Elsewhere,
            answer,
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
}
