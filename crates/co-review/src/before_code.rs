//! What whoever takes a row is asked before its code: whether each point of the owner that the row builds is built as he
//! asked. The answer stands in the task's log under the row, and the newest one holds.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    slice,
};

use co_core::{
    AnsweredPoint,
    Elsewhere,
    PointAnswer,
    PointAnswered,
    PointId,
    PullRequestRef,
    QuestionId,
    Refusal,
    RowsDesigned,
    TaskId,
};
use co_ledger::decisions::{
    Ledger,
    Moment,
    Point,
};
use co_messages::question::Change;
use co_store::{
    Plan,
    Row,
    raised::Answer,
    stamp::UtcDay as _,
    store::ReadStore,
    task::{
        Task,
        Tasks as _,
    },
};

use crate::{
    answers::{
        AsksOwner,
        OwnerPoint,
    },
    company::{
        Company,
        CompanyError,
        NotOne as _,
    },
    sets::Questions,
};

/// How a draft of a design answers the points of the owner.
const DRAFT_SAYS: &str = "It answers each on a line of its own, which does not count towards its length: `P-0001.1=as asked`, \
                          `P-0001.1=changed: <what>; why: <why>`, or `P-0001.1=in <row>: <why>` where another row builds it.";

/// What the question to whoever takes rows of a task is read from.
#[derive(Default, PartialEq, Eq)]
pub(crate) struct Built {
    /// The task's id.
    task: String,
    /// The features that the rows name, each with its task.
    features: BTreeSet<String>,
    /// The merged design that each of the rows came from, by the row's id.
    designed: BTreeMap<String, RowsDesigned>,
}

impl Built {
    /// That of `rows` of `task`.
    pub(crate) fn of<'r>(task: &Task, rows: impl Iterator<Item = &'r Row>) -> Built {
        let mut built = Built {
            task: task.id.clone(),
            ..Built::default()
        };
        for row in rows {
            let features = row.features.iter();
            built
                .features
                .extend(features.map(|feature| feature.qualified(&task.id)));
            if let Some(design) = task.designed.get(row.id()) {
                built.designed.insert(row.id().to_owned(), design.clone());
            }
        }
        built
    }

    /// Whether the rows name no feature, so no point is asked about.
    pub(crate) fn is_empty(&self) -> bool {
        self.features.is_empty()
    }
}

/// The question to whoever takes a row, and the points it may be about.
pub(crate) struct BeforeCode {
    /// The question.
    text: String,
    /// The points that the rows name.
    points: RowPoints,
    /// The points that the merged design of a row answered, by the row's id: nobody is asked twice.
    designed: BTreeMap<String, BTreeSet<PointId>>,
}

/// The points of the owner that rows of a task build. It shows as what whoever drafts their design reads; as nothing where
/// there are none.
#[derive(Default)]
pub struct RowPoints(Vec<AskedOf>);

impl RowPoints {
    /// Those that `rows` of `plan`, the plan of the task `own`, name.
    pub(crate) fn of(
        store: &ReadStore,
        own: &str,
        plan: &Plan,
        rows: &[String],
    ) -> Result<RowPoints, CompanyError> {
        RowPoints::of_features(store, &plan.features_of(own, rows))
    }

    /// Those that `features`, each with its task, are asked for by.
    fn of_features(
        store: &ReadStore,
        features: &BTreeSet<String>,
    ) -> Result<RowPoints, CompanyError> {
        if features.is_empty() {
            return Ok(RowPoints::default());
        }
        let ledger = Ledger::of(store)?;
        let moment = Moment::at(store, store.now().utc_day());
        let points = ledger.points_for(features, &moment);
        Ok(RowPoints(points.into_iter().map(AskedOf::from).collect()))
    }

    /// Those that the design in `pr` is about.
    pub fn of_design(
        store: &ReadStore,
        pr: &PullRequestRef,
    ) -> Result<RowPoints, CompanyError> {
        let mut all = RowPoints::default();
        for task in store.tasks()?.tasks.iter() {
            let rows = task.rows_of(pr);
            if !rows.is_empty() {
                let plan = store.plan(&task.id)?;
                all.0.extend(RowPoints::of(store, &task.id, &plan, rows)?.0);
            }
        }
        Ok(all)
    }

    /// Refused, with those that are open, unless a line of `draft` answers each.
    pub fn answered_in(&self, draft: &str) -> Result<(), Refusal> {
        let answered: BTreeSet<PointId> = draft
            .lines()
            .filter_map(AnsweredPoint::of_line)
            .map(|said| said.point)
            .collect();
        let open = self.0.iter().filter(|one| !answered.contains(&one.id));
        let open: String = open.map(|one| format!("\n- {}", one.said)).collect();
        match open.is_empty() {
            true => Ok(()),
            false => Err(Refusal::new(format!(
                "the draft does not say how it builds each point of the owner. {DRAFT_SAYS}{open}"
            ))),
        }
    }
}

impl fmt::Display for RowPoints {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return Ok(());
        }
        write!(f, "**What he asked for, point by point.** {DRAFT_SAYS}")?;
        for point in &self.0 {
            write!(f, "\n- {}", point.said)?;
        }
        Ok(())
    }
}

/// A point of the owner that a feature names.
struct AskedOf {
    /// Its id.
    id: PointId,
    /// The feature, `T-0001/Talk`.
    feature: String,
    /// It with the owner's words.
    said: String,
    /// The owner's words on it, all those of its decision where nobody named its part.
    words: String,
}

impl From<Point<'_>> for AskedOf {
    fn from(point: Point<'_>) -> AskedOf {
        AskedOf {
            id: point.id,
            feature: point.feature.to_string(),
            said: OwnerPoint::from(point).to_string(),
            words: point.words.unwrap_or(point.whole).to_owned(),
        }
    }
}

/// A point that a row builds and nobody answered for it.
pub(crate) struct OpenPoint {
    /// The row's id.
    row: String,
    /// The point.
    id: PointId,
    /// It with the owner's words.
    said: String,
}

/// What the points of the rows a member takes come to.
#[derive(Default)]
pub(crate) struct PointsTaken {
    /// The question.
    pub(crate) text: String,
    /// Those without an answer.
    pub(crate) open: Vec<OpenPoint>,
    /// The answers given with the take.
    pub(crate) answered: Vec<PointAnswered>,
}

impl PointsTaken {
    /// Those of rows that build no point which is asked about. Refused where the answers `given` are about one.
    pub(crate) fn unasked(given: &[AnsweredPoint]) -> Result<PointsTaken, Refusal> {
        match given.first() {
            Some(one) => Err(PointsTaken::stray(one)),
            None => Ok(PointsTaken::default()),
        }
    }

    /// Why `one` answers nothing.
    fn stray(one: &AnsweredPoint) -> Refusal {
        Refusal::new(format!(
            "no row that you take builds {}: leave out its `--point`.",
            one.point
        ))
    }
}

impl fmt::Display for OpenPoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (row {})", self.said, self.row)
    }
}

impl OpenPoint {
    /// The point's id.
    pub(crate) fn id(&self) -> PointId {
        self.id
    }
}

impl Company<'_> {
    /// What a take of the rows of `built` asks before their code; none where the settings ask nothing or no row names a
    /// point.
    pub(crate) fn before_code(
        &self,
        built: &Built,
    ) -> Result<Option<BeforeCode>, CompanyError> {
        let (questions, _) = Questions::of_approve(self.build)?;
        let Some(text) = questions.as_ref().and_then(Questions::before_code) else {
            return Ok(None);
        };
        let points = RowPoints::of_features(self.store.as_ref(), &built.features)?;
        if points.0.is_empty() {
            return Ok(None);
        }
        let mut designed = BTreeMap::new();
        for (row, design) in &built.designed {
            let said = self.points_designed(&built.task, design)?;
            designed.insert(row.clone(), said.into_keys().collect());
        }
        Ok(Some(BeforeCode {
            text: text.to_owned(),
            points,
            designed,
        }))
    }
}

impl BeforeCode {
    /// What the take of `rows` of `task` with the answers `given` leaves open and what it answers. Refused where an answer
    /// is about a point that none of `rows` builds, leaves one to a row of `plan` that does not build it or that leaves it
    /// back, or changes one in words that no question can put to the owner.
    pub(crate) fn of_take<'r>(
        &self,
        task: &Task,
        plan: &Plan,
        rows: impl Iterator<Item = &'r Row>,
        given: &[AnsweredPoint],
    ) -> Result<PointsTaken, Refusal> {
        let mut taken = PointsTaken {
            text: self.text.clone(),
            ..PointsTaken::default()
        };
        for row in rows {
            let before = task.points.get(row.id());
            let designed = self.designed.get(row.id());
            for point in self
                .points
                .0
                .iter()
                .filter(|point| point.built_by(row, &task.id))
            {
                let answer = given.iter().rfind(|one| one.point == point.id);
                match answer {
                    Some(answered) => {
                        match &answered.answer {
                            PointAnswer::Asked => {}
                            PointAnswer::Changed(instead) => {
                                let change = Change::before_code(
                                    &task.id,
                                    row.id(),
                                    point.id,
                                    instead,
                                )?;
                                change.check(&point.words)?;
                            }
                            PointAnswer::In(Elsewhere { row: other, .. }) => {
                                point.may_go_to(other, row, task, plan)?;
                            }
                        }
                        taken.answered.push(PointAnswered {
                            row: row.id().to_owned(),
                            answered: answered.clone(),
                            // The same proposal again stays with the question it was put by.
                            asked: before
                                .and_then(|said| said.get(&point.id))
                                .filter(|said| {
                                    said.answered.answer.proposed()
                                        == answered.answer.proposed()
                                })
                                .and_then(|said| said.asked),
                        });
                    }
                    None if before.is_some_and(|said| said.contains_key(&point.id))
                        || designed.is_some_and(|said| said.contains(&point.id)) => {}
                    None => taken.open.push(OpenPoint {
                        row: row.id().to_owned(),
                        id: point.id,
                        said: point.said.clone(),
                    }),
                }
            }
        }
        let stray = given.iter().find(|one| {
            !taken
                .answered
                .iter()
                .any(|kept| kept.answered.point == one.point)
        });
        match stray {
            Some(one) => Err(PointsTaken::stray(one)),
            None => Ok(taken),
        }
    }
}

impl AskedOf {
    /// Refused unless `row` of `task` may leave it to its row `other`: one of `plan` that builds it and does not leave it
    /// back, itself or by way of others.
    fn may_go_to(
        &self,
        other: &str,
        row: &Row,
        task: &Task,
        plan: &Plan,
    ) -> Result<(), Refusal> {
        let point = self.id;
        if other == row.id() {
            return Err(Refusal::new(format!(
                "{point} is left to {other} by {other} itself: answer whether it is built as asked."
            )));
        }
        plan.left_to(&task.id, other, &self.feature)
            .map_err(|why| Refusal::new(format!("{point}: {why}.")))?;
        let mut seen = BTreeSet::new();
        let mut at = other;
        while seen.insert(at) {
            let said = task.points.get(at).and_then(|said| said.get(&point));
            let Some(PointAnswer::In(Elsewhere { row: next, .. })) =
                said.map(|said| &said.answered.answer)
            else {
                return Ok(());
            };
            if next == row.id() {
                return Err(Refusal::new(format!(
                    "{point} is left to {} by {at}: one of them builds it, so answer whether it is built as asked.",
                    row.id()
                )));
            }
            at = next;
        }
        Ok(())
    }

    /// Whether `row` of the task `own` builds it.
    fn built_by(&self, row: &Row, own: &str) -> bool {
        row.features
            .iter()
            .any(|feature| feature.qualified(own) == self.feature)
    }
}

/// What stands for a point of the owner before its code: the answer, and his own words where he was asked.
pub struct PointAgreed {
    /// The answer.
    pub said: PointAnswered,
    /// What he answered to its question; none where he was not asked or has not answered.
    words: Option<String>,
}

impl PointAgreed {
    /// `said`, about which nobody asked the owner.
    fn unasked(said: PointAnswered) -> PointAgreed {
        PointAgreed { said, words: None }
    }
}

impl fmt::Display for PointAgreed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let AnsweredPoint { point, answer } = &self.said.answered;
        write!(f, "{point}, {answer}")?;
        match (&self.said.asked, &self.words) {
            (Some(asked), Some(words)) => {
                write!(f, ". The owner answered {asked}: \"{words}\"")
            }
            (Some(asked), None) => write!(f, ". {asked} asks the owner"),
            (None, _) => Ok(()),
        }
    }
}

/// What the answers to the points of a row led to.
pub struct PointsPut {
    /// The row's id.
    pub row: String,
    /// The points that would be built otherwise than the owner said, each with the question that asks him now.
    pub asked: Vec<PointAnswered>,
}

/// Each question with what it proposes, and that the row rests.
impl fmt::Display for PointsPut {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for said in &self.asked {
            let AnsweredPoint { point, answer } = &said.answered;
            let asked = said
                .asked
                .map(|asked| format!("{asked} asks the owner about "));
            writeln!(f, "{}{point}, {answer}", asked.unwrap_or_default())?;
        }
        match self.asked.is_empty() {
            true => Ok(()),
            false => writeln!(
                f,
                "Row {} rests until he answers: build nothing of it before.",
                self.row
            ),
        }
    }
}

impl Company<'_> {
    /// What the author of `design` answered to each point of the owner, in the task `task_id`.
    fn points_designed(
        &self,
        task_id: &str,
        design: &RowsDesigned,
    ) -> Result<BTreeMap<PointId, PointAnswered>, CompanyError> {
        self.points_said(task_id, &design.url, &design.of)
    }

    /// What stands for each point of the owner that `row` of `task` builds: the row's own answer, else that of the design
    /// it came from.
    pub fn agreed(
        &self,
        task: &Task,
        row: &str,
    ) -> Result<Vec<PointAgreed>, CompanyError> {
        let mut said = BTreeMap::new();
        if let Some(design) = task.designed.get(row) {
            let store: &ReadStore = self.store.as_ref();
            let plan = store.plan(&task.id)?;
            let builds = RowPoints::of(store, &task.id, &plan, &[row.to_owned()])?;
            said = self.points_designed(&task.id, design)?;
            said.retain(|point, _| builds.0.iter().any(|one| one.id == *point));
        }
        said.extend(task.points.get(row).cloned().unwrap_or_default());
        if said.values().all(|one| one.asked.is_none()) {
            return Ok(said.into_values().map(PointAgreed::unasked).collect());
        }
        let id: Result<TaskId, _> = task.id.parse();
        let id = id.map_err(|_| Refusal::new(format!("{} is no task", task.id)))?;
        let told = self.questions.of(slice::from_ref(&id))?;
        let agreed = said.into_values().map(|said| {
            let answer = said.asked.as_ref().and_then(|asked| told.answer(asked));
            let words = answer.and_then(Answer::words).map(str::to_owned);
            PointAgreed { said, words }
        });
        Ok(agreed.collect())
    }

    /// Keeps the answers `given` for the row of `task` that `words` name, which this member has, in place of those that
    /// stand. Refused where one is about a point that the row does not build, or leaves it to a row that does not.
    /// Answers the row with the questions that still ask the owner about an answer that no longer stands.
    pub fn answer_points(
        &mut self,
        task: &TaskId,
        words: &[&str],
        given: &[AnsweredPoint],
    ) -> Result<(String, Vec<QuestionId>), CompanyError> {
        for one in given {
            self.clean(&one.answer.to_string())?;
        }
        let roster = self.staff()?;
        let member = self.standing(&roster)?;
        let (row, before) = self.write_with_questions(|co, write, asked| {
            let plan = write.plan(task.as_str())?;
            let named = plan.named(words);
            let [row] = &named[..] else {
                return Err(task.not_one(words, &named).into());
            };
            let known = write.load(task.as_str())?;
            let session = co.known(&known, &roster);
            let id = known.member_of(&session).unwrap_or(&session.id);
            let name = known.names.get(id).unwrap_or(&member.name);
            if row.taker() != Some(name.as_str()) {
                return Err(Refusal::new(format!(
                    "{task} row {} is not yours: whoever took it answers its points.",
                    row.id()
                ))
                .into());
            }
            let taken = match asked.before_code(Built::of(&known, [row].into_iter()))? {
                Some(asked) => asked.of_take(&known, &plan, [row].into_iter(), given)?,
                None => PointsTaken::unasked(given)?,
            };
            let mut before = Vec::new();
            for said in taken.answered {
                let last = known.points.get(row.id());
                let last = last.and_then(|last| last.get(&said.answered.point));
                before.extend(
                    last.filter(|last| last.asked != said.asked)
                        .and_then(|last| last.asked),
                );
                co.append(write, task.as_str(), said.into(), None)?;
            }
            Ok((row.id().to_owned(), before))
        })?;
        let open = self.of_these(task, before, |answer| answer.is_none())?;
        Ok((row, open))
    }

    /// Those of the questions `asked` about `task` whose answer `is` so.
    fn of_these(
        &self,
        task: &TaskId,
        mut asked: Vec<QuestionId>,
        is: impl Fn(Option<&Answer>) -> bool,
    ) -> Result<Vec<QuestionId>, CompanyError> {
        if !asked.is_empty() {
            let told = self.questions.of(slice::from_ref(task))?;
            asked.retain(|one| is(told.answer(one)));
        }
        Ok(asked)
    }

    /// Asks the owner by `owner` about each point that `row` of `task` would build otherwise than he said and that he
    /// was not asked about, or whose question was taken back, and keeps each question with its answer.
    pub fn put_points(
        &mut self,
        task: &TaskId,
        row: &str,
        owner: &dyn AsksOwner,
    ) -> Result<PointsPut, CompanyError> {
        let store = self.store;
        let known = store.load(task.as_str())?;
        let mut put = PointsPut {
            row: row.to_owned(),
            asked: Vec::new(),
        };
        let points = known.points.get(row).into_iter().flat_map(BTreeMap::values);
        let asked: Vec<QuestionId> =
            points.clone().filter_map(|said| said.asked).collect();
        let taken_back =
            self.of_these(task, asked, |answer| answer == Some(&Answer::TakenBack))?;
        for said in points {
            let AnsweredPoint { point, answer } = &said.answered;
            let PointAnswer::Changed(instead) = answer else {
                continue;
            };
            if said.asked.is_some_and(|asked| !taken_back.contains(&asked)) {
                continue;
            }
            // The daemon asks him, and it may write: the store is not held meanwhile. Killed here, the same call finds
            // the question that is open and keeps its number.
            let change = Change::before_code(task.as_str(), row, *point, instead);
            let asked = owner.change(&change.map_err(Refusal::from)?)?;
            let said = PointAnswered {
                asked: Some(asked),
                ..said.clone()
            };
            store.write(|write| {
                self.append(write, task.as_str(), said.clone().into(), None)
            })?;
            put.asked.push(said);
        }
        Ok(put)
    }
}
