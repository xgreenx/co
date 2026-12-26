//! What a piece of a program asks of GitHub and of the system, held at two sizes of what it works on.
//!
//! [`co_growth`] holds the counts against a [`Line`]; here stand what `co` counts, how, and the line of each piece.

use std::collections::BTreeMap;

use co_core::System;
use co_growth::{
    Counts,
    Sizes,
};
use co_sys::Used;

use crate::github::{
    Called,
    FakeGitHub,
};

mod lines;

pub use lines::{
    line,
    unlisted,
};

/// The two sizes that each piece is run at.
pub const SIZES: Sizes = Sizes::DEFAULT;
/// The smaller one.
pub const FEW: usize = SIZES.few;
/// The larger one.
pub const MANY: usize = SIZES.many;

/// What a piece of `co` may ask for.
pub type Line = co_growth::Line<What>;
/// A thing that a piece of `co` asks for, and by how much it may grow.
pub type Grows = co_growth::Grows<What>;

/// What a count is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum What {
    /// Calls of GitHub.
    Calls,
    /// Pull requests asked about in them; a call about anything else counts one.
    Asked,
    /// Programs started.
    Programs,
    /// Files of the store and of the queue read.
    Files,
    /// Files of the store looked at for a change.
    Looks,
    /// Times the verdicts on a request are gone through.
    Tallies,
}

impl What {
    const ALL: [What; 6] = [
        What::Calls,
        What::Asked,
        What::Programs,
        What::Files,
        What::Looks,
        What::Tallies,
    ];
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
        let calls =
            |of: fn(&Called) -> usize| self.calls.values().map(of).sum::<usize>() as u64;
        match what {
            What::Calls => calls(|called| called.calls),
            What::Asked => calls(|called| called.items),
            What::Programs => self.used.programs,
            What::Files => self.used.files,
            What::Looks => self.used.looks,
            What::Tallies => self.used.tallies,
        }
    }
}

impl From<&Cost> for Counts<What> {
    /// Each thing that was asked for at all.
    fn from(cost: &Cost) -> Counts<What> {
        let counted = What::ALL.map(|what| (what, cost.count(what)));
        counted
            .into_iter()
            .filter(|(_, count)| *count > 0)
            .collect()
    }
}

/// A line held against what runs of `co` cost. A failure prints the costs too, which name each call.
pub trait HoldsCosts {
    /// Fails unless the first run and the repeat ask for what the line says: `few` at [`FEW`], `many` at [`MANY`].
    #[track_caller]
    fn holds_costs(&self, few: &[Cost; 2], many: &[Cost; 2]);
    /// [`HoldsCosts::holds_costs`] for a piece that has no repeat, such as a start.
    #[track_caller]
    fn holds_first_costs(&self, few: &Cost, many: &Cost);
    /// Where the first run and the repeat ask for something else than the line says.
    fn broken_by(&self, few: &[Cost; 2], many: &[Cost; 2]) -> Vec<String>;
}

impl HoldsCosts for Line {
    #[track_caller]
    fn holds_costs(&self, few: &[Cost; 2], many: &[Cost; 2]) {
        let faults = self.broken_by(few, many);
        assert!(
            faults.is_empty(),
            "{}: {faults:#?}\n{few:?}\n{many:?}",
            self.of
        );
    }

    #[track_caller]
    fn holds_first_costs(&self, few: &Cost, many: &Cost) {
        let faults = self.broken_first(SIZES, &few.into(), &many.into());
        assert!(
            faults.is_empty(),
            "{}: {faults:#?}\n{few:?}\n{many:?}",
            self.of
        );
    }

    fn broken_by(&self, few: &[Cost; 2], many: &[Cost; 2]) -> Vec<String> {
        let counts = |costs: &[Cost; 2]| costs.each_ref().map(Counts::from);
        self.broken(SIZES, &counts(few), &counts(many))
    }
}
