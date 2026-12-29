//! What went wrong in a stretch of a daemon's time, so that a new program's faults show beside those of the one before.
//! A fault is known by where it is, never by its words.

use std::{
    borrow::Cow,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt::{
        self,
        Display,
        Formatter,
    },
    path::PathBuf,
    sync::LazyLock,
};

use co_core::pattern;
use jiff::{
    SignedDuration,
    Timestamp,
};
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
};

use crate::happened::{
    Happened,
    What,
};

/// What differs between two causes that are one: ids, numbers, commits.
static VARIES: LazyLock<Regex> = pattern!(r"\b[0-9a-f]{7,}\b|\d+");

/// How many times a known fault has to come for a new cause to be told, and how many times as often as before to have
/// grown: fewer happen by chance on a quiet day.
const GROWN: usize = 3;

/// One kind of fault, by where it is.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fault {
    /// A duty can't do a thing.
    Duty {
        /// Its name.
        duty: String,
        /// What the duty knows the thing by. A version before this one reads it as `what`.
        #[serde(rename = "what")]
        key: String,
    },
    /// The log has an error of a module.
    Error {
        /// The module.
        module: String,
    },
    /// A thread panicked in a source file.
    Panic {
        /// The file.
        file: String,
    },
    /// A file of the daemon's state did not read.
    Unread {
        /// The file.
        path: PathBuf,
    },
    /// The log has a warning of a module.
    Warning {
        /// The module.
        module: String,
        /// The names of its fields, which tell the warnings of one module apart.
        fields: BTreeSet<String>,
        /// The duty that it is about.
        duty: Option<String>,
    },
}

impl Fault {
    /// Whether a version that brings it stops. A warning says that the program went on.
    pub fn stops(&self) -> bool {
        match self {
            Fault::Duty { .. }
            | Fault::Error { .. }
            | Fault::Panic { .. }
            | Fault::Unread { .. } => true,
            Fault::Warning { .. } => false,
        }
    }

    /// The fault that `what` is, with its line for people and the error that it names; none where it is none. A panic and a
    /// state count whoever's turn it was: the duty can have failed before, or go on without the state.
    fn of(what: &What) -> Option<(Fault, Cow<'_, str>, Option<&str>)> {
        let turn = |duty: &Option<String>| match duty {
            Some(duty) => format!("in the turn of {duty}: "),
            None => String::new(),
        };
        Some(match what {
            What::Begins => return None,
            What::Unread { path, duty } => {
                let line =
                    format!("{}the state {} did not read", turn(duty), path.display());
                (Fault::Unread { path: path.clone() }, line.into(), None)
            }
            What::Panic { file, duty, line } => {
                let line = turn(duty) + line;
                (Fault::Panic { file: file.clone() }, line.into(), None)
            }
            What::Error(words) => {
                let module = words.module.clone();
                let cause = words.cause.as_deref();
                (Fault::Error { module }, (&words.line).into(), cause)
            }
            What::Warning(words) => {
                let fault = Fault::Warning {
                    module: words.module.clone(),
                    fields: words.fields.clone(),
                    duty: words.duty.clone(),
                };
                (fault, (&words.line).into(), words.cause.as_deref())
            }
        })
    }
}

impl Display for Fault {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        match self {
            Fault::Duty { duty, key } => write!(f, "{duty}, {key}"),
            Fault::Error { module } => write!(f, "an error of {module}"),
            Fault::Panic { file } => write!(f, "a panic in {file}"),
            Fault::Unread { path } => write!(f, "the state {}", path.display()),
            Fault::Warning { module, .. } => write!(f, "a warning of {module}"),
        }
    }
}

/// The faults in a stretch of time.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Faults(BTreeMap<Fault, Met>);

/// How a stretch of time met one fault. Never empty.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Met(Vec<Once>);

/// One time.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Once {
    at: Timestamp,
    line: String,
    /// The error that it names, without the numbers and ids in it.
    cause: Option<String>,
}

impl Met {
    /// Its first line.
    fn line(&self) -> &str {
        self.0.first().map_or("", |once| &once.line)
    }

    /// How often it came in the busiest stretch of `length`.
    fn busiest(&self, length: SignedDuration) -> usize {
        let mut times: Vec<Timestamp> = self.0.iter().map(|once| once.at).collect();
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

/// A fault that a stretch of time has and the one before had not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct New<'a> {
    /// The fault.
    pub fault: &'a Fault,
    /// Its first line, for people.
    pub line: &'a str,
    /// How often it came.
    pub count: usize,
}

impl Display for New<'_> {
    fn fmt(&self, f: &mut Formatter<'_>) -> fmt::Result {
        write!(f, "{} times: {}", self.count, self.line)
    }
}

impl Faults {
    /// Those of `happened` from `from` up to `to`.
    pub fn between<'a>(
        happened: impl IntoIterator<Item = &'a Happened>,
        from: Timestamp,
        to: Timestamp,
    ) -> Faults {
        let mut faults = Faults::default();
        for Happened { at, what } in happened {
            if *at < from || to <= *at {
                continue;
            }
            let Some((fault, line, cause)) = Fault::of(what) else {
                continue;
            };
            faults.0.entry(fault).or_default().0.push(Once {
                at: *at,
                line: line.into_owned(),
                cause: cause.map(|cause| VARIES.replace_all(cause, "#").into_owned()),
            });
        }
        faults
    }

    /// Those that `before` has not.
    pub fn new_since(&self, before: &Faults) -> Vec<New<'_>> {
        let new = self
            .0
            .iter()
            .filter(|(fault, _)| !before.0.contains_key(*fault));
        new.map(|(fault, met)| New {
            fault,
            line: met.line(),
            count: met.0.len(),
        })
        .collect()
    }

    /// Those that `before` has too and that came for a new cause, or far more often than in its busiest `length`, which
    /// is how long this stretch is.
    pub fn grown_since(&self, before: &Faults, length: SignedDuration) -> Vec<Grown<'_>> {
        self.0
            .iter()
            .filter_map(|(fault, met)| {
                let before = before.0.get(fault)?;
                let known: BTreeSet<&Option<String>> =
                    before.0.iter().map(|once| &once.cause).collect();
                let is_new =
                    |once: &&Once| once.cause.is_some() && !known.contains(&once.cause);
                let new: Vec<&Once> = met.0.iter().filter(is_new).collect();
                let count = new.len();
                if let Some(once) = new.first().filter(|_| count >= GROWN) {
                    let line = &once.line;
                    return Some(Grown::Caused { line, count });
                }
                let (count, most) = (met.0.len(), before.busiest(length));
                let line = met.line();
                (count > GROWN * most).then_some(Grown::Oftener { line, count, most })
            })
            .collect()
    }
}
