//! What is told of a run that is over: how it ended, how many tests ran, what it built, and each place that failed. The
//! message to its owner, a push that names its failed checks and `co run show` tell it alike.

use std::fmt::Write as _;

use co_core::Build;
use co_lints::{
    Lint,
    LintMode,
    LintRules,
};
use co_run::{
    End,
    Heard,
    Runners,
    Runs,
    Seen,
    State,
    Tested,
};

use super::NAMED;
use crate::{
    lints::TriedGuards,
    listed::FirstFew,
    runwatch::{
        FailedPlace,
        JobLog,
    },
};

/// How many places of one failed run are named.
const PLACES: usize = 40;
/// How many of them, from the first, are told with the lines under them.
const WHOLE: usize = 5;
/// How many guards are named.
const GUARDS: usize = 20;

/// The end of a run.
#[derive(Clone, Copy)]
pub struct RunEnd<'r> {
    /// The queue that has it.
    pub runs: &'r Runs,
    /// The settings, which name the runners of tests.
    pub build: &'r Build,
    /// The run, which is over.
    pub seen: &'r Seen,
}

/// What a run's output says of its end.
#[derive(Default)]
struct Said {
    /// How many tests ended; nothing where that isn't known and none is missed.
    ran: String,
    /// What it did last, where something else ended it.
    last: Option<String>,
    /// What failed, as [`RunEnd::failed`] tells it.
    failed: String,
}

impl RunEnd<'_> {
    /// Its end, with the places that failed below.
    pub fn text(&self) -> String {
        let entry = &self.seen.entry;
        if let Some(message) = entry.message() {
            return message;
        }
        if entry.target().is_some() && matches!(self.seen.state, State::Died { .. }) {
            return self.runs.unsaid(self.seen);
        }
        let Said { ran, last, failed } = self.said();
        let ended = format!("**Run {} {}{ran}", entry.id, self.seen.state);
        let last = last
            .map(|last| format!("its last line: {last}; "))
            .unwrap_or_default();
        let output = format!(
            "{last}{}{}its output: {}{failed}",
            self.built(),
            self.tried(),
            self.runs.log(entry.id).display()
        );
        let command = entry.what.said();
        match command.split_once('\n') {
            _ if command.is_empty() => {
                format!("{ended}.** It was your hold of the queue.")
            }
            // A script stands in the run's file; a message has room for its first line.
            Some((first, _)) => format!("{ended}:** `{first} …`; {output}"),
            None => format!("{ended}:** `{command}`; {output}"),
        }
    }

    /// Each place that failed, on a line of its own, the first [`WHOLE`] with what stands under them, then what the compiler
    /// offers to rewrite; nothing where its output does not read.
    pub fn failed(&self) -> String {
        let id = self.seen.entry.id;
        match self.runs.output(id) {
            Ok(log) => self.failed_in(&JobLog(&log)),
            Err(error) => {
                tracing::warn!(id, %error, "co_watch::runends::RunEnd::failed: a run's output does not read");
                String::new()
            }
        }
    }

    /// The same of its output, `log`.
    fn failed_in(&self, log: &JobLog<'_>) -> String {
        let id = self.seen.entry.id;
        let runners = Runners::readable(self.build);
        let places: Vec<FailedPlace> = if self.is_private() {
            let names = log.failures(&runners);
            names.iter().map(|name| name.to_string().into()).collect()
        } else {
            log.places(&runners)
        };
        let mut said = String::new();
        for (nth, FailedPlace { line, below }) in places.iter().take(PLACES).enumerate() {
            let _ = write!(said, "\n  - {line}");
            for line in below.iter().filter(|_| nth < WHOLE) {
                let _ = write!(said, "\n    {line}");
            }
        }
        if places.len() > PLACES {
            let _ = write!(said, "\n  - and {} more", places.len() - PLACES);
        }
        let named = places.iter().take(PLACES).skip(WHOLE);
        let bare = named.filter(|place| !place.below.is_empty()).count();
        if bare > 0 {
            let _ = write!(
                said,
                "\n  - the lines under {bare} of them stand in its output alone"
            );
        }
        match self.runs.mends(id) {
            Ok(Some(mends)) => {
                let _ = write!(said, "\n  - {}", mends.offer(id));
            }
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(id, %error, "co_watch::runends::RunEnd::failed_in: what the compiler offers to rewrite does not read")
            }
        }
        said
    }

    /// Whether its output may hold what is private, so that only names are told of it: it has a reason to go ahead or to
    /// stay here. The checks of a push read the repository alone.
    fn is_private(&self) -> bool {
        let what = &self.seen.entry.what;
        what.push.is_none() && (what.front.is_some() || what.mac.is_some())
    }

    /// What the output of a run that passed, failed, fell silent or met a limit says; nothing of any other. Where it does
    /// not read, how many tests ran is told by the run's own file alone.
    fn said(&self) -> Said {
        let State::Ended(
            end @ (End::Passed | End::Failed(_) | End::Silent(_) | End::Cut(_)),
        ) = &self.seen.state
        else {
            return Said::default();
        };
        let id = self.seen.entry.id;
        let log = match self.runs.output(id) {
            Ok(log) => log,
            Err(error) => {
                tracing::warn!(id, %error, "co_watch::runends::RunEnd::said: a run's output does not read");
                let told = self.seen.entry.tested.and_then(Tested::told);
                let told = told.unwrap_or_else(|| "its output does not read".to_owned());
                return Said {
                    ran: format!(", {told}"),
                    ..Said::default()
                };
            }
        };
        let log = JobLog(&log);
        Said {
            ran: self.ran(end, &log),
            last: match end {
                End::Silent(_) | End::Cut(_) if !self.is_private() => log.last_line(),
                _ => None,
            },
            failed: match end {
                End::Failed(_) => self.failed_in(&log),
                _ => String::new(),
            },
        }
    }

    /// How many tests ran, as its file says; for one that lacks it, as its `log` does. One that passed and should have told it
    /// says that it did not, since it may have run none.
    fn ran(&self, end: &End, log: &JobLog<'_>) -> String {
        let entry = &self.seen.entry;
        let passed = *end == End::Passed;
        let tested = match entry.tested {
            Some(Tested::Unknown) if !passed => None,
            Some(tested) => Some(tested),
            None => {
                let runners = Runners::readable(self.build);
                let ran = runners.ran(log.0);
                if ran.is_none() && passed && runners.run_by(&entry.what.command) {
                    return ", its output does not tell how many tests ran".to_owned();
                }
                ran.map(Tested::Ran)
            }
        };
        let told = tested.and_then(Tested::told);
        told.map_or(String::new(), |told| format!(", {told}"))
    }

    /// The path of each program that a run which passed built, as the message says it.
    fn built(&self) -> String {
        if self.seen.state != State::Ended(End::Passed) {
            return String::new();
        }
        let id = self.seen.entry.id;
        let programs = self.runs.programs(id).unwrap_or_else(|error| {
            tracing::warn!(id, %error, "co_watch::runends::RunEnd::built: a run's programs do not read");
            Vec::new()
        });
        if programs.is_empty() {
            return String::new();
        }
        let named = programs
            .iter()
            .map(|program| format!("`{}`", program.display()));
        format!("it built {}; ", FirstFew::<NAMED>::of(named))
    }

    /// What a run that switched the guards of contracts off in turn found, as the message says it.
    fn tried(&self) -> String {
        let id = self.seen.entry.id;
        let what = &self.seen.entry.what;
        if what.in_turn.is_none() || self.seen.state != State::Ended(End::Passed) {
            return String::new();
        }
        let log = self.runs.output(id).unwrap_or_else(|error| {
            tracing::warn!(id, %error, "co_watch::runends::RunEnd::tried: a run's output does not read");
            String::new()
        });
        let Some(tried) = TriedGuards::of(what, &log) else {
            return "it told nothing of the guards that it switched off; ".to_owned();
        };
        let all = tried.heard.len();
        let missed = tried
            .heard
            .iter()
            .filter(|one| **one == Heard::Missed)
            .count();
        let untried = tried.untried();
        let mut says = Vec::new();
        if missed + untried == 0 {
            says.push(format!(
                "a test misses each of the {all} guards that it switched off"
            ));
        }
        if missed > 0 {
            let names = tried.missed().map(|name| format!("`{name}`"));
            let names = FirstFew::<GUARDS>::of(names);
            let each = match missed {
                1 => "this guard".to_owned(),
                missed => format!("each of these {missed} guards"),
            };
            says.push(match tried.unheard.as_slice() {
                [] => format!(
                    "**with {each} off, every test still passes:** {names}. A test for it, or the \
                     code as it is: that is yours to decide"
                ),
                unheard => format!(
                    "no test misses {missed} of the {all} guards that it switched off, but {}: {names}",
                    unheard.join(", and ")
                ),
            });
        }
        if untried > 0 {
            says.push(format!(
                "{untried} of the {all} guards were not tried to the end"
            ));
        }
        if self.waits_for_answers() {
            says.push("run `co pr link` again, which records it".to_owned());
        }
        format!("{}; ", says.join("; "))
    }

    /// Whether an approve or a draft waits until the author was asked about the guards.
    fn waits_for_answers(&self) -> bool {
        let mode =
            LintRules::of(self.build).map(|rules| rules.mode(Lint::UNTESTED_GUARD.name));
        !matches!(mode, Ok(LintMode::Told | LintMode::Off))
    }
}
