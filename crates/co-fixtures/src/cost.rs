//! What a piece of a program asks of GitHub and of the system, held at two sizes of what it works on.
//!
//! A [`Line`] names what may grow with the size, by how much and why. The growth it names is exact, so a mend lowers
//! its number too. A repeat, before which nothing changed, asks only for what its line names.

use std::collections::BTreeMap;

use co_core::System;
use co_sys::Used;

use crate::github::{Called, FakeGitHub};

mod lines;

pub use lines::unlisted;

/// The smaller size.
pub const FEW: usize = 10;
/// The larger size.
pub const MANY: usize = 300;

/// What a count is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum What {
    /// Calls of GitHub.
    Calls,
    /// Pull requests asked about in them; a call about anything else counts one.
    Asked,
    /// Programs started.
    Programs,
    /// Files of the store read.
    Files,
    /// Files of the store looked at for a change.
    Looks,
}

impl What {
    const ALL: [What; 5] = [What::Calls, What::Asked, What::Programs, What::Files, What::Looks];
}

/// What one run asked for on its thread.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Cost {
    /// The calls of GitHub, by what they read.
    pub calls: BTreeMap<&'static str, Called>,
    /// What it asked of the system.
    pub used: Used,
}

impl Cost {
    /// What `run` asks for, of `github` and of the system, beside what it answers.
    pub fn of<T>(github: &FakeGitHub, run: impl FnOnce() -> T) -> (T, Cost) {
        System::tell_ended(Used::ended);
        github.take_calls();
        let before = Used::so_far();
        let answer = run();
        let used = Used::so_far() - before;
        let calls = github.take_calls();
        (answer, Cost { calls, used })
    }

    fn count(&self, what: What) -> u64 {
        let calls = |of: fn(&Called) -> usize| self.calls.values().map(of).sum::<usize>() as u64;
        match what {
            What::Calls => calls(|called| called.calls),
            What::Asked => calls(|called| called.items),
            What::Programs => self.used.programs,
            What::Files => self.used.files,
            What::Looks => self.used.looks,
        }
    }
}

/// A count that a run may ask for, `each` more for one more of what it works on.
#[derive(Clone, Copy, Debug)]
pub struct Grows {
    /// What is counted.
    pub what: What,
    /// By how much it grows; 0 for one that stays the same at each size.
    pub each: u64,
    /// Why it may, or what is wrong where it should not.
    pub why: &'static str,
}

/// What a piece of the program may ask for.
#[derive(Clone, Copy, Debug)]
pub struct Line {
    /// The piece: a duty, a command or a hook, by its name.
    pub of: &'static str,
    /// What its first run may.
    pub first: &'static [Grows],
    /// What a repeat may, before which nothing changed but what the line's test says.
    pub again: &'static [Grows],
}

impl Line {
    /// Fails unless the first run and the repeat ask for what the line says: `few` at [`FEW`], `many` at [`MANY`].
    #[track_caller]
    pub fn holds(&self, few: &[Cost; 2], many: &[Cost; 2]) {
        let faults = self.broken(few, many);
        assert!(faults.is_empty(), "{}: {faults:#?}\n{few:?}\n{many:?}", self.of);
    }

    /// Where the first run and the repeat ask for something else than the line says.
    pub fn broken(&self, few: &[Cost; 2], many: &[Cost; 2]) -> Vec<String> {
        let mut faults = Line::faults(self.first, &few[0], &many[0], false);
        let again = Line::faults(self.again, &few[1], &many[1], true);
        faults.extend(again.into_iter().map(|fault| format!("again: {fault}")));
        faults
    }

    /// [`Line::holds`] for a piece that has no repeat, such as a start.
    #[track_caller]
    pub fn holds_first(&self, few: &Cost, many: &Cost) {
        let faults = Line::faults(self.first, few, many, false);
        assert!(faults.is_empty(), "{}: {faults:#?}\n{few:?}\n{many:?}", self.of);
    }

    fn faults(may: &[Grows], few: &Cost, many: &Cost, repeat: bool) -> Vec<String> {
        let fault = |what: What| {
            let (few, many) = (few.count(what), many.count(what));
            let named = may.iter().find(|grows| grows.what == what);
            let each = named.map_or(0, |grows| grows.each);
            let grew = many.saturating_sub(few).div_ceil((MANY - FEW) as u64);
            if grew != each {
                let why = named.map_or("no reason", |grows| grows.why);
                return Some(format!(
                    "{what:?} grow by {grew} for each, from {few} to {many}; the line says {each}: {why}"
                ));
            }
            let idle = repeat && named.is_none() && many > 0;
            idle.then(|| format!("{what:?}: {many}, though nothing changed"))
        };
        What::ALL.into_iter().filter_map(fault).collect()
    }
}
