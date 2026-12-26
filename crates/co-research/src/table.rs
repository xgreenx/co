//! A research's table after a round: each arm's hits, false alarms, time and cost over all its rounds, judged against
//! today's on the same cases by the plan's bar.

use std::{
    cmp::Ordering,
    collections::{
        BTreeSet,
        HashMap,
    },
    fmt,
};

use crate::{
    AnswerMark,
    Asks,
    Bar,
    Ended,
    KeyMark,
    Name,
    Plan,
};

/// Fewer runs than this, or one case, and an arm has no result yet.
const RUNS: usize = 3;

/// One run of a round, with its judge's word where it has one.
#[derive(Clone, Copy, Debug)]
pub struct MarkedRun<'r> {
    /// The arm it asked.
    pub arm: &'r Name,
    /// The case it answered.
    pub case: &'r Name,
    /// The hash of what it was asked.
    pub asked: &'r str,
    /// How it ended.
    pub ended: &'r Ended,
    /// The judge's word; none for a run without an answer, or an answer no judge scored yet.
    pub judged: Option<&'r AnswerMark>,
    /// How long it ran.
    pub seconds: u64,
    /// What it cost, its judges included.
    pub cents: u32,
}

/// What an arm reached over some cases.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ArmScore {
    /// The runs that tell something of it.
    pub runs: usize,
    /// The runs whose answer the judge counted as a hit.
    pub hits: usize,
    /// The runs that reached a part.
    pub halves: usize,
    /// The runs whose answer raised one false alarm or more.
    pub false_alarms: usize,
    /// The cases it ran on.
    pub cases: usize,
    /// Its answers that no judge scored yet.
    pub unscored: usize,
    /// The time of all its runs.
    pub seconds: u64,
    /// What its runs and their judges cost.
    pub cents: u64,
}

/// How an arm stands beside today's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArmStands {
    /// It is today's.
    Today,
    /// It, or today's on its cases, has fewer than three runs, one case, or an answer no judge scored yet.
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

/// A research's table after a round.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RoundTable {
    /// Each arm, in the plan's order, over all rounds.
    pub lines: Vec<ArmLine>,
    /// What the last round's runs cost, in cents.
    pub cents: u64,
}

impl ArmScore {
    fn of<'r>(runs: impl Iterator<Item = &'r MarkedRun<'r>>) -> Option<ArmScore> {
        let mut score = ArmScore::default();
        let mut cases = BTreeSet::new();
        for run in runs {
            score.runs += 1;
            cases.insert(run.case);
            score.seconds += run.seconds;
            score.cents += u64::from(run.cents);
            let Some(judged) = run.judged else {
                score.unscored += usize::from(run.ended == &Ended::Answered);
                continue;
            };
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

    /// Whether it has three runs or more on two cases or more, each answer scored.
    fn tells(&self) -> bool {
        self.runs >= RUNS && self.cases > 1 && self.unscored == 0
    }

    /// How the share of `part` in its runs stands to that of `other` in the runs of `today` and `points` hundredths more, with no
    /// share rounded.
    fn beside(
        &self,
        part: usize,
        today: &ArmScore,
        other: usize,
        points: u8,
    ) -> Ordering {
        let own = part * 100 * today.runs;
        own.cmp(&(other * 100 * self.runs + usize::from(points) * self.runs * today.runs))
    }
}

impl RoundTable {
    /// The table of `plan` over the runs of all its rounds, in their order: `earlier`, and `last`, the newest one, whose cost it
    /// tells. A case that the plan has no more counts for nothing.
    pub fn of(
        plan: &Plan,
        earlier: &[MarkedRun<'_>],
        last: &[MarkedRun<'_>],
    ) -> RoundTable {
        let kept: BTreeSet<&Name> = plan
            .cases
            .iter()
            .filter(|case| case.decides)
            .map(|case| &case.name)
            .collect();
        let today = plan.arms.iter().find(|arm| arm.asks == Asks::Today);
        let all = || {
            let runs = earlier.iter().chain(last);
            runs.filter(|run| {
                run.ended.tells() && plan.cases.iter().any(|case| &case.name == run.case)
            })
        };
        // What co asked last about each case. A run of an older text is none of today's.
        let newest: HashMap<&Name, &str> = all()
            .filter(|run| today.is_some_and(|today| run.arm == &today.name))
            .map(|run| (run.case, run.asked))
            .collect();
        let runs = || {
            all().filter(|run| {
                today.is_none_or(|today| run.arm != &today.name)
                    || newest.get(run.case) == Some(&run.asked)
            })
        };
        let score = |arm: &Name, decides: bool| {
            ArmScore::of(
                runs().filter(|run| run.arm == arm && kept.contains(run.case) == decides),
            )
        };
        let lines = plan.arms.iter().map(|arm| {
            let own = score(&arm.name, false).unwrap_or_default();
            // Today's is read on the cases the arm ran, in whichever round, so an arm added later is held against it too.
            let cases: BTreeSet<&Name> = runs()
                .filter(|run| run.arm == &arm.name && !kept.contains(run.case))
                .map(|run| run.case)
                .collect();
            let beside = today.and_then(|today| {
                ArmScore::of(
                    runs()
                        .filter(|run| run.arm == &today.name && cases.contains(run.case)),
                )
            });
            let standing = match (&arm.asks, &beside) {
                (Asks::Today, _) => ArmStands::Today,
                (_, Some(today)) if own.tells() && today.tells() => {
                    let Bar {
                        hits_percent,
                        false_alarms_percent,
                    } = plan.bar;
                    let hits =
                        own.beside(own.hits, today, today.hits, hits_percent.get());
                    let alarms = own.beside(
                        own.false_alarms,
                        today,
                        today.false_alarms,
                        false_alarms_percent.get(),
                    );
                    match hits.is_ge() && alarms.is_le() {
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
            cents: last.iter().map(|run| u64::from(run.cents)).sum(),
        }
    }

    /// The answers of all its arms that no judge scored yet.
    pub fn unscored(&self) -> usize {
        let kept = |line: &ArmLine| line.kept.as_ref().map_or(0, |kept| kept.unscored);
        self.lines
            .iter()
            .map(|line| line.score.unscored + kept(line))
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
        writeln!(
            f,
            "\nThe last round cost {}.{:02} USD.",
            self.cents / 100,
            self.cents % 100
        )?;
        match self.unscored() {
            0 => {}
            unscored => writeln!(
                f,
                "\nAnswers that no judge scored yet: {unscored}. No arm with one, or held against today's with one, is \
                 called better or not."
            )?,
        }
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
