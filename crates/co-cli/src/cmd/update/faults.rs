//! What a log complains of in a stretch of time, so that a new program's faults show beside those of the one before.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt::{
        self,
        Display,
        Formatter,
    },
    sync::LazyLock,
};

use co_core::pattern;
use jiff::{
    SignedDuration,
    Timestamp,
};
use regex::Regex;

/// What differs between two lines of one fault: ids, numbers, commits.
static VARIES: LazyLock<Regex> = pattern!(r"\b[0-9a-f]{7,}\b|\d+");

/// Where a line's words end and its fields begin, such as ` route=msg.post`.
static FIELD: LazyLock<Regex> = pattern!(r" [a-z_][a-z0-9_.]*=");

/// Where a line names the cause of its fault.
const CAUSE: &str = " error=";

/// How many times a known fault has to come for a new cause to be told, and how many times as often as before to have
/// grown: fewer happen by chance on a quiet day.
const GROWN: usize = 3;

/// The faults in a stretch of a log. A warning is known by its words: its fields name what it met this time, a route, a
/// branch or a caller, so with them a warning of every day would be new at each name. An error or a panic is known by its
/// whole line.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Faults(BTreeMap<String, Met>);

/// How a stretch of a log met one fault: each time and its line, without the numbers and ids in it. Never empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Met(Vec<(Timestamp, String)>);

impl Met {
    /// Its first line.
    fn line(&self) -> &str {
        self.0.first().map_or("", |(_, line)| line)
    }

    /// The causes that its lines name.
    fn causes(&self) -> BTreeSet<&str> {
        self.0.iter().filter_map(|(_, line)| cause(line)).collect()
    }

    /// How often it came in the busiest stretch of `length`.
    fn busiest(&self, length: SignedDuration) -> usize {
        let mut times: Vec<Timestamp> = self.0.iter().map(|(at, _)| *at).collect();
        times.sort_unstable();
        let mut from = 0;
        let mut most = 0;
        for (index, at) in times.iter().enumerate() {
            while from < index && at.duration_since(times[from]) >= length {
                from += 1;
            }
            most = most.max(index - from + 1);
        }
        most
    }
}

/// The cause that `line` names, up to its next field.
fn cause(line: &str) -> Option<&str> {
    let (_, cause) = line.split_once(CAUSE)?;
    Some(
        FIELD
            .find(cause)
            .map_or(cause, |field| &cause[..field.start()]),
    )
}

/// A fault known from before that came in another way than then.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grown<'a> {
    /// It came for causes that it had not.
    Caused {
        /// The first line that names one.
        line: &'a str,
        /// How many lines do.
        count: usize,
    },
    /// It came far more often.
    Oftener {
        /// Its first line.
        line: &'a str,
        /// How often it came.
        count: usize,
        /// How often in the busiest stretch as long before.
        most: usize,
    },
}

impl Display for Grown<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Grown::Caused { line, count } => {
                write!(f, "known, but {count} times for a new cause: {line}")
            }
            Grown::Oftener { line, count, most } => {
                write!(
                    f,
                    "known, but {count} times, where as long a time before had {most} at most: {line}"
                )
            }
        }
    }
}

impl Faults {
    /// Those of `log` from `from` up to `to`: each warning, each error and each panic. A line without a time of its own
    /// is of the one above it.
    pub fn between(log: &str, from: Timestamp, to: Timestamp) -> Faults {
        let mut faults = Faults::default();
        let mut at = None;
        for line in log.lines() {
            let dated = line.split_once(' ').and_then(|(time, said)| {
                Some((time.parse::<Timestamp>().ok()?, said.trim_start()))
            });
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
            if let Some(at) = at.filter(|at| fault && from <= *at && *at < to) {
                let line = VARIES.replace_all(said, "#").into_owned();
                let words = FIELD.find(&line).filter(|_| line.starts_with("WARN "));
                let known =
                    line[..words.map_or(line.len(), |field| field.start())].to_owned();
                faults.0.entry(known).or_default().0.push((at, line));
            }
        }
        faults
    }

    /// Those that `before` has not, each by its first line and with its count.
    pub fn new_since(&self, before: &Faults) -> Vec<(&str, usize)> {
        let new = self
            .0
            .iter()
            .filter(|(fault, _)| !before.0.contains_key(*fault));
        new.map(|(_, met)| (met.line(), met.0.len())).collect()
    }

    /// Those that `before` has too and that came for a new cause, or far more often than in its busiest `length`, which
    /// is how long this stretch is.
    pub fn grown_since(&self, before: &Faults, length: SignedDuration) -> Vec<Grown<'_>> {
        self.0
            .iter()
            .filter_map(|(fault, met)| {
                let before = before.0.get(fault)?;
                let causes = before.causes();
                let new = met.0.iter().map(|(_, line)| line.as_str());
                let new: Vec<&str> = new
                    .filter(|line| {
                        cause(line).is_some_and(|cause| !causes.contains(cause))
                    })
                    .collect();
                let count = new.len();
                if let Some(line) = new.first().filter(|_| count >= GROWN) {
                    return Some(Grown::Caused { line, count });
                }
                let (count, most) = (met.0.len(), before.busiest(length));
                let line = met.line();
                (count > GROWN * most).then_some(Grown::Oftener { line, count, most })
            })
            .collect()
    }
}
