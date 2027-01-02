//! The decisions and reminders logs of a live store, each line read and written again through the call that wrote
//! it, on the log before it: byte-equal, or a difference with its name.
//!
//! Run it on a store by path, which it only reads:
//! `CO_TASKS=<the company's store> cargo test -p co-ledger --test ledger corpus -- --ignored`

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    path::PathBuf,
};

use co_core::{
    Approvals,
    At,
    DecisionId,
    ReminderId,
    json_lines,
};
use co_ledger::{
    Day,
    Reminders,
    Signature,
    decisions::{
        Draft,
        Ledger,
        Reach,
        Said,
        Sorting,
    },
};
use co_store::{
    log::LogRow as _,
    store::Store,
};
use serde::Deserialize;

use crate::decisions::approvals;

/// The store `CO_TASKS` names.
fn tasks() -> PathBuf {
    PathBuf::from(
        std::env::var("CO_TASKS").expect("CO_TASKS names the .tasks folder to read"),
    )
}

/// The log `folder` of the store `CO_TASKS` names.
fn live(folder: &str) -> String {
    fs::read_to_string(tasks().join(folder).join("events.jsonl"))
        .expect("a readable UTF-8 log")
}

/// A line the replay does not write, with the difference the review accepted.
#[derive(Debug, thiserror::Error)]
#[error("{0}")]
struct Named(&'static str);

/// What a replay of one log found: its lines, those written back byte-equal, the named differences, and the lines
/// that failed.
#[derive(Default)]
struct Replay {
    lines: usize,
    equal: usize,
    named: BTreeMap<&'static str, usize>,
    failed: Vec<String>,
}

impl Replay {
    /// Each line of `text` written again by `write` on the log before it; `name` names a difference the review
    /// accepted, from the line and what was written.
    fn of(
        text: &str,
        write: impl Fn(&str, &str) -> Result<String, Box<dyn Error>>,
        name: impl Fn(&str, &str) -> Option<&'static str>,
    ) -> Replay {
        let mut replay = Replay::default();
        let mut before = String::new();
        for (n, line) in json_lines(text).into_iter().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            replay.lines += 1;
            match write(&before, line) {
                Ok(written) if written == line => replay.equal += 1,
                Ok(written) => match name(line, &written) {
                    Some(name) => *replay.named.entry(name).or_default() += 1,
                    None => replay
                        .failed
                        .push(format!("line {}: wrote {written}", n + 1)),
                },
                Err(e) => match e.downcast_ref::<Named>() {
                    Some(Named(name)) => *replay.named.entry(name).or_default() += 1,
                    None => replay.failed.push(format!("line {}: {e}", n + 1)),
                },
            }
            before.push_str(line);
            before.push('\n');
        }
        replay
    }

    /// Every line of `log` came back byte-equal or with a named difference.
    fn whole(&self, log: &str) {
        assert!(
            self.failed.is_empty(),
            "{log}: of {} lines {} came back byte-equal, named differences {:?}, {} fail: {:#?}",
            self.lines,
            self.equal,
            self.named,
            self.failed.len(),
            &self.failed[..self.failed.len().min(20)]
        );
    }
}

/// A decisions log line by its kind: an added decision, which [`Ledger`] reads whole, or what a later line says of one.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Written {
    Added {},
    Corrected {
        at: At,
        id: DecisionId,
        said: Said,
    },
    Sorted {
        id: DecisionId,
        reach: Reach,
        settles: Option<String>,
        by: String,
        at: At,
    },
    Ended {
        id: DecisionId,
        why: String,
        by: String,
        at: At,
    },
}

/// The line `co decision` writes for the row `line` records, on the ledger `before` holds,
/// at the moment the line records. A row whose source line was edited since no longer stands, and `add` would refuse
/// it now.
fn decision(
    before: &str,
    line: &str,
    approvals: &Approvals,
    store: &Store,
) -> Result<String, Box<dyn Error>> {
    let ledger = before.parse::<Ledger>()?;
    match serde_json::from_str(line)? {
        Written::Added {} => {}
        Written::Corrected { at, id, said } => {
            return Ok(ledger.correct(id, said, at)?.1.line()?)
        }
        Written::Sorted {
            id,
            reach,
            settles,
            by,
            at,
        } => {
            return Ok(ledger
                .sort(
                    id,
                    Sorting { reach, settles },
                    Signature { by: &by, at },
                    approvals,
                )?
                .line()?);
        }
        Written::Ended { id, why, by, at } => {
            return Ok(ledger
                .end(id, &why, Signature { by: &by, at }, approvals)?
                .line()?);
        }
    }
    let read: Ledger = line.parse()?;
    let decision = (*read
        .newest()
        .first()
        .ok_or("the line records no decision")?)
    .clone();
    if decision.source.check(store, &decision.words).is_err() {
        return Err(Named("cites a line edited since: no longer stands").into());
    }
    let draft = Draft {
        said: decision.said,
        words: decision.words,
        settles: decision.settles,
        task: decision.task,
        source: decision.source,
        supersedes: decision.supersedes,
        owes_word: false,
        reach: decision.reach,
        word: decision.word,
        message: decision.message,
        question: None,
        keeps: None,
        wanted: None,
    };
    let (_, written) = ledger.add(draft.checked(approvals, store)?, decision.at)?;
    Ok(written.line()?)
}

/// A reminders log line by its kind.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
enum Change {
    Added {
        at: At,
        due: Day,
        text: String,
        #[serde(default)]
        link: String,
    },
    Moved {
        at: At,
        id: ReminderId,
        due: Day,
    },
    Done {
        at: At,
        id: ReminderId,
    },
}

/// The line `co remind` writes for the change `line` records, on the reminders `before` holds.
fn reminder(before: &str, line: &str) -> Result<String, Box<dyn Error>> {
    let reminders: Reminders = before.parse()?;
    let (_, written) = match serde_json::from_str(line)? {
        Change::Added {
            at,
            due,
            text,
            link,
        } => reminders.add(due, &text, Some(link.as_str()), at)?,
        Change::Moved { at, id, due } => reminders.postpone(id, due, at)?,
        Change::Done { at, id } => reminders.close(id, None, at)?,
    };
    Ok(written.line()?)
}

/// An `added` line written before reminders kept a link apart, which `co remind` now writes with an empty one.
fn linkless(line: &str, written: &str) -> Option<&'static str> {
    let with = line
        .strip_suffix('}')
        .map(|open| format!("{open}, \"link\": \"\"}}"));
    (with.as_deref() == Some(written)).then_some(
        "added before reminders kept a link apart: written with \"link\": \"\"",
    )
}

/// The ported co writes each live decision as the Python co wrote it.
#[test]
#[ignore = "reads the live store CO_TASKS names"]
fn every_live_decision_comes_back() {
    let text = live("decisions");
    let (approvals, store) = (approvals(), Store::folder(tasks()));
    Replay::of(
        &text,
        |before, line| decision(before, line, &approvals, &store),
        |_, _| None,
    )
    .whole("decisions");
    assert!(text.parse::<Ledger>().is_ok());
}

/// The ported co writes each live reminder change as the Python co wrote it.
#[test]
#[ignore = "reads the live store CO_TASKS names"]
fn every_live_reminder_comes_back() {
    let text = live("reminders");
    Replay::of(&text, reminder, linkless).whole("reminders");
    assert!(text.parse::<Reminders>().is_ok());
}
