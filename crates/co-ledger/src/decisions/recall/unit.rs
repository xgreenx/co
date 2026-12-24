//! The records `co recall` searches: a table row, a list item or a paragraph of a task's file, a `docs/decisions.md`
//! entry, a part of one of the company's own texts, of a message or a thread.

use std::sync::LazyLock;

use co_core::company::OWNER;
use co_core::{OneLine as _, TaskId, pattern};
use co_store::store::MESSAGES;
use co_store::task::TaskFile;
use regex::Regex;
use serde::Deserialize;

use crate::guides::Guide;
use crate::log::{LogError, Rows};
use crate::text::Words;

/// The owner's dated quote as the store records it: `<owner>, 2026-01-31 ~10:00 UTC: "keep both shelves"`.
static OWNER_QUOTE: LazyLock<Regex> = pattern!(&format!(
    r#"{}\b[^"\n]{{0,80}}?\b(20\d\d-\d\d-\d\d)[^"\n]{{0,60}}?"([^"\n]{{2,}})""#,
    regex::escape(&OWNER)
));

/// A Markdown heading: its marks, then its text.
static HEADING: LazyLock<Regex> = pattern!(r"^(#+) (.*)");

/// A line that starts a table row or a list item.
static ITEM: LazyLock<Regex> = pattern!(r"^(?:[-*|] ?\S|\d+\. )");

/// A line that starts a table row.
const ROW: char = '|';

/// A table's or a section's rule, which says nothing.
static RULE: LazyLock<Regex> = pattern!(r"^[|\s:-]*$");

/// The company's decision record, whose entries recall reads as the ledger's.
const DECISIONS_MD: &str = "docs/decisions.md";

/// Where a record comes from, in the order ties keep: the ledger and `docs/decisions.md` first,
/// then the task files, then meetings, then the company's own texts, then messages and threads, which only relay the
/// owner.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Tier {
    /// The ledger's rows and `docs/decisions.md`'s entries.
    Ledger,
    /// A task's intake, plan, discovery and questions.
    TaskFiles,
    /// A task's meetings.
    Meetings,
    /// The company's own texts, which hold no word of the owner's by themselves.
    Guides,
    /// Messages and review threads.
    Relays,
}

/// A searched record: its numbered lines, where they stand, and what stands above them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unit {
    /// Where it comes from.
    pub tier: Tier,
    /// Its task, `""` for none.
    pub task: String,
    /// Its task's title, which its head line names when no heading does.
    pub title: String,
    /// Its file, or the message it is.
    pub file: String,
    /// Its section's heading under those above it, less the file's own; `""` for none.
    pub heading: String,
    /// Every heading above it, the file's own too, which a search reads with its lines.
    above: String,
    /// Its lines, each with its number in the file.
    pub lines: Vec<Numbered>,
}

/// A line with its number in its file, from 1.
pub type Numbered = (usize, String);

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

impl Rows for Relayed {
    const LOG: &'static str = MESSAGES;
}

/// Where the parts of one text stand.
struct Place<'p> {
    tier: Tier,
    task: &'p str,
    title: &'p str,
    file: &'p str,
}

impl Place<'_> {
    /// Each table row, list item and paragraph of `text`, under the headings above it. What is indented under an item is
    /// the item's. A block of code is of the part it stands in, its blank lines and comments too; under a table row it is
    /// a part of its own.
    fn parts(&self, text: &str) -> Vec<Unit> {
        let mut parts = Vec::new();
        let mut headings: Vec<(usize, &str)> = Vec::new();
        let mut lines: Vec<Numbered> = Vec::new();
        let mut code = false;
        for (n, line) in text.lines().enumerate() {
            let fence = line.trim_start().starts_with("```");
            let heading = HEADING.captures(line).filter(|_| !code);
            let row = lines.last().is_some_and(|(_, line)| line.starts_with(ROW));
            let starts = heading.is_some() || line.trim().is_empty() || ITEM.is_match(line) || (fence && row);
            if !code && starts {
                parts.extend(self.part(&headings, std::mem::take(&mut lines)));
            }
            code ^= fence;
            match heading.map(|found| found.extract()) {
                Some((_, [marks, heading])) => {
                    headings.retain(|(level, _)| *level < marks.len());
                    headings.push((marks.len(), heading));
                }
                None if line.trim().is_empty() && lines.is_empty() => {}
                None => lines.push((n + 1, line.to_owned())),
            }
        }
        parts.extend(self.part(&headings, lines));
        parts
    }

    /// The part `lines` are, under `headings`, each with its level; none for a rule or no line.
    fn part(&self, headings: &[(usize, &str)], lines: Vec<Numbered>) -> Option<Unit> {
        if lines.iter().all(|(_, line)| RULE.is_match(line)) {
            return None;
        }
        let under = |least: usize| {
            let named = headings.iter().filter(|(level, _)| *level >= least);
            named.map(|(_, heading)| heading.trim()).collect::<Vec<_>>().join(" / ")
        };
        Some(Unit {
            tier: self.tier,
            task: self.task.to_owned(),
            title: self.title.to_owned(),
            file: self.file.to_owned(),
            heading: under(2),
            above: under(1),
            lines,
        })
    }
}

impl Unit {
    /// A task file's rows, items and paragraphs.
    pub fn of_file(task: &TaskId, title: &str, file: TaskFile, text: &str) -> Vec<Unit> {
        let tier = match file {
            TaskFile::Meetings => Tier::Meetings,
            _ => Tier::TaskFiles,
        };
        let place = Place {
            tier,
            task: task.as_str(),
            title,
            file: file.name(),
        };
        place.parts(text)
    }

    /// The rows, items and paragraphs of one of the company's own texts; none for `docs/decisions.md`, whose entries are
    /// records of their own.
    pub fn of_guide(guide: &Guide) -> Vec<Unit> {
        if guide.file == DECISIONS_MD {
            return Vec::new();
        }
        let place = Place {
            tier: Tier::Guides,
            task: "",
            title: "",
            file: &guide.file,
        };
        place.parts(&guide.text)
    }

    /// The rows, items and paragraphs of a review thread of `task`.
    pub fn of_thread(task: &TaskId, name: &str, text: &str) -> Vec<Unit> {
        let place = Place {
            tier: Tier::Relays,
            task: task.as_str(),
            title: "",
            file: &format!("threads/{name}"),
        };
        place.parts(text)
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
                    above: String::new(),
                    lines: (from..to).map(|n| (n + 1, lines[n].to_owned())).collect(),
                }
            })
            .collect()
    }

    /// Each message the messages log's text holds as sent, by its parts.
    pub fn of_messages(log: &str) -> Result<Vec<Unit>, LogError> {
        Ok(Relayed::rows(log)?
            .into_iter()
            .filter(|m| m.kind == "sent")
            .flat_map(|m| Unit::of_message(&m.id, &format!("{} to {}", m.name, m.address), &m.text))
            .collect())
    }

    /// The parts of the message `id`, headed by who sent it to which address: the same units wherever co read it, so a
    /// message read twice is one `file`.
    pub fn of_message(id: &str, heading: &str, text: &str) -> Vec<Unit> {
        let place = Place {
            tier: Tier::Relays,
            task: "",
            title: "",
            file: &format!("message {id}"),
        };
        let mut parts = place.parts(text);
        for part in &mut parts {
            part.heading = heading.to_owned();
        }
        parts
    }

    /// The task title `status.md`'s text gives, its first line less `# ` and the task id.
    pub fn title(task: &str, status: &str) -> String {
        let first = status.lines().next().unwrap_or_default();
        let first = first.strip_prefix("# ").unwrap_or(first);
        first.strip_prefix(task).unwrap_or(first).trim().to_owned()
    }

    /// Its head line in `co recall`: its task, heading or title, and file.
    pub(crate) fn head(&self) -> String {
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

    /// Its lines in one text, after the headings above them.
    pub(crate) fn text(&self) -> String {
        [self.above.as_str()]
            .into_iter()
            .chain(self.lines.iter().map(|(_, line)| line.as_str()))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Its lines as one, after the number of the first.
    pub(crate) fn numbered(&self) -> String {
        let text: Vec<&str> = self.lines.iter().map(|(_, line)| line.as_str()).collect();
        let first = self.lines.first().map_or(1, |(n, _)| *n);
        format!(":{first} {}", text.join(" ").one_line())
    }

    /// The owner's dated quotes in it, folded.
    pub(crate) fn quotes(&self) -> Vec<String> {
        let quoted = self.lines.iter().flat_map(|(_, line)| OWNER_QUOTE.captures_iter(line));
        quoted
            .filter_map(|quote| Some(quote.get(2)?.as_str().folded()))
            .collect()
    }

    /// The id a `docs/decisions.md` entry's heading starts with, `D-001`; none for any other record.
    pub(crate) fn entry(&self) -> Option<&str> {
        match self.file == DECISIONS_MD {
            true => self.heading.split_whitespace().next(),
            false => None,
        }
    }
}
