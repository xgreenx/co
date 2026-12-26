//! `co msg list`: the caller's own messages, a line each, found by member, time or word.

use super::{
    ANSWER,
    Mail,
    Print as _,
};
use clap::Args;
use co_core::{
    Beginning as _,
    EveryLine as _,
    Fold as _,
    MemberName,
    Minute,
    Refusal,
    daemon::ask,
};
use co_messages::{
    envelope::{
        FindAsk,
        FindRoute,
        FoundMail,
        Received,
    },
    queue::QueueCheck,
};
use jiff::{
    Timestamp,
    civil::Date,
    tz::TimeZone,
};
use std::{
    fmt,
    process::ExitCode,
    str::FromStr,
};
use thiserror::Error;

/// How many messages a list prints, the newest.
const LISTED: usize = 20;

/// How much of a message's text its line holds, in characters.
const TEXT: usize = 140;

/// `co msg list`.
#[derive(Debug, Args)]
pub struct List {
    /// Words that all stand in the text, in any case.
    pub words: Vec<String>,
    /// Only messages from or to this member.
    #[arg(long, conflicts_with_all = ["from", "to"])]
    pub with: Option<MemberName>,
    /// Only messages this member sent.
    #[arg(long)]
    pub from: Option<MemberName>,
    /// Only messages this member received.
    #[arg(long)]
    pub to: Option<MemberName>,
    /// Only messages sent at this moment or later: 2026-12-21, from its first minute in UTC, or 2026-12-21T17:00Z.
    #[arg(long)]
    pub since: Option<Since>,
    /// How many to print, the newest.
    #[arg(long, default_value_t = LISTED)]
    pub limit: usize,
}

impl List {
    /// How it meets the caller's queue.
    pub fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Prints the newest messages it finds, oldest first, and marks none read.
    pub fn run(self, mail: &mut Mail<'_>) -> Result<ExitCode, Refusal> {
        let asked = FindAsk {
            words: self.words,
            with: self.with,
            from: self.from,
            to: self.to,
            since: self.since.map(|Since(since)| since),
            limit: self.limit,
        };
        let FoundMail { more, newest } = ask::<FindRoute>(mail.daemon, &asked, ANSWER)?;
        let words: Vec<String> = asked.words.iter().map(|word| word.fold()).collect();
        let mut shown: String = newest
            .iter()
            .map(|message| {
                Line {
                    message,
                    words: &words,
                }
                .to_string()
            })
            .collect();
        shown.push_str(&match (newest.len(), more) {
            (listed, true) => {
                format!("the newest {listed}; a greater `--limit` prints older ones, `co msg show <id>` a whole text\n")
            }
            (0, false) => "no message of yours matches\n".to_owned(),
            (all, false) => format!("{all} found; `co msg show <id>` prints a whole text\n"),
        });
        mail.out.print(shown)?;
        Ok(ExitCode::SUCCESS)
    }
}

/// One message on one line: its id, time, sender and recipients, then the first line of its text that holds one of
/// `words`, or its first line where none is asked for.
struct Line<'a> {
    message: &'a Received,
    words: &'a [String],
}

impl fmt::Display for Line<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Received {
            at,
            message,
            labels,
            ..
        } = self.message;
        let mut lines = message
            .text
            .every_line()
            .into_iter()
            .filter(|line| !line.trim().is_empty());
        let first = lines.clone().next();
        let holds =
            |line: &&str| self.words.iter().any(|word| line.fold().contains(word));
        let line = lines.find(holds).or(first).unwrap_or_default().trim();
        write!(
            f,
            "{} {} {} to {}: ",
            message.envelope.id,
            format_args!("{}Z", Minute::from(*at)),
            message.envelope.name,
            labels.join(", "),
        )?;
        writeln!(f, "{}", line.beginning(TEXT))
    }
}

/// The moment a list starts at: a UTC day's first, or the one given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Since(pub Timestamp);

/// A text that names no moment a list can start at.
#[derive(Debug, Error)]
#[error("{0:?} is no day or moment: give 2026-12-21 or 2026-12-21T17:00Z")]
pub struct SinceError(String);

impl FromStr for Since {
    type Err = SinceError;

    fn from_str(text: &str) -> Result<Since, SinceError> {
        let day = || {
            text.parse::<Date>()
                .ok()?
                .to_zoned(TimeZone::UTC)
                .ok()
                .map(|day| day.timestamp())
        };
        let moment = text.parse::<Timestamp>().ok().or_else(day);
        moment.map(Since).ok_or_else(|| SinceError(text.to_owned()))
    }
}
