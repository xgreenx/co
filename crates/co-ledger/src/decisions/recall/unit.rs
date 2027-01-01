//! The records `co recall` searches: a table row, a list item or a paragraph of a task's file, a `docs/decisions.md`
//! entry, a part of one of the company's own texts, of a message or a thread.

use std::sync::LazyLock;

use co_core::{
    ChatTaskId,
    OneLine as _,
    TaskId,
    company::OWNER,
    pattern,
};
use co_store::{
    store::MESSAGES,
    task::TaskFile,
};
use regex::Regex;
use serde::Deserialize;

use crate::{
    guides::Guide,
    log::{
        LogError,
        Rows,
    },
    text::Words,
};

use super::OWNER_DATE;

/// The owner's quote as the store records it: `<owner>, 2026-01-31 ~10:00 UTC: "keep both shelves"`, or without a date
/// where a colon in the owner's own sentence leads to it, as in `**Answer (<owner>):** "keep both shelves"`. A quote
/// that the owner's name only stands before, as in `<owner>'s "go"`, is a mention.
static OWNER_QUOTE: LazyLock<Regex> = pattern!(&format!(
    r#"{}\b(?:[^"\n]{{0,80}}?\b20\d\d-\d\d-\d\d[^"\n]{{0,60}}?|(?:[^".;\n]|\.[^"\s]){{0,80}}?:[*_)\s]*)"([^"\n]{{2,}})""#,
    regex::escape(&OWNER)
));

/// A line that is a quote from its start, as the owner's words stand under a heading that names them and the day.
static QUOTED: LazyLock<Regex> =
    pattern!(r#"^(?:[-*] |\d+\. )?(?:> ?([^>\s].+)|"([^"\n]{2,})")"#);

/// The line of a meeting that says the owner decided it: what follows under the same heading is what they decided.
static DECIDED: LazyLock<Regex> = pattern!(&format!(
    r"(?i:\bdecided) by \**{}\b",
    regex::escape(&OWNER)
));

/// The owner's name.
static NAMED: LazyLock<Regex> = pattern!(&format!(r"\b{}\b", regex::escape(&OWNER)));

/// A day as a text writes it.
static DAY: LazyLock<Regex> = pattern!(r"\b20\d\d-\d\d-\d\d\b");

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
    /// What stands above its lines and makes them the owner's words.
    said: Said,
    /// The day that stands above it: of the owner's decision in a meeting, else of the nearest heading with one.
    day: Option<String>,
}

/// What stands above a part and makes its lines the owner's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Said {
    /// Nothing: the owner's words are the quotes that name them.
    Named,
    /// Its heading names the owner and a day: a line that is a quote from its start is theirs too.
    Headed,
    /// The owner decided what its section of a meeting says.
    Decided,
}

/// A line with its number in its file, from 1.
pub type Numbered = (usize, String);

/// A message, as recall reads it. A member's may quote the owner; one from a chat never does, whatever its text says.
#[derive(Clone, Copy, Debug)]
pub struct Relay<'m> {
    /// Its id.
    pub id: &'m str,
    /// Who sent it, as the messages log writes it.
    pub sender: &'m str,
    /// The sender's name on the staff.
    pub name: &'m str,
    /// The address the sender wrote.
    pub address: &'m str,
    /// What it says.
    pub text: &'m str,
}

/// A line of the messages log: a `sent` one is a message.
#[derive(Debug, Deserialize)]
struct Relayed {
    #[serde(default)]
    kind: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    sender: String,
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

/// What the owner decided in a section of a meeting.
struct Decided {
    /// The level of the section's heading.
    level: usize,
    /// When they did.
    day: Option<String>,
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
        let mut decided = None;
        for (n, line) in text.lines().enumerate() {
            let fence = line.trim_start().starts_with("```");
            let heading = HEADING.captures(line).filter(|_| !code);
            let row = lines.last().is_some_and(|(_, line)| line.starts_with(ROW));
            let starts = heading.is_some()
                || line.trim().is_empty()
                || ITEM.is_match(line)
                || (fence && row);
            if !code && starts {
                parts.extend(self.part(
                    &headings,
                    std::mem::take(&mut lines),
                    &mut decided,
                ));
            }
            code ^= fence;
            match heading.map(|found| found.extract()) {
                Some((_, [marks, heading])) => {
                    headings.retain(|(level, _)| *level < marks.len());
                    headings.push((marks.len(), heading));
                    decided = decided.filter(|of: &Decided| of.level < marks.len());
                }
                None if line.trim().is_empty() && lines.is_empty() => {}
                None => lines.push((n + 1, line.to_owned())),
            }
        }
        parts.extend(self.part(&headings, lines, &mut decided));
        parts
    }

    /// The part `lines` are, under `headings`, each with its level; none for a rule or no line. `decided` is what the
    /// owner decided above it under the same heading, and a line that says so begins it.
    fn part(
        &self,
        headings: &[(usize, &str)],
        lines: Vec<Numbered>,
        decided: &mut Option<Decided>,
    ) -> Option<Unit> {
        if lines.iter().all(|(_, line)| RULE.is_match(line)) {
            return None;
        }
        let headed = headings.iter().rev().find_map(|(_, heading)| day(heading));
        if self.tier == Tier::Meetings
            && let Some((_, line)) = lines.iter().find(|(_, line)| DECIDED.is_match(line))
        {
            *decided = Some(Decided {
                level: headings.last().map_or(0, |(level, _)| *level),
                day: day(line).or_else(|| headed.clone()),
            });
        }
        let named = headings
            .last()
            .is_some_and(|(_, heading)| NAMED.is_match(heading) && DAY.is_match(heading));
        let (said, day) = match decided {
            Some(decided) => (Said::Decided, decided.day.clone()),
            None if named => (Said::Headed, headed),
            None => (Said::Named, headed),
        };
        let under = |least: usize| {
            let named = headings.iter().filter(|(level, _)| *level >= least);
            named
                .map(|(_, heading)| heading.trim())
                .collect::<Vec<_>>()
                .join(" / ")
        };
        Some(Unit {
            tier: self.tier,
            task: self.task.to_owned(),
            title: self.title.to_owned(),
            file: self.file.to_owned(),
            heading: under(2),
            above: under(1),
            lines,
            said,
            day,
        })
    }
}

/// The last day that `text` names.
fn day(text: &str) -> Option<String> {
    DAY.find_iter(text)
        .last()
        .map(|day| day.as_str().to_owned())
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

    /// The sections of a skill: an item of one says little without those beside it.
    pub fn of_skill(skill: &Guide) -> Vec<Unit> {
        let mut sections: Vec<Unit> = Vec::new();
        for part in Unit::of_guide(skill) {
            match sections.last_mut() {
                Some(section) if section.above == part.above => {
                    section.lines.extend(part.lines);
                }
                _ => sections.push(part),
            }
        }
        sections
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
        let starts: Vec<usize> = (0..lines.len())
            .filter(|&n| lines[n].starts_with("- **D-"))
            .collect();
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
                    heading: entry
                        .split_once("**")
                        .map_or(entry, |(heading, _)| heading)
                        .to_owned(),
                    above: String::new(),
                    lines: (from..to).map(|n| (n + 1, lines[n].to_owned())).collect(),
                    said: Said::Named,
                    day: None,
                }
            })
            .collect()
    }

    /// Each message the messages log's text holds as sent, by its parts.
    pub fn of_messages(log: &str) -> Result<Vec<Unit>, LogError> {
        Ok(Relayed::rows(log)?
            .into_iter()
            .filter(|m| m.kind == "sent")
            .flat_map(|m| {
                Unit::of_message(Relay {
                    id: &m.id,
                    sender: &m.sender,
                    name: &m.name,
                    address: &m.address,
                    text: &m.text,
                })
            })
            .collect())
    }

    /// The parts of a message, headed by who sent it to which address: the same units wherever co read it, so a message
    /// read twice is one `file`. One from a chat has none: its text never speaks for the owner.
    pub fn of_message(message: Relay<'_>) -> Vec<Unit> {
        let Relay {
            id,
            sender,
            name,
            address,
            text,
        } = message;
        if sender.parse::<ChatTaskId>().is_ok() {
            return Vec::new();
        }
        let place = Place {
            tier: Tier::Relays,
            task: "",
            title: "",
            file: &format!("message {id}"),
        };
        let mut parts = place.parts(text);
        for part in &mut parts {
            part.heading = format!("{name} to {address}");
        }
        parts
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
    pub fn text(&self) -> String {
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

    /// The owner's words in it, folded: each quote that names them or stands under their heading, or all of it where they
    /// decided it.
    pub(crate) fn quotes(&self) -> Vec<String> {
        let lines = self.lines.iter().map(|(_, line)| line.as_str());
        if self.said == Said::Decided {
            return vec![lines.collect::<Vec<_>>().join(" ").folded()];
        }
        let quoted = lines.flat_map(|line| {
            let mut quotes: Vec<&str> = OWNER_QUOTE
                .captures_iter(line)
                .filter_map(|quote| Some(quote.get(1)?.as_str()))
                .collect();
            if quotes.is_empty()
                && self.said == Said::Headed
                && let Some(quote) = QUOTED.captures(line)
            {
                quotes.extend(
                    quote
                        .get(1)
                        .or_else(|| quote.get(2))
                        .map(|quote| quote.as_str()),
                );
            }
            quotes
        });
        quoted.map(|quote| quote.folded()).collect()
    }

    /// The day above it, where no line of its own dates the owner's words.
    pub(crate) fn dated_above(&self) -> Option<&str> {
        let own = self.lines.iter().any(|(_, line)| OWNER_DATE.is_match(line));
        self.day.as_deref().filter(|_| !own)
    }

    /// The id a `docs/decisions.md` entry's heading starts with, `D-001`; none for any other record.
    pub fn entry(&self) -> Option<&str> {
        match self.file == DECISIONS_MD {
            true => self.heading.split_whitespace().next(),
            false => None,
        }
    }
}
