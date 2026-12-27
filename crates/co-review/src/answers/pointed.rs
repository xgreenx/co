//! The points of the owner that a change builds: each feature of a decision that holds, named by a row of the change, is
//! put to its author with the owner's words. The author answers whether it is built as asked, with where; changed, with
//! what and why; or left to another open row that names it. One reviewer judges those answers: the task's lead, or an
//! architect where the lead wrote a row of the change or builds it.

use std::{
    cell::OnceCell,
    collections::BTreeSet,
    fmt,
    sync::Arc,
};

use co_core::{
    ARCHITECT,
    Body,
    Elsewhere,
    Group,
    PointAnswer,
    PointId,
    PointIdError,
    PullRequestRef,
    Refusal,
    TEAM_LEAD,
};
use co_ledger::decisions::{
    Ledger,
    Moment,
};
use co_store::{
    Plan,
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
    Given,
    GivenGrounds,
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

/// A point of the owner, as an author is asked about it.
#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct OwnerPoint {
    /// The point as its file and its feature as its text, by which a later head knows it. An earlier version reads these
    /// fields as a line's.
    #[serde(flatten)]
    known: AskedLine,
    /// The part of the owner's words that it answers, as he wrote them, or all his words of the decision.
    said: String,
    /// Where `said` is all his words of the decision, since nobody named the part of this point: how many features the
    /// decision asks for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    all: Option<usize>,
}

impl OwnerPoint {
    /// What it is known by at a later head.
    pub(crate) fn id(&self) -> &CallId {
        &self.known.id
    }

    /// Its number, `P-0001.2`.
    pub(crate) fn number(&self) -> Result<PointId, Refusal> {
        let number: Result<PointId, PointIdError> = self.known.id.file.parse();
        Ok(number?)
    }

    /// Its feature, `T-0001/Talk`.
    pub(crate) fn feature(&self) -> &str {
        &self.known.id.text
    }
}

impl fmt::Display for OwnerPoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let CallId { file, text, .. } = &self.known.id;
        let said = &self.said;
        match self.all {
            None => write!(f, "{file} {text}: \"{said}\""),
            Some(1) => write!(
                f,
                "{file} {text}, all the owner's words of the decision: \"{said}\""
            ),
            Some(among) => write!(
                f,
                "{file} {text}, one of {among} features, under all the owner's words of the decision, since nobody \
                 named its part: \"{said}\""
            ),
        }
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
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
            if !rows.is_empty() {
                features.extend(store.plan(&task.id)?.features_of(&task.id, rows));
            }
        }
        if features.is_empty() {
            return Ok(Vec::new());
        }
        let ledger = Ledger::of(store)?;
        let moment = Moment::at(store, store.now().utc_day());
        let points = ledger
            .points_for(&features, &moment)
            .into_iter()
            .map(|point| AskedPoint {
                set: SetName::points(),
                place: AskedPlace::Point(OwnerPoint {
                    known: AskedLine {
                        id: CallId {
                            file: point.id.to_string(),
                            text: point.feature.to_string(),
                            nth: 1,
                        },
                        of: CallKind::fixed("point"),
                        line: 0,
                        says: None,
                    },
                    said: point.words.unwrap_or(point.whole).to_owned(),
                    all: point.words.is_none().then_some(point.among),
                }),
                questions: vec![question.clone()],
            });
        Ok(points.collect())
    }

    /// What `grounds` say of the owner's point at `place`, which `given` names in a request of the task of `plan`; none
    /// where `place` is no point.
    pub(crate) fn point_of(
        &self,
        plan: &TaskPlan<'_>,
        place: Option<&AskedPlace>,
        given: &Given,
        grounds: &GivenGrounds,
    ) -> Result<Option<PointAnswer>, CompanyError> {
        let Some(AskedPlace::Point(point)) = place else {
            return Ok(None);
        };
        let refused = |why: &str| Refusal::new(format!("{given}: {why}"));
        let answer = grounds
            .point()
            .ok_or_else(|| refused("a point is answered with shown, changed or in"))?;
        let read = match plan.read.get() {
            Some(read) => read,
            None => {
                let read = self.store.as_ref().plan(plan.task_id)?;
                plan.read.get_or_init(|| read)
            }
        };
        point
            .answered(&answer, plan.task_id, read)
            .map_err(|why| refused(&why))?;
        Ok(Some(answer))
    }
}

/// The plan of a task, read once for all the answers of one call.
pub(crate) struct TaskPlan<'t> {
    task_id: &'t str,
    read: OnceCell<Arc<Plan>>,
}

impl<'t> TaskPlan<'t> {
    /// That of the task `task_id`, not read yet.
    pub(crate) fn of(task_id: &'t str) -> TaskPlan<'t> {
        TaskPlan {
            task_id,
            read: OnceCell::new(),
        }
    }
}

impl OwnerPoint {
    /// Refused unless `answer` fits it in `plan`, the plan of the task `task_id`: where it leaves the point to another row,
    /// that row is open there and names the point's feature.
    fn answered(
        &self,
        answer: &PointAnswer,
        task_id: &str,
        plan: &Plan,
    ) -> Result<(), String> {
        let PointAnswer::In(Elsewhere { row, .. }) = answer else {
            return Ok(());
        };
        let open = plan.open_rows();
        let Some(open) = open.iter().find(|one| one.id() == row.as_str()) else {
            return Err(format!("{row} is no open row of {task_id}"));
        };
        let feature = self.feature();
        match open
            .features
            .iter()
            .any(|named| named.qualified(task_id) == feature)
        {
            true => Ok(()),
            false => Err(format!(
                "{row} does not name {feature}: a point is left to a row that builds its feature"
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
