//! What the owner said, as a task's `intake.md` quotes it.

use std::sync::LazyLock;

use co_core::{
    company::OWNER,
    pattern,
    regex::Regex,
};

use super::{
    Decision,
    Said,
    first,
};
use crate::text::Words;

/// One line of an `intake.md` that quotes the owner: `- **<owner>, 2026-12-17T09:30Z, chat** (dev-1): "Yes, red."`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Saying {
    /// Its line in the file, from 1.
    pub number: usize,
    /// When the owner said it.
    pub said: Said,
    /// The owner's words, without the quotes around them. Where the line quotes twice, both quotes and what stands
    /// between them, each in its quotes.
    pub words: String,
    /// The whole line.
    pub line: String,
    folded: String,
}

/// The first day of a line's head, with its time where one stands there: `2026-12-17T09:30Z` or `2026-12-17 ~09:30Z`.
static SAID: LazyLock<Regex> =
    pattern!(r"\b(\d{4}-\d{2}-\d{2})(?:(?:T| ~?)(\d{2}:\d{2}(?::\d{2})?)Z?)?\b");

/// The brackets that may follow a line's head, whose quotes are none of the owner's words.
static BRACKETS: LazyLock<Regex> = pattern!(r"^\s*\((?:[^()]|\([^()]*\))*\)");

impl Saying {
    /// The lines of `intake` that quote the owner and say when, in the file's order.
    pub fn all(intake: &str) -> Vec<Saying> {
        let start = format!("- **{OWNER}");
        let lines = intake.lines().zip(1..);
        lines
            .filter_map(|(line, number)| {
                Saying::of(line, number, line.strip_prefix(&start)?)
            })
            .collect()
    }

    /// The saying of `line`, whose text behind the owner's name is `rest`; none where that name goes on, or the line
    /// has no words in quotes or no day.
    fn of(line: &str, number: usize, rest: &str) -> Option<Saying> {
        if rest.starts_with(char::is_alphanumeric) {
            return None;
        }
        let (head, behind) = rest.split_once("**")?;
        let brackets = BRACKETS.find(behind).map_or(0, |found| found.end());
        let open = brackets + behind[brackets..].find('"')?;
        let close = behind.rfind('"').filter(|&close| close > open)?;
        let found = SAID
            .captures(head)
            .or_else(|| SAID.captures(&behind[..open]))?;
        let said = match found.get(2) {
            Some(time) => format!("{}T{}Z", &found[1], time.as_str()),
            None => found[1].to_owned(),
        };
        let words = &behind[open + 1..close];
        let twice = words.replace("\\\"", "").contains('"');
        let words = if twice { &behind[open..=close] } else { words };
        let words = words.replace("\\\"", "\"");
        if words.trim().is_empty() {
            return None;
        }
        Some(Saying {
            number,
            said: said.parse().ok()?,
            folded: words.folded(),
            words,
            line: line.to_owned(),
        })
    }

    /// Which of `sayings` holds the words of `decision`: one of the same day, and of the same moment before another. By
    /// the words alone a short answer stands in many.
    pub fn of_decision(sayings: &[Saying], decision: &Decision) -> Option<usize> {
        let words = first(&decision.words).folded();
        let holds = |saying: &Saying| {
            saying.said.day() == decision.said.day() && saying.folded.contains(&words)
        };
        let mut held = (0..sayings.len()).filter(|&at| holds(&sayings[at]));
        let earliest = held.clone().next();
        held.find(|&at| sayings[at].said.moment() == decision.said.moment())
            .or(earliest)
    }
}
