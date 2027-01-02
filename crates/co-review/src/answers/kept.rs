//! What the kept checks find in a change, among the questions to its author.

use std::{
    collections::BTreeMap,
    fmt,
};

use co_core::{
    At,
    Sha,
};
use co_lints::{
    Gap,
    KeptCheck,
    KeptName,
    KeptSaid,
    KeptStands,
    LintMode,
    RepoChecks,
};

use super::{
    AnswerLog,
    Answered,
    AskedHead,
    AskedLine,
    AskedPlace,
    Grounds,
    Judged,
    PlaceId,
    Question,
    SetName,
    Standing,
};
use crate::{
    keptanswers::{
        KeptFind,
        KeptJudged,
        KeptLog,
        KeptReason,
    },
    outside::CallId,
};

/// What is said of a check that nobody had look at a head.
const NOT_ASKED: &str = "nobody asked it at this head yet";

/// What the kept checks of its repository say of a change at one head.
#[derive(Clone, Debug, Default)]
pub(crate) struct KeptHead {
    /// Each place that its author is asked about, by the question that stands for it.
    finds: Vec<(Question, KeptFind)>,
    /// The checks that did not look, and why.
    gaps: Vec<(KeptName, LintMode, Gap)>,
    /// What the settings hold that is no check.
    told: Vec<String>,
}

impl KeptHead {
    /// Why an approve waits though no question is open: a check that it waits for did not look yet, or the change itself keeps
    /// one that refuses from running. None where there is no such check.
    pub(crate) fn waits(&self) -> Option<String> {
        let holds = self
            .gaps
            .iter()
            .filter(|(_, strength, gap)| strength.holds_by(gap));
        let named: Vec<String> = holds
            .map(|(name, _, gap)| format!("{name}: {}", gap.why()))
            .collect();
        (!named.is_empty()).then(|| {
            format!(
                "these checks that the repository keeps did not look at its newest version: {}",
                named.join("; ")
            )
        })
    }

    /// The place that `question` stands for.
    fn find(&self, question: &Question) -> Option<&KeptFind> {
        let mut finds = self.finds.iter();
        finds.find(|(one, _)| one == question).map(|(_, find)| find)
    }

    /// Takes those out of `answers` that are about a kept check, as its own log keeps them.
    pub(crate) fn reasons(&self, answers: &mut Vec<Answered>) -> Vec<KeptReason> {
        let of_kept = answers.extract_if(.., |one| one.to.set == SetName::kept());
        let reasons = of_kept.filter_map(|one| {
            let Grounds::Cannot(why) = one.grounds else {
                return None;
            };
            Some(KeptReason {
                to: self.find(&one.to)?.clone(),
                why,
                mended: one.mended,
            })
        });
        reasons.collect()
    }

    /// The same of a reviewer's judgements.
    pub(crate) fn judged(&self, judgements: &mut Vec<Judged>) -> Vec<KeptJudged> {
        let of_kept = judgements.extract_if(.., |one| one.of.set == SetName::kept());
        let judged = of_kept.filter_map(|one| {
            Some(KeptJudged {
                of: self.find(&one.of)?.clone(),
                judgement: one.judgement,
            })
        });
        judged.collect()
    }
}

impl fmt::Display for KeptHead {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut by_why: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (name, _, gap) in &self.gaps {
            by_why.entry(gap.why()).or_default().push(name.as_str());
        }
        for (why, names) in by_why {
            writeln!(
                f,
                "these checks that the repository keeps did not look at the change: {}: {why}",
                names.join(", ")
            )?;
        }
        for told in &self.told {
            writeln!(f, "of the checks that the repository keeps: {told}")?;
        }
        Ok(())
    }
}

/// What the author of a change is asked about a place that a kept check finds.
pub(crate) trait AsksKept {
    /// Its words.
    fn words(&self) -> String;
}

impl AsksKept for KeptCheck {
    fn words(&self) -> String {
        let because = &self.because;
        match self.strength {
            LintMode::Refuse => format!(
                "This check found the fault of {because} once. Mend each place: the request stays a draft as long as one is \
                 there."
            ),
            _ => format!(
                "This check found the fault of {because} once. Is it the same here?"
            ),
        }
    }
}

impl AnswerLog {
    /// How each question stands at `sha`, with what the checks `of` its repository say there by `kept`.
    pub(crate) fn beside(
        &self,
        kept: &KeptLog,
        of: &RepoChecks,
        sha: &Sha,
    ) -> Option<AskedHead> {
        Some(self.at(sha)?.with_kept(self.since(sha), kept, of, sha))
    }
}

impl AskedHead {
    /// The same with what the checks `of` its repository say at `sha` by `log`. `since` holds when each place was asked there
    /// first, so that a place keeps its number however many come later.
    fn with_kept(
        mut self,
        since: Vec<At>,
        log: &KeptLog,
        of: &RepoChecks,
        sha: &Sha,
    ) -> AskedHead {
        let here = log.here(sha).unwrap_or_default();
        let gaps = of.checks.iter().filter_map(|check| {
            let sum = check.sum();
            let said = here
                .iter()
                .find(|one| one.name == check.name && one.sum == sum)
                .map(|one| &one.said);
            let gap = match said {
                Some(KeptSaid::Looked(_)) => return None,
                Some(KeptSaid::Not(gap)) => gap.clone(),
                None => Gap::NotYet(NOT_ASKED.to_owned()),
            };
            Some((check.name.clone(), check.strength, gap))
        });
        self.kept.gaps = gaps.collect();
        self.kept.told = of.told();
        let reasons = log.reasons(sha);
        let mut points: Vec<_> = since.into_iter().zip(self.points).collect();
        for (at, find, place) in log.finds(sha) {
            let check = of.checks.iter().find(|check| check.name == find.check);
            let Some(check) = check.filter(|check| check.sum() == find.sum) else {
                continue;
            };
            let id = CallId {
                file: find.at.file.clone(),
                text: format!("{}: {}", find.at.function, find.at.text),
                nth: find.at.nth,
            };
            let question = Question {
                set: SetName::kept(),
                place: PlaceId::Line(id.clone()),
                question: (&find.check).into(),
            };
            let standing = match reasons.get(&find) {
                // No reason lets it pass: it holds until it is gone.
                _ if check.strength == LintMode::Refuse => Standing::Open,
                None => Standing::Open,
                Some((_, true)) => Standing::Judged,
                Some((why, false)) => {
                    Standing::Answered(Grounds::Cannot((*why).to_owned()))
                }
            };
            let says = match place.stands {
                KeptStands::Open => "it can't tell here",
                _ => "it says no here",
            };
            let why = place.why.lines().collect::<Vec<_>>().join(" ");
            let says = match why.as_str() {
                "" => format!("in `{}`: {says}", find.at.function),
                why => format!("in `{}`: {says}: {why}", find.at.function),
            };
            let place = AskedPlace::Line(AskedLine {
                id,
                of: (&find.check).into(),
                line: place.line,
                says: Some(says),
            });
            points.push((at, (place, vec![(question.clone(), standing)])));
            self.kept.finds.push((question, find));
        }
        points.sort_by_key(|(at, _)| *at);
        self.points = points.into_iter().map(|(_, point)| point).collect();
        self
    }
}
