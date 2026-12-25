//! What a log complains of in a stretch of time, so that a new program's faults show beside those of the one before.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use co_core::pattern;
use jiff::Timestamp;
use regex::Regex;

/// What differs between two lines of one fault: ids, numbers, commits.
static VARIES: LazyLock<Regex> = pattern!(r"\b[0-9a-f]{7,}\b|\d+");

/// How often each fault stands in a stretch of a log, by its line without the numbers and ids in it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Faults(BTreeMap<String, usize>);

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
                *faults.0.entry(VARIES.replace_all(said, "#").into_owned()).or_default() += 1;
            }
        }
        faults
    }

    /// Those that `before` has not, each with its count.
    pub fn new_since(&self, before: &Faults) -> Vec<(&str, usize)> {
        let new = self.0.iter().filter(|(fault, _)| !before.0.contains_key(*fault));
        new.map(|(fault, count)| (fault.as_str(), *count)).collect()
    }
}
