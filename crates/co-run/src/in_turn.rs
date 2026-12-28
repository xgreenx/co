//! One run on another machine that starts its command several times over the same build, each time with another last word,
//! and tells which of these words the tests noticed.

use std::{
    collections::BTreeMap,
    path::Path,
};

use co_core::{
    CommandRunner,
    Sha,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::away::{
    Git,
    Stays,
};

/// What the machine runs around the command.
const SCRIPT: &str = include_str!("in_turn.sh");
/// How the line begins that stands before what became of the words.
const HEAD: &str = "in turn: ";
/// How the line begins that names the tests which fail anyway.
const LEFT_OUT: &str = "left out ";

/// The words a command gets in turn, and the files it runs on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct InTurn {
    /// The tree that takes the place of the commit's.
    pub tree: Sha,
    /// The option whose value they are: `--block-prevrandao`.
    pub option: String,
    /// The value that changes nothing.
    pub first: String,
    /// The others.
    pub words: Vec<String>,
}

/// Whether the tests noticed a word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// A test fails with it that passes without.
    Noticed,
    /// Each test ends as it does without.
    Missed,
    /// The tests did not come to their end.
    Unsure,
}

impl InTurn {
    /// The tree of `commit` in `clone`, and the one with the files `laid`, by their paths, in the place of its own.
    pub fn trees(
        runner: &dyn CommandRunner,
        clone: &Path,
        commit: &Sha,
        laid: &BTreeMap<String, String>,
    ) -> Result<(Sha, Sha), Stays> {
        let git = Git { clone, runner };
        let tree = git.tree_of(commit)?;
        let laid = git.with(&tree, laid)?;
        Ok((tree, laid))
    }

    /// `command` as the other machine runs it; one for a folder begins with `env -C <folder>`.
    pub(crate) fn command(&self, command: Vec<String>) -> Vec<String> {
        let folder = match command.first().map(String::as_str) {
            Some("env") => 3.min(command.len()),
            _ => 0,
        };
        let mut words = command;
        let own = words.split_off(folder);
        let script = ["bash", "-c", SCRIPT, "in-turn"].map(str::to_owned);
        words.extend(script);
        words.extend([self.option.clone(), self.first.clone()]);
        words.extend(self.words.iter().cloned());
        words.push("--".to_owned());
        words.extend(own);
        words
    }

    /// The tests that fail with the word that changes nothing too, by the `log` of the run: the others ran without them.
    pub fn left_out(log: &str) -> Vec<String> {
        let told = log
            .rfind(&format!("\n{HEAD}"))
            .and_then(|from| log.get(from..));
        let mut lines = told.unwrap_or_default().lines();
        let names = lines.find_map(|line| line.strip_prefix(LEFT_OUT));
        let names = names.into_iter().flat_map(|names| names.split('|'));
        names.map(str::to_owned).collect()
    }

    /// What became of each word by the `log` of the run; none where it ended before the first of them. A test can print
    /// anything, but nothing of a test comes after the last head.
    pub fn heard(&self, log: &str) -> Option<Vec<Heard>> {
        let from = log.rfind(&format!("\n{HEAD}"))?;
        let mut heard = vec![Heard::Unsure; self.words.len()];
        for line in log.get(from..)?.lines() {
            let Some((number, word)) = line.split_once(' ') else {
                continue;
            };
            let index = number.parse::<usize>().ok().and_then(|n| n.checked_sub(1));
            if let Some(one) = index.and_then(|index| heard.get_mut(index)) {
                *one = match word {
                    "noticed" => Heard::Noticed,
                    "missed" => Heard::Missed,
                    _ => Heard::Unsure,
                };
            }
        }
        Some(heard)
    }
}
