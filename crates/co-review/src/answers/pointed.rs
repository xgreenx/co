//! The points of the owner that a change builds: each feature of a decision that holds, named by a row of the change, is
//! put to its author with the owner's words. The author answers whether it is built as asked, with where; changed, with
//! what and why; or left to another open row that names it. One reviewer judges those answers: the task's lead, or an
//! architect where the lead wrote a row of the change or builds it.

use std::{
    collections::BTreeSet,
    fmt,
};

use co_core::{
    ARCHITECT,
    Body,
    Group,
    PointId,
    PullRequestRef,
    TEAM_LEAD,
};
use co_ledger::decisions::{
    Hold,
    Ledger,
    Moment,
};
use co_store::{
    spec::FeatureName,
    stamp::UtcDay as _,
    store::ReadStore,
    task::{
        Task,
        Tasks as _,
    },
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    AskedLine,
    AskedPlace,
    AskedPoint,
    Grounds,
    SetName,
};
use crate::{
    company::{
        Company,
        CompanyError,
    },
    outside::{
        CallId,
        CallKind,
        QuestionName,
    },
};

/// How an answer that a point was changed begins.
const CHANGED: &str = "changed:";

/// How an answer that another row builds a point begins.
const IN: &str = "in ";

/// A point of the owner, as an author is asked about it.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct OwnerPoint {
    /// The point as its file and its feature as its text, by which a later head knows it. An earlier version reads these
    /// fields as a line's.
    #[serde(flatten)]
    known: AskedLine,
    /// The part of the owner's words that it answers, as he wrote them; empty where nobody named it.
    said: String,
}

impl OwnerPoint {
    /// What it is known by at a later head.
    pub(crate) fn id(&self) -> &CallId {
        &self.known.id
    }

    /// Its feature, `T-0001/Talk`.
    fn feature(&self) -> &str {
        &self.known.id.text
    }
}

impl fmt::Display for OwnerPoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let CallId { file, text, .. } = &self.known.id;
        match self.said.as_str() {
            "" => write!(f, "{file} {text}: no words of the owner named"),
            said => write!(f, "{file} {text}: \"{said}\""),
        }
    }
}

/// What an author says of a point.
#[derive(Debug, PartialEq, Eq)]
enum PointAnswer<'g> {
    /// Built as the owner asked, where the answer shows.
    AsAsked,
    /// Built otherwise: what and why.
    Changed,
    /// Another row builds it.
    In(&'g str),
}

impl<'g> PointAnswer<'g> {
    /// What `grounds` say of a point; refused where they say none of the three.
    fn of(grounds: &'g Grounds) -> Result<PointAnswer<'g>, String> {
        let text = match grounds {
            Grounds::Shown { .. } => return Ok(PointAnswer::AsAsked),
            Grounds::Cannot(text) => text.trim(),
        };
        if let Some(why) = text.strip_prefix(CHANGED)
            && !why.trim().is_empty()
        {
            return Ok(PointAnswer::Changed);
        }
        let row = text.strip_prefix(IN).and_then(|rest| {
            let row = rest.split([':', ' ']).next()?;
            (!row.is_empty()).then_some(row)
        });
        row.map(PointAnswer::In).ok_or_else(|| {
            format!(
                "a point is answered as asked with `shown`, or with `cannot` that begins `{CHANGED} <what and why>` or \
                 `{IN}<row>: <why>`, not \"{text}\""
            )
        })
    }
}

/// A feature that a row of the task `own` names, as a decision names it: `T-0001/Talk`.
pub(crate) trait Named {
    /// Its name.
    fn named(&self, own: &str) -> String;
}

impl Named for FeatureName {
    fn named(&self, own: &str) -> String {
        format!("{}/{}", self.task(own), self.name)
    }
}

/// A point of the owner that a feature names, by its decision and its number there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct AskedOf {
    /// Its id.
    pub(crate) id: PointId,
    /// The feature, `T-0001/Talk`.
    pub(crate) feature: String,
    /// The part of the owner's words that it answers; empty where nobody named it.
    pub(crate) said: String,
}

/// Its id and the owner's words, or its feature where none were named.
impl fmt::Display for AskedOf {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let AskedOf { id, feature, said } = self;
        match said.as_str() {
            "" => write!(f, "{id} {feature}: no words of the owner named"),
            said => write!(f, "{id}: \"{said}\""),
        }
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The points of `features` that decisions which hold ask for, by the decision's number and then the point's.
    pub(crate) fn asked_of(
        &self,
        features: &BTreeSet<String>,
    ) -> Result<Vec<AskedOf>, CompanyError> {
        if features.is_empty() {
            return Ok(Vec::new());
        }
        let store = self.store.as_ref();
        let ledger = Ledger::of(store)?;
        let moment = Moment::at(store, store.now().utc_day());
        let mut decisions = ledger.newest();
        decisions
            .retain(|decision| !matches!(ledger.hold(decision, &moment), Hold::Over(_)));
        decisions.sort_by_key(|decision| decision.id);
        let points = decisions.iter().flat_map(|decision| decision.points());
        Ok(points
            .map(|point| AskedOf {
                id: point.id,
                feature: point.feature.to_string(),
                said: point.words.unwrap_or_default().to_owned(),
            })
            .filter(|point| features.contains(&point.feature))
            .collect())
    }

    /// The points of the owner that the rows of `pr` build, each with `question`: every feature that a decision which
    /// holds asks for and a row of `pr` names, by the decision's number and then the point's.
    pub(crate) fn points_of(
        &self,
        pr: &PullRequestRef,
        question: &QuestionName,
    ) -> Result<Vec<AskedPoint>, CompanyError> {
        let store = self.store.as_ref();
        let mut features: BTreeSet<String> = BTreeSet::new();
        for task in store.tasks()?.tasks.iter() {
            let rows = task.rows_of(pr);
            if rows.is_empty() {
                continue;
            }
            let plan = store.plan(&task.id)?;
            let built = plan
                .every()
                .iter()
                .filter(|row| rows.iter().any(|one| one == row.id()));
            features.extend(built.flat_map(|row| {
                row.features.iter().map(|feature| feature.named(&task.id))
            }));
        }
        let points = self
            .asked_of(&features)?
            .into_iter()
            .map(|point| AskedPoint {
                set: SetName::points(),
                place: AskedPlace::Point(OwnerPoint {
                    known: AskedLine {
                        id: CallId {
                            file: point.id.to_string(),
                            text: point.feature,
                            nth: 1,
                        },
                        of: CallKind::fixed("point"),
                        line: 0,
                        says: None,
                    },
                    said: point.said,
                }),
                questions: vec![question.clone()],
            });
        Ok(points.collect())
    }

    /// Refused unless `grounds` answer `point` for `pr` of the task `task_id`: as asked, changed, or in a row of that task
    /// that is open and names the point's feature.
    pub(crate) fn answers_point(
        &self,
        task_id: &str,
        point: &OwnerPoint,
        grounds: &Grounds,
    ) -> Result<(), String> {
        let PointAnswer::In(row) = PointAnswer::of(grounds)? else {
            return Ok(());
        };
        let plan = self
            .store
            .as_ref()
            .plan(task_id)
            .map_err(|error| error.to_string())?;
        let open = plan.open_rows();
        let Some(open) = open.iter().find(|one| one.id() == row) else {
            return Err(format!("{row} is no open row of {task_id}"));
        };
        match open
            .features
            .iter()
            .any(|feature| feature.named(task_id) == point.feature())
        {
            true => Ok(()),
            false => Err(format!(
                "{row} does not name {}: a point is left to a row that builds its feature",
                point.feature()
            )),
        }
    }
}

/// Who judges the answers about the points of a request of a task.
pub(crate) trait PointJudge {
    /// The role that judges the answers about points of `pr`, a merge of which needs a review of each of `groups` and of
    /// those its tags ask for: the task's lead, or an architect where the lead wrote a row of `pr`, by the last split of
    /// the plan that names it, or builds `pr`. Where that role has no seat, none.
    fn point_judge(&self, pr: &PullRequestRef, groups: &[Group]) -> Option<&'static str>;
}

impl PointJudge for Task {
    fn point_judge(&self, pr: &PullRequestRef, groups: &[Group]) -> Option<&'static str> {
        let task = self;
        let lead = task.lead(&BTreeSet::new());
        let builds = lead.is_some() && task.prs.get(pr).map(String::as_str) == lead;
        let writer = |row: &String| {
            let split = task.events.iter().rev().find(|event| match &event.body {
                Body::PlanSplit(split) => split.rows.contains(row),
                _ => false,
            });
            split.map(|event| task.member_id(&event.session))
        };
        let wrote =
            lead.is_some() && task.rows_of(pr).iter().any(|row| writer(row) == lead);
        let role = match builds || wrote {
            true => ARCHITECT,
            false => TEAM_LEAD,
        };
        let mut seats = groups.iter().chain(task.tagged_groups(pr));
        let seated = seats.any(|group| group.iter().any(|one| one == role));
        seated.then_some(role)
    }
}
