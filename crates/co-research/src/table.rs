//! A round's table: each arm's hits, false alarms, time and cost, judged against today's by the plan's bar.

use std::{
    collections::BTreeSet,
    fmt,
};

use crate::{
    AnswerMark,
    Asks,
    KeyMark,
    Name,
    Plan,
};

/// Fewer runs than this, or one case, and an arm has no result yet.
const RUNS: usize = 3;

/// One run of a round, once its judge spoke.
#[derive(Clone, Copy, Debug)]
pub struct MarkedRun<'r> {
    /// The arm it asked.
    pub arm: &'r Name,
    /// The case it answered.
    pub case: &'r Name,
    /// The judge's word; none for a run without an answer.
    pub judged: Option<&'r AnswerMark>,
    /// How long it ran.
    pub seconds: u64,
    /// What it cost; none where it was cut off before it told.
    pub cents: Option<u32>,
}

/// What an arm reached over some cases.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArmScore {
    /// The runs started.
    pub runs: usize,
    /// The runs whose answer the judge counted as a hit.
    pub hits: usize,
    /// The runs that reached a part.
    pub halves: usize,
    /// The runs whose answer raised one false alarm or more.
    pub false_alarms: usize,
    /// The cases it ran on.
    pub cases: usize,
    /// The time of all its runs.
    pub seconds: u64,
    /// What its runs cost that told it.
    pub cents: u64,
}

/// How an arm stands beside today's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmStands {
    /// It is today's.
    Today,
    /// It, or today's, has fewer than three runs or one case.
    NoResultYet,
    /// It clears the bar.
    Better,
    /// It does not.
    NotBetter,
}

/// One arm's line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArmLine {
    /// The arm.
    pub arm: Name,
    /// On the cases that are not kept back.
    pub score: ArmScore,
    /// How it stands.
    pub standing: ArmStands,
    /// On the cases kept back, numbers alone; none where it ran on none.
    pub kept: Option<ArmScore>,
}

/// A round's table.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoundTable {
    /// Each arm, in the plan's order.
    pub lines: Vec<ArmLine>,
}

impl ArmScore {
    fn of<'r>(runs: impl Iterator<Item = &'r MarkedRun<'r>>) -> Option<ArmScore> {
        let mut score = ArmScore::default();
        let mut cases = BTreeSet::new();
        for run in runs {
            score.runs += 1;
            cases.insert(run.case);
            score.seconds += run.seconds;
            score.cents += u64::from(run.cents.unwrap_or_default());
            let Some(judged) = run.judged else { continue };
            match judged.mark {
                KeyMark::Hit => score.hits += 1,
                KeyMark::Half => score.halves += 1,
                KeyMark::None => {}
            }
            if !judged.false_alarms.is_empty() {
                score.false_alarms += 1;
            }
        }
        score.cases = cases.len();
        (score.runs > 0).then_some(score)
    }

    /// Whether it has three runs or more on two cases or more.
    fn tells(&self) -> bool {
        self.runs >= RUNS && self.cases > 1
    }

    /// `part` of its runs, in percent.
    fn share(&self, part: usize) -> usize {
        part * 100 / self.runs.max(1)
    }
}

impl RoundTable {
    /// The table of `scored`, the runs of one round of `plan`.
    pub fn of(plan: &Plan, scored: &[MarkedRun<'_>]) -> RoundTable {
        let kept: BTreeSet<&Name> = plan
            .cases
            .iter()
            .filter(|case| case.decides)
            .map(|case| &case.name)
            .collect();
        let score = |arm: &Name, decides: bool| {
            ArmScore::of(
                scored
                    .iter()
                    .filter(|run| run.arm == arm && kept.contains(run.case) == decides),
            )
        };
        let today = plan
            .arms
            .iter()
            .find(|arm| arm.asks == Asks::Today)
            .and_then(|arm| score(&arm.name, false));
        let lines = plan.arms.iter().map(|arm| {
            let own = score(&arm.name, false).unwrap_or_default();
            let standing = match (&arm.asks, &today) {
                (Asks::Today, _) => ArmStands::Today,
                (_, Some(today)) if own.tells() && today.tells() => {
                    let hits = own.share(own.hits)
                        >= today.share(today.hits)
                            + usize::from(plan.bar.hits_percent.get());
                    let alarms = own.share(own.false_alarms)
                        <= today.share(today.false_alarms)
                            + usize::from(plan.bar.false_alarms_percent.get());
                    match hits && alarms {
                        true => ArmStands::Better,
                        false => ArmStands::NotBetter,
                    }
                }
                _ => ArmStands::NoResultYet,
            };
            ArmLine {
                arm: arm.name.clone(),
                score: own,
                standing,
                kept: score(&arm.name, true),
            }
        });
        RoundTable {
            lines: lines.collect(),
        }
    }

    /// What the round cost, in cents, of the runs that told it.
    pub fn cents(&self) -> u64 {
        let kept = |line: &ArmLine| line.kept.as_ref().map_or(0, |kept| kept.cents);
        self.lines
            .iter()
            .map(|line| line.score.cents + kept(line))
            .sum()
    }
}

impl fmt::Display for ArmStands {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ArmStands::Today => "today's",
            ArmStands::NoResultYet => "no result yet",
            ArmStands::Better => "better than today's",
            ArmStands::NotBetter => "not better",
        })
    }
}

impl fmt::Display for RoundTable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "| arm | runs | cases | hits | halves | false alarms | minutes | USD | stands |"
        )?;
        writeln!(f, "|---|---|---|---|---|---|---|---|---|")?;
        let row =
            |f: &mut fmt::Formatter<'_>, name: &Name, score: &ArmScore, stands: &str| {
                writeln!(
                    f,
                    "| {name} | {} | {} | {} | {} | {} | {} | {}.{:02} | {stands} |",
                    score.runs,
                    score.cases,
                    score.hits,
                    score.halves,
                    score.false_alarms,
                    score.seconds.div_ceil(60),
                    score.cents / 100,
                    score.cents % 100,
                )
            };
        for line in &self.lines {
            row(f, &line.arm, &line.score, &line.standing.to_string())?;
        }
        let kept: Vec<&ArmLine> = self
            .lines
            .iter()
            .filter(|line| line.kept.is_some())
            .collect();
        if !kept.is_empty() {
            writeln!(f, "\nOn the cases kept back, numbers alone:\n")?;
            writeln!(
                f,
                "| arm | runs | cases | hits | halves | false alarms | minutes | USD | stands |"
            )?;
            writeln!(f, "|---|---|---|---|---|---|---|---|---|")?;
            for line in kept {
                if let Some(score) = &line.kept {
                    row(f, &line.arm, score, "")?;
                }
            }
        }
        let cents = self.cents();
        writeln!(
            f,
            "\nThe round cost {}.{:02} USD.",
            cents / 100,
            cents % 100
        )?;
        for line in self
            .lines
            .iter()
            .filter(|line| line.standing == ArmStands::Better)
        {
            writeln!(
                f,
                "\n`{}` cleared the bar: its questions go into `build/questions.toml` by one proposed change.",
                line.arm
            )?;
        }
        Ok(())
    }
}
