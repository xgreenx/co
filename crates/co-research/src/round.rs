//! What a round asks for.

use crate::{
    ResearchToml,
    plan::{
        Arm,
        Case,
        Plan,
    },
};

/// One answer of a round: an agent of its own gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ask<'p> {
    /// What it is asked by.
    pub arm: &'p Arm,
    /// What it is asked about.
    pub case: &'p Case,
}

/// The answers of a round, all of which are asked for at the same time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Round<'p>(Vec<Ask<'p>>);

impl Plan {
    /// The first round, the fastest there is: every arm on every case at once, each as often as the arm says, but for the
    /// cases that are kept back.
    pub fn first_round(&self) -> Round<'_> {
        let cases = || self.cases.iter().filter(|case| !case.decides);
        let asks = self.arms.iter().flat_map(|arm| {
            cases()
                .flat_map(move |case| (0..arm.runs.get()).map(move |_| Ask { arm, case }))
        });
        Round(asks.collect())
    }
}

impl<'p> Round<'p> {
    /// Each answer.
    pub fn asks(&self) -> &[Ask<'p>] {
        &self.0
    }

    /// What it costs in dollars, by what `settings` say of one step.
    pub fn dollars(&self, settings: &ResearchToml) -> f64 {
        let steps: usize = self.0.iter().map(|ask| ask.arm.asks.steps()).sum();
        steps as f64 * settings.step_dollars
    }
}
