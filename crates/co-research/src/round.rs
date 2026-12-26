//! What a round asks for, and which round may start.

use std::{
    collections::BTreeSet,
    fmt,
};

use co_core::Refuses;
use thiserror::Error;

use crate::{
    Research,
    ResearchToml,
    drawn::{
        Ended,
        RoundError,
    },
    plan::{
        Arm,
        Asks,
        Case,
        Name,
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

/// The arms and cases that a round is asked for; without any, all that nobody asked yet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    /// These arms alone; every arm without one.
    pub arms: Vec<Name>,
    /// These cases alone; every case that is not kept back without one.
    pub cases: Vec<Name>,
}

/// What the rounds before answered and cost.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Past {
    /// Each arm with a case that an agent answered it about.
    pub asked: BTreeSet<(Name, Name)>,
    /// What all their runs cost in dollars, as far as it is known.
    pub dollars: f64,
    /// The steps of the runs that answered, and what those cost: one that was broken off paid for a part of its steps.
    pub steps: (usize, f64),
}

impl Past {
    /// The rounds of `research`, whose arms `plan` tells. One that has not ended yet has told nothing.
    pub fn of(research: &Research, plan: &Plan) -> Result<Past, RoundError> {
        let mut past = Past::default();
        for round in research.rounds()? {
            for run in round.drawn()?.map(|drawn| drawn.runs).unwrap_or_default() {
                let arm = plan.arms.iter().find(|arm| arm.name == run.arm);
                let dollars = run.cents.map(|cents| f64::from(cents) / 100.0);
                past.dollars += dollars.unwrap_or_default();
                if run.ended == Ended::Answered {
                    if let (Some(arm), Some(dollars)) = (arm, dollars) {
                        past.steps.0 += arm.asks.steps();
                        past.steps.1 += dollars;
                    }
                    past.asked.insert((run.arm, run.case));
                }
            }
        }
        Ok(past)
    }
}

/// What a round costs, in dollars at list price.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Price {
    /// The round itself.
    pub round: f64,
    /// The rounds before it.
    pub before: f64,
}

/// The limit above which the manager says yes first.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Over {
    /// That of one round.
    Round(f64),
    /// That of all rounds of a research.
    Research(f64),
}

impl Price {
    /// The limit of `settings` that the round goes above.
    pub fn over(&self, settings: &ResearchToml) -> Option<Over> {
        let ResearchToml {
            round_dollars: round,
            research_dollars: research,
            ..
        } = *settings;
        if self.round > round {
            return Some(Over::Round(round));
        }
        (self.before + self.round > research).then_some(Over::Research(research))
    }
}

impl fmt::Display for Over {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Over::Round(limit) => write!(f, "above the ${limit:.2} of one round"),
            Over::Research(limit) => {
                write!(
                    f,
                    "with the rounds before above the ${limit:.2} of one research"
                )
            }
        }
    }
}

/// Why a round may not start.
#[derive(Clone, Debug, Error, PartialEq, Eq)]
pub enum NoRound {
    /// The plan has no arm or case of this name.
    #[error("the plan has no arm or case called {0}")]
    Unknown(Name),
    /// Each arm was asked about each case.
    #[error(
        "every arm was asked about every case that is not kept back: name the arms or the cases to ask again"
    )]
    AllAsked,
    /// A case that is kept back served its one round.
    #[error(
        "case {0} was kept back for one round and has served it: what was chosen by it can't be proved by it again"
    )]
    Served(Name),
    /// Some that nobody asked yet are left out, and the plan does not say why.
    #[error(
        "nobody asked {} yet, and all agents of a round start at once: ask them in this round too, or say under \
         `beside` in the plan why they can't run beside it",
        .0.iter().map(Name::as_str).collect::<Vec<_>>().join(", ")
    )]
    LeftOut(Vec<Name>),
}

impl Refuses for NoRound {}

impl Plan {
    /// The round of `part` after those of `past`. Without a part it is the fastest there is: every arm at once on each
    /// case that it was not asked about, but for the cases kept back. Today's questions join on each case that they were
    /// not asked about.
    pub fn round(&self, part: &Part, past: &Past) -> Result<Round<'_>, NoRound> {
        let arms = self.arms.iter().map(|arm| &arm.name);
        let cases = self.cases.iter().map(|case| &case.name);
        for (named, known) in [
            (&part.arms, arms.collect::<Vec<_>>()),
            (&part.cases, cases.collect::<Vec<_>>()),
        ] {
            if let Some(name) = named.iter().find(|name| !known.contains(name)) {
                return Err(NoRound::Unknown(name.clone()));
            }
        }
        let asked = |arm: &Arm, case: &Case| {
            let asked = (arm.name.clone(), case.name.clone());
            past.asked.contains(&asked)
        };
        let whole = *part == Part::default();
        let mut round = Vec::new();
        for case in self
            .cases
            .iter()
            .filter(|case| match part.cases.is_empty() {
                true => !case.decides,
                false => part.cases.contains(&case.name),
            })
        {
            if case.decides && self.arms.iter().any(|arm| asked(arm, case)) {
                return Err(NoRound::Served(case.name.clone()));
            }
            for arm in &self.arms {
                let named = part.arms.is_empty() || part.arms.contains(&arm.name);
                let wanted = named && !(whole && asked(arm, case));
                if wanted || arm.asks == Asks::Today && !asked(arm, case) {
                    round.push(Ask { arm, case });
                }
            }
        }
        if round.is_empty() {
            return Err(NoRound::AllAsked);
        }
        let left = self.left_out(&round, past);
        match left.is_empty() || self.beside.is_some() {
            true => Ok(Round(round)),
            false => Err(NoRound::LeftOut(left)),
        }
    }

    /// The arms and the cases, but for those kept back, that neither `past` nor `round` asked at all.
    fn left_out(&self, round: &[Ask<'_>], past: &Past) -> Vec<Name> {
        let arms = self.arms.iter().map(|arm| &arm.name).filter(|name| {
            !round.iter().any(|ask| ask.arm.name == **name)
                && !past.asked.iter().any(|(arm, _)| arm == *name)
        });
        let cases = self.cases.iter().filter(|case| !case.decides);
        let cases = cases.map(|case| &case.name).filter(|name| {
            !round.iter().any(|ask| ask.case.name == **name)
                && !past.asked.iter().any(|(_, case)| case == *name)
        });
        arms.chain(cases).cloned().collect()
    }
}

impl<'p> Round<'p> {
    /// Each answer: every arm about its cases, as often as the arm says.
    pub fn asks(&self) -> impl Iterator<Item = Ask<'p>> {
        let asks = self.0.iter();
        asks.flat_map(|ask| (0..ask.arm.runs.get()).map(move |_| *ask))
    }

    /// Each arm with a case that it is asked about, once.
    pub fn pairs(&self) -> &[Ask<'p>] {
        &self.0
    }

    /// What it costs, by what a step cost in `past`, or by `settings` where no round has told.
    pub fn price(&self, past: &Past, settings: &ResearchToml) -> Price {
        let steps: usize = self.asks().map(|ask| ask.arm.asks.steps()).sum();
        let step = match past.steps {
            (0, _) => settings.step_dollars,
            (told, dollars) => dollars / told as f64,
        };
        Price {
            round: steps as f64 * step,
            before: past.dollars,
        }
    }
}
