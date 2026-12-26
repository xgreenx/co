//! What a round asks for, and which round may start.

use std::{
    collections::BTreeSet,
    fmt,
    str::FromStr,
};

use co_core::Refuses;
use co_staff::agent::Cents;
use thiserror::Error;

use crate::{
    Research,
    ResearchToml,
    Today,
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
    /// The steps of the runs that answered, and what those cost with their judges: one that was broken off paid for a part of its steps.
    pub steps: (usize, f64),
}

impl Past {
    /// The rounds of `research`, whose arms `plan` tells and today's arm `today`: what that was asked in other words counts as
    /// asked no more. A run or a judge that never ended counts as all it might
    /// spend.
    pub fn of(
        research: &Research,
        plan: &Plan,
        today: &Today,
    ) -> Result<Past, RoundError> {
        let mut past = Past::default();
        for round in research.rounds()? {
            for run in round.drawn()?.map(|drawn| drawn.runs).unwrap_or_default() {
                let arm = plan.arms.iter().find(|arm| arm.name == run.arm);
                let dollars = f64::from(run.cents) / 100.0;
                past.dollars += dollars;
                if run.ended == Ended::Answered {
                    if let Some(arm) = arm {
                        past.steps.0 += arm.asks.steps();
                        past.steps.1 += dollars;
                    }
                    let case = plan.cases.iter().find(|case| case.name == run.case);
                    let now = |(arm, case)| today.asks(arm, case, &run.asked);
                    if arm.zip(case).is_none_or(now) {
                        past.asked.insert((run.arm, run.case));
                    }
                }
            }
        }
        Ok(past)
    }

    /// What they cost.
    pub fn cents(&self) -> Cents {
        Cents((self.dollars * 100.0).round() as u32)
    }
}

/// How many times its price a round may cost: an answer costs more than the mean about every second time.
const SPREAD: f64 = 1.5;
/// What a judge may cost as a part of what a step may.
const JUDGE: f64 = 0.25;

/// A sum that somebody says yes to, in dollars at list price: above zero, and with an end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Dollars(pub Cents);

/// What is typed is no such sum.
#[derive(Clone, Copy, Debug, Error, PartialEq, Eq)]
#[error("a sum in dollars above zero, such as 30, and at most a million")]
pub struct NoDollars;

impl FromStr for Dollars {
    type Err = NoDollars;

    fn from_str(typed: &str) -> Result<Dollars, NoDollars> {
        let cents = typed.parse::<f64>().map_err(|_| NoDollars)? * 100.0;
        match (1.0..=100_000_000.0).contains(&cents) {
            true => Ok(Dollars(Cents(cents as u32))),
            false => Err(NoDollars),
        }
    }
}

impl From<Dollars> for f64 {
    fn from(Dollars(Cents(cents)): Dollars) -> f64 {
        f64::from(cents) / 100.0
    }
}

/// What each step of an agent and each judge may cost.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shares {
    /// A step; one that costs less leaves more to the next of its agent.
    pub step: Cents,
    /// A judge.
    pub judge: Cents,
}

impl Shares {
    /// Those where a step may cost `dollars`.
    pub fn of_step(dollars: f64) -> Shares {
        let step = dollars * 100.0;
        Shares {
            step: Cents(step as u32),
            judge: Cents((step * JUDGE) as u32),
        }
    }
}

/// What a round costs, in dollars at list price.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Price {
    /// The round itself, by what a step cost on average.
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
    /// That of the judges alone, for each of `left` answers that the rounds of `past` left without a score.
    pub fn of_judges(left: usize, past: &Past, settings: &ResearchToml) -> Price {
        let none = Price {
            round: 0.0,
            before: past.dollars,
        };
        none.with_judges(left, settings)
    }

    /// The same with a judge for each of `left` answers that the rounds before left without a score.
    pub fn with_judges(self, left: usize, settings: &ResearchToml) -> Price {
        Price {
            round: self.round + left as f64 * settings.step_dollars * JUDGE,
            ..self
        }
    }

    /// The most the round needs, where its answers cost more than the mean.
    pub fn most(&self) -> f64 {
        self.round * SPREAD
    }

    /// What the round may cost in all: the sum that the manager `agreed` to, else what both limits of `settings` leave. None
    /// where that is less than it needs.
    pub fn cap(&self, settings: &ResearchToml, agreed: Option<Dollars>) -> Option<f64> {
        let left = settings.research_dollars - self.before;
        let cap = agreed.map_or(settings.round_dollars.min(left), f64::from);
        (self.most() <= cap).then_some(cap)
    }

    /// The limit of `settings` that the round may go above.
    pub fn over(&self, settings: &ResearchToml) -> Option<Over> {
        let ResearchToml {
            round_dollars: round,
            research_dollars: research,
            ..
        } = *settings;
        if self.most() > round {
            return Some(Over::Round(round));
        }
        (self.before + self.most() > research).then_some(Over::Research(research))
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

    /// What each step and each judge may cost for the whole round, with the judges of the `left` answers that an earlier one
    /// left without a score, to cost no more than `cap` dollars.
    pub fn shares(&self, cap: f64, left: usize) -> Shares {
        let steps: usize = self.asks().map(|ask| ask.arm.asks.steps()).sum();
        let judges = self.asks().count() + left;
        Shares::of_step(cap / (steps as f64 + judges as f64 * JUDGE))
    }
}
