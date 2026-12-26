//! What the lints find in a change, put to its author, and how often that led to a mend.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    fmt,
    sync::Arc,
};

use co_core::{
    At,
    PullRequestRef,
};
use co_ledger::LogError;
use co_lints::{
    Found,
    LintMode,
    LintName,
    LintRules,
    Linted,
};
use co_store::{
    store::ReadStore,
    task::{
        Task,
        Tasks,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use super::{
    AnswerLog,
    AnswerRow,
    AskedHere,
    AskedLine,
    AskedPlace,
    AskedPoint,
    Grounds,
    Question,
    RowBody,
    SetName,
};
use crate::{
    company::CompanyError,
    outside::CallId,
};

impl AskedPoint {
    /// Each of `finds`, in their order.
    fn linted<'f>(finds: impl Iterator<Item = &'f Found>) -> Vec<AskedPoint> {
        let mut met: HashMap<(&str, &str, &str), usize> = HashMap::new();
        let points = finds.map(|Found { lint, file, find }| {
            let nth = met.entry((lint.as_str(), file, &find.key)).or_default();
            *nth += 1;
            AskedPoint {
                set: SetName::lints(),
                place: AskedPlace::Line(AskedLine {
                    id: CallId {
                        file: file.clone(),
                        text: find.key.clone(),
                        nth: *nth,
                    },
                    of: lint.into(),
                    line: find.line,
                    says: Some(find.says.clone()),
                }),
                questions: vec![lint.into()],
            }
        });
        points.collect()
    }
}

impl AskedHere {
    /// `asked` with what the lints find after its other places, whose numbers stay: what the head was asked before, in
    /// `here`, and the finds in `linted` of the lints that had not looked then. Where nothing new is asked, `here` takes
    /// those; none where there are none.
    pub(crate) fn linted(
        asked: Option<AskedHere>,
        here: Option<&AskedHere>,
        linted: Option<&Linted>,
        rules: &LintRules,
    ) -> Option<AskedHere> {
        let looked = |name: &LintName| here.is_some_and(|here| here.lints.contains(name));
        let asks = |name: &&LintName| {
            rules.ask() && rules.mode(name.as_str()) != LintMode::Off && !looked(name)
        };
        let read = linted.iter().flat_map(|linted| &linted.read);
        let new: BTreeSet<LintName> = read.filter(asks).cloned().collect();
        let mut asked = match asked {
            Some(mut asked) => {
                let before = here.iter().flat_map(|here| &here.points);
                let of_lints = before.filter(|point| point.set == SetName::lints());
                asked.points.extend(of_lints.cloned());
                asked.lints = here.map(|here| here.lints.clone()).unwrap_or_default();
                asked
            }
            None if new.is_empty() => return None,
            // The answers that ended at this head ended with its first line; one given since stands.
            None => AskedHere {
                lost: Vec::new(),
                ..here?.clone()
            },
        };
        let finds = linted.iter().flat_map(|linted| &linted.finds);
        let finds = finds.filter(|found| new.contains(&found.lint));
        asked.points.extend(AskedPoint::linted(finds));
        asked.lints.extend(new);
        Some(asked)
    }
}

/// What came of the places that one lint found.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct LintCount {
    /// Those that a later head no longer has.
    pub mended: usize,
    /// Those whose author said why the code stays.
    pub why_not: usize,
    /// Those that stand unanswered.
    pub open: usize,
}

impl LintCount {
    /// How many finds came to an end before a lint is judged by them.
    pub const JUDGED_FROM: usize = 10;

    /// Whether it asks in vain more often than not, once enough of its finds came to an end.
    pub fn is_idle(&self) -> bool {
        self.mended + self.why_not >= LintCount::JUDGED_FROM && self.why_not > self.mended
    }
}

/// What came of each lint's finds, by its name.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LintCounts(pub BTreeMap<String, LintCount>);

/// How long a pull request counts after the last word about it.
const COUNTED: SignedDuration = SignedDuration::from_hours(30 * 24);

/// Counts what came of the lints' finds.
pub trait CountsLints {
    /// The counts at `now`, over the pull requests of every task that somebody asked or answered about lately.
    fn lint_counts(&self, now: Timestamp) -> Result<LintCounts, CompanyError>;
}

impl CountsLints for ReadStore {
    fn lint_counts(&self, now: Timestamp) -> Result<LintCounts, CompanyError> {
        let listing = self.tasks()?;
        let tasks = listing.tasks.iter().map(Arc::as_ref);
        Ok(LintCounts::of(self, tasks, &(now - COUNTED).into())?)
    }
}

impl LintCounts {
    /// Over the pull requests of `listed` on which somebody asked or answered since `since`.
    fn of<'t>(
        tasks: &(impl Tasks + ?Sized),
        listed: impl IntoIterator<Item = &'t Task>,
        since: &At,
    ) -> Result<LintCounts, LogError> {
        let mut counts = LintCounts::default();
        for task in listed {
            if task.prs.is_empty() {
                continue;
            }
            let rows = AnswerLog::rows(tasks, &task.id, task.prs.keys())?;
            let mut by_request: HashMap<&PullRequestRef, Vec<&AnswerRow>> =
                HashMap::new();
            for row in &rows {
                by_request.entry(&row.url).or_default().push(row);
            }
            by_request
                .into_values()
                .filter(|rows| rows.iter().any(|row| row.at >= *since))
                .for_each(|rows| counts.add(&rows));
        }
        Ok(counts)
    }

    /// Adds what came of the finds in one pull request, whose lines are `rows`.
    fn add(&mut self, rows: &[&AnswerRow]) {
        let lints = SetName::lints();
        let mut found: HashSet<Question> = HashSet::new();
        // Where its lint looked last, a find is there or mended.
        let mut last: HashMap<&str, HashSet<Question>> = HashMap::new();
        let mut why_not: HashSet<&Question> = HashSet::new();
        for row in rows {
            match &row.body {
                RowBody::Asked(asked) => {
                    for lint in &asked.lints {
                        last.insert(lint.as_str(), HashSet::new());
                    }
                    for point in asked.points.iter().filter(|point| point.set == lints) {
                        for name in &point.questions {
                            let question = point.question(name);
                            found.insert(question.clone());
                            last.entry(name.as_str()).or_default().insert(question);
                        }
                    }
                }
                RowBody::Answered { answers } => {
                    let reasons = answers.iter().filter(|answer| {
                        answer.to.set == lints
                            && matches!(answer.grounds, Grounds::Cannot(_))
                    });
                    why_not.extend(reasons.map(|answer| &answer.to));
                }
                _ => {}
            }
        }
        for one in &found {
            let count = self.0.entry(one.question.to_string()).or_default();
            if why_not.contains(one) {
                count.why_not += 1;
            } else if last
                .get(one.question.as_str())
                .is_some_and(|last| last.contains(one))
            {
                count.open += 1;
            } else {
                count.mended += 1;
            }
        }
    }
}

impl fmt::Display for LintCounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "{:<34} {:>8} {:>9} {:>8}",
            "lint", "mended", "why not", "open"
        )?;
        for (
            lint,
            LintCount {
                mended,
                why_not,
                open,
            },
        ) in &self.0
        {
            writeln!(f, "{lint:<34} {mended:>8} {why_not:>9} {open:>8}")?;
        }
        Ok(())
    }
}
