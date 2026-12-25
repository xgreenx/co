//! What a log complains of in a stretch of time, so that a new program's faults show beside those of the one before.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use co_core::pattern;
use jiff::Timestamp;
use regex::Regex;

/// What differs between two lines of one fault: ids, numbers, commits.
static VARIES: LazyLock<Regex> = pattern!(r"\b[0-9a-f]{7,}\b|\d+");

/// Where a line's words end and its fields begin, such as ` route=msg.post`.
static FIELD: LazyLock<Regex> = pattern!(r" [a-z_][a-z0-9_.]*=");

/// The faults in a stretch of a log. A warning is known by its words: its fields name what it met this time, a route, a
/// branch or a caller, so with them a warning of every day would be new at each name. An error or a panic is known by its
/// whole line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Faults(BTreeMap<String, Met>);

/// How a stretch of a log met one fault.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Met {
    /// Its first line, without the numbers and ids in it.
    line: String,
    count: usize,
}

impl Faults {
    /// Those of `log` from `from` up to `to`: each warning, each error and each panic. A line without a time of its own
    /// is of the one above it.
    pub fn between(log: &str, from: Timestamp, to: Timestamp) -> Faults {
        let mut faults = Faults::default();
        let mut at = None;
        for line in log.lines() {
            let dated = line
                .split_once(' ')
                .and_then(|(time, said)| Some((time.parse::<Timestamp>().ok()?, said.trim_start())));
            let said = match dated {
                Some((time, said)) => {
                    at = Some(time);
                    said
                }
                None => line,
            };
            let fault = match dated {
                Some(_) => said.starts_with("WARN ") || said.starts_with("ERROR "),
                None => said.contains(" panicked at "),
            };
            if fault && at.is_some_and(|at| from <= at && at < to) {
                let line = VARIES.replace_all(said, "#").into_owned();
                let words = FIELD.find(&line).filter(|_| line.starts_with("WARN "));
                let known = line[..words.map_or(line.len(), |field| field.start())].to_owned();
                faults.0.entry(known).or_insert(Met { line, count: 0 }).count += 1;
            }
        }
        faults
    }

    /// Those that `before` has not, each by its first line and with its count.
    pub fn new_since(&self, before: &Faults) -> Vec<(&str, usize)> {
        let new = self.0.iter().filter(|(fault, _)| !before.0.contains_key(*fault));
        new.map(|(_, met)| (met.line.as_str(), met.count)).collect()
    }
}
