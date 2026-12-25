//! The containers a Bash line starts without a word on when they may go, and the line that gives each the label that names
//! its member's task, so that a program can remove it once the task is closed.

use std::path::Path;

use co_core::Refusal;
use co_store::Plan;
use co_store::store::ReadStore;
use co_store::task::{TaskFile, Tasks as _};
use serde::Deserialize;

use crate::cmd::hook::misread::Simple;

/// The labels of a member's containers, `[container]` of `shell.toml`.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Labels {
    /// The one that names the task whose test a container is.
    pub test_of: String,
    /// The one of a container that stays, with why.
    pub keep: String,
}

/// The words that may stand before a command's program.
const BEFORE: [&str; 16] = [
    "!", "{", "command", "do", "elif", "else", "env", "exec", "if", "nohup", "sudo", "then", "time", "timeout",
    "until", "while",
];
/// Docker's own options that take a value as the word after them.
const VALUED: [&str; 10] = [
    "--config",
    "--context",
    "--host",
    "--log-level",
    "--tlscacert",
    "--tlscert",
    "--tlskey",
    "-H",
    "-c",
    "-l",
];

/// Where a line's `docker run` and `docker create` take a label: right behind that word, one place for each that names
/// neither of the [`Labels`]. One that stands in a quoted script, in backquotes or behind a variable is not seen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unlabelled<'l> {
    labels: &'l Labels,
    places: Vec<usize>,
}

impl<'l> Unlabelled<'l> {
    /// Those of `line`; empty where there is none, or the line does not read to its end.
    pub fn of(line: &str, labels: &'l Labels) -> Unlabelled<'l> {
        let commands = match line.contains("docker") {
            true => Simple::all(line),
            false => Vec::new(),
        };
        let mut places: Vec<usize> = commands
            .iter()
            .filter_map(|command| command.unlabelled(labels))
            .collect();
        places.sort_unstable();
        Unlabelled { labels, places }
    }

    /// Whether the line starts none.
    pub fn is_empty(&self) -> bool {
        self.places.is_empty()
    }

    /// `line`, the one it was read from, with each container labelled as a test of `task`.
    pub fn labelled(&self, line: &str, task: &str) -> String {
        let mut whole = line.to_owned();
        for place in self.places.iter().rev() {
            whole.insert_str(*place, &format!(" --label {}={task}", self.labels.test_of));
        }
        whole
    }

    /// What the member reads of a container labelled as a test of `task`.
    pub fn told(&self, task: &str) -> String {
        let Labels { test_of, keep } = self.labels;
        format!(
            "Its container got `--label {test_of}={task}`, so it may be removed once {task} is closed. One that is to \
             stay starts with `--label {keep}=<why>`."
        )
    }
}

impl Simple {
    /// The end of the word by which it starts a container, when nothing in it says how long the container stays.
    fn unlabelled(&self, labels: &Labels) -> Option<usize> {
        let assigns = |word: &str| {
            let name = word.split_once('=').map_or("", |(name, _)| name);
            !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        };
        let mut words = self.words.iter().zip(&self.ends);
        // `timeout` has its options and how long it waits before the program.
        let leads = |word: &str| BEFORE.contains(&word) || word.starts_with(|c: char| c == '-' || c.is_ascii_digit());
        let (program, _) = words.find(|(word, _)| !assigns(word) && !leads(word))?;
        if Path::new(program).file_name()? != "docker" {
            return None;
        }
        let end = loop {
            let (word, end) = words.next()?;
            match word.as_str() {
                "container" => {}
                "run" | "create" => break *end,
                option if VALUED.contains(&option) => drop(words.next()?),
                option if option.starts_with('-') => {}
                _ => return None,
            }
        };
        let says = words.any(|(word, _)| word.contains(&labels.test_of) || word.contains(&labels.keep));
        (!says).then_some(end)
    }
}

/// A member, by the name its takes hold.
pub(super) struct Taker<'m>(pub(super) &'m str);

impl Taker<'_> {
    /// The open task of the row it took last and has not ended; none where it has none.
    pub(super) fn task(&self, store: &ReadStore) -> Result<Option<String>, Refusal> {
        let unread = |error: &dyn std::error::Error| Refusal::new(format!("whose test a container is: {error}"));
        let tasks = store.tasks().map_err(|error| unread(&error))?;
        let mut last = None;
        for task in tasks.iter().filter(|task| task.open()) {
            if !task.row_takes.values().any(|take| take.name == self.0) {
                continue;
            }
            let text = store.text(&task.id, TaskFile::Plan).map_err(|error| unread(&error))?;
            let rows = Plan::from(text.as_str()).unfinished();
            let taken = rows.iter().filter_map(|row| row.taken_in(&task.row_takes));
            let at = taken.filter(|take| take.name == self.0).map(|take| take.at).max();
            last = last.max(at.map(|at| (at, task.id.clone())));
        }
        Ok(last.map(|(_, task)| task))
    }
}
