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
    DecisionId,
    Elsewhere,
    PointAnswer,
    PointAnswered,
    PointId,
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
    raised::{
        Answer,
        TaskQuestions,
    },
    spec::SERVES_NONE,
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
        StillAsks,
    },
    beside::{
        Area,
        Near,
    },
    company::{
        Company,
        CompanyError,
        NotOne as _,
    },
    differs::{
        Again,
        Differences,
    },
    sets::QuestionSets,
};

/// How a design answers the points of the owner.
const DESIGN_SAYS: &str = "The design answers each on a line of its own: `P-0001.1=as asked`, \
                          `P-0001.1=changed: <what>; why: <why>`, or `P-0001.1=in <row>: <why>` where another row builds it.";

/// How many features of the rows near a silent one are named.
const NAMED: usize = 5;

/// What the question to whoever takes rows of a task is read from.
#[derive(Default, PartialEq, Eq)]
pub(crate) struct Built {
    /// The task's id.
    task: String,
    /// The features that the rows name, each with its task.
    features: BTreeSet<String>,
    /// The ids of the rows that leave open which features they serve.
    silent: BTreeSet<String>,
    /// The merged design behind each of the rows, by the row's id.
    designed: BTreeMap<String, RowsDesigned>,
    /// The questions to the owner behind the answers that stand for the rows.
    asked: BTreeSet<QuestionId>,
    /// The ids of the rows.
    rows: BTreeSet<String>,
}

impl Built {
    /// That of `rows` of `task`.
    pub(crate) fn of<'r>(task: &Task, rows: impl Iterator<Item = &'r Row>) -> Built {
        let mut built = Built {
            task: task.id.clone(),
            ..Built::default()
        };
        for row in rows {
            built.rows.insert(row.id().to_owned());
            let features = row.features.iter();
            built
                .features
                .extend(features.map(|feature| feature.qualified(&task.id)));
            if row.names_no_feature {
                built.silent.insert(row.id().to_owned());
            }
            if let Some(design) = task.design_behind(row.id()) {
                built.designed.insert(row.id().to_owned(), design.clone());
            }
            let said = task.points.get(row.id()).into_iter().flatten();
            built.asked.extend(said.filter_map(|(_, said)| said.asked));
        }
        built
    }

    /// Whether each row says that it serves no feature, so nothing is asked.
    pub(crate) fn is_empty(&self) -> bool {
        self.features.is_empty() && self.silent.is_empty()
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
    /// What the owner said no to: the point it is about is open again.
    refused: BTreeMap<QuestionId, NoYes>,
    /// The differences from his orders that stand on each row, by the row's id.
    differences: BTreeMap<String, Differences>,
}

/// An answer of the owner that is not a yes to what a member proposed.
#[derive(Clone)]
struct NoYes {
    /// The question.
    asked: QuestionId,
    /// His words; none where none were kept.
    words: Option<String>,
}

impl NoYes {
    /// That to `asked` in `told`; none while it is open, where he said yes, and where it was taken back.
    fn of(asked: QuestionId, told: &TaskQuestions) -> Option<NoYes> {
        let answer = told.answer(&asked)?;
        let refused = !answer.says(Answer::YES) && *answer != Answer::TakenBack;
        refused.then(|| NoYes {
            asked,
            words: answer.words().map(str::to_owned),
        })
    }
}

impl fmt::Display for NoYes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "The owner did not say yes to {}", self.asked)?;
        match &self.words {
            Some(words) => write!(f, ": \"{words}\""),
            None => Ok(()),
        }
    }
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
}

impl fmt::Display for RowPoints {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return Ok(());
        }
        write!(f, "**What he asked for, point by point.** {DESIGN_SAYS}")?;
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

/// A point that a row builds and that has no answer, or one that the owner refused.
pub struct OpenPoint {
    /// The row's id.
    row: String,
    /// The point.
    id: PointId,
    /// It with the owner's words.
    said: String,
    /// His answer to the change that was proposed; none where none was refused.
    refused: Option<NoYes>,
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
    /// The orders behind open points on which a word was given, which is shown once they are answered.
    worded: BTreeSet<DecisionId>,
}

impl PointsTaken {
    /// Those of rows that build no point which is asked about. Refused where the answers `given` are about one.
    pub(crate) fn unasked(given: &[AnsweredPoint]) -> Result<PointsTaken, Refusal> {
        match given.first() {
            Some(one) => Err(PointsTaken::stray(one)),
            None => Ok(PointsTaken::default()),
        }
    }

    /// The answers; refused with the question and each point that has none.
    pub(crate) fn all(self) -> Result<Vec<PointAnswered>, Refusal> {
        if self.open.is_empty() {
            return Ok(self.answered);
        }
        // Two rows may build one point: its answer is for both.
        let ids: BTreeSet<PointId> = self.open.iter().map(OpenPoint::id).collect();
        let ids: Vec<String> = ids.iter().map(PointId::to_string).collect();
        let flags: String = ids
            .iter()
            .map(|id| format!(" --point \"{id}=<answer>\""))
            .collect();
        Err(Refusal::new(format!(
            "the row begins once {} has an answer.\n{self}\nRun it again with{flags}",
            ids.join(", ")
        )))
    }

    /// Why `one` answers nothing.
    fn stray(one: &AnsweredPoint) -> Refusal {
        Refusal::new(format!(
            "no row that you take builds {}: leave out its `--point`.",
            one.point
        ))
    }
}

/// The question, and each point without an answer.
impl fmt::Display for PointsTaken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)?;
        for point in &self.open {
            write!(f, "\n- {point}")?;
        }
        if !self.worded.is_empty() {
            let orders: Vec<String> =
                self.worded.iter().map(DecisionId::to_string).collect();
            write!(
                f,
                "\nA word on {} was given; it comes after your answer.",
                orders.join(", ")
            )?;
        }
        f.write_str(
            "\nThe answer to each: `as asked`, `changed: <what>; why: <why>`, or `in <row>: <why>` where another open row \
             builds it.",
        )
    }
}

impl fmt::Display for OpenPoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (row {})", self.said, self.row)?;
        match &self.refused {
            Some(refused) => write!(f, ". {refused}"),
            None => Ok(()),
        }
    }
}

impl OpenPoint {
    /// The point's id.
    pub(crate) fn id(&self) -> PointId {
        self.id
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Whether whoever takes a row is asked about the points of the owner that it builds.
    pub fn asks_before_code(&self) -> bool {
        QuestionSets::before_code(self.build).is_some()
    }
}

impl Company<'_> {
    /// What a take of the rows of `built` asks before their code; none where the settings ask nothing or no row names a
    /// point. Refused for a row that leaves open which features it serves: nobody knows which points it builds.
    pub(crate) fn before_code(
        &self,
        built: &Built,
    ) -> Result<Option<BeforeCode>, CompanyError> {
        let Some(text) = QuestionSets::before_code(self.build) else {
            return Ok(None);
        };
        if !built.silent.is_empty() {
            return Err(self.silent(built)?.into());
        }
        let points = RowPoints::of_features(self.store.as_ref(), &built.features)?;
        if points.0.is_empty() {
            return Ok(None);
        }
        let task: TaskId = built.task.parse().map_err(Refusal::of)?;
        let mut differences = BTreeMap::new();
        for row in &built.rows {
            let on = self.differences_on(&task, [row.as_str()])?;
            differences.insert(row.clone(), on);
        }
        let mut designed = BTreeMap::new();
        for (row, design) in &built.designed {
            let mut said = self.points_designed(&built.task, design)?;
            let stands = |id| {
                differences
                    .get(row)
                    .is_some_and(|on: &Differences| on.has(id))
            };
            said.retain(|_, said| said.difference.is_none_or(stands));
            designed.insert(row.clone(), said.into_keys().collect());
        }
        let refused = match built.asked.is_empty() {
            true => BTreeMap::new(),
            false => {
                let told = self.told_in(&built.task)?;
                let asked = built.asked.iter();
                asked
                    .filter_map(|asked| Some((*asked, NoYes::of(*asked, &told)?)))
                    .collect()
            }
        };
        Ok(Some(BeforeCode {
            text,
            points,
            designed,
            refused,
            differences,
        }))
    }

    /// Why nobody takes the silent rows of `built` yet: who names their features, and those of the rows near them.
    fn silent(&self, built: &Built) -> Result<Refusal, CompanyError> {
        let store = self.store.as_ref();
        let (task, plan) = (store.load(&built.task)?, store.plan(&built.task)?);
        let gone = self.gone()?;
        let lead = task.lead(&gone).map_or("the team lead", |lead| {
            task.names.get(lead).map_or(lead, String::as_str)
        });
        let rows = plan.rows();
        let areas: Vec<Area> = rows
            .iter()
            .filter(|row| built.silent.contains(row.id()))
            .map(|row| Area::of(row, &task.repos))
            .collect();
        let near = rows.iter().filter(|row| {
            let area = Area::of(row, &task.repos);
            areas.iter().any(|one| one.near(&area) == Near::File)
        });
        let near: BTreeSet<String> = near
            .flat_map(|row| row.features.iter().map(ToString::to_string))
            .collect();
        let may_be = match near.is_empty() {
            true => String::new(),
            false => format!(
                " Rows of the same files name {}.",
                near.into_iter().take(NAMED).collect::<Vec<_>>().join(", ")
            ),
        };
        let silent: Vec<&str> = built.silent.iter().map(String::as_str).collect();
        Ok(Refusal::new(format!(
            "{} of {} names no feature, so nobody knows what the owner asked of it. Ask {lead} to write into its cell \
             `feature` the one that it builds, or `{SERVES_NONE}` where it builds nothing of the owner's.{may_be}",
            silent.join(", "),
            built.task
        )))
    }
}

impl BeforeCode {
    /// What the take of `rows` of `task` with the answers `given` leaves open and what it answers. Refused where an answer
    /// is about a point that none of `rows` builds, leaves one to a row of `plan` that does not build it or that leaves it
    /// back, changes one in words that no question can put to the owner, or proposes again what he refused.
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
            let none = Differences::default();
            let on = self.differences.get(row.id()).unwrap_or(&none);
            for point in self
                .points
                .0
                .iter()
                .filter(|point| point.built_by(row, &task.id))
            {
                let answer = given.iter().rfind(|one| one.point == point.id);
                let said = before.and_then(|said| said.get(&point.id));
                let refused = said.and_then(|said| self.refused.get(&said.asked?));
                // It was a difference that a word dropped since, so how the row builds the point is open again.
                let is_dropped = said
                    .and_then(|said| said.difference)
                    .is_some_and(|difference| !on.has(difference));
                match answer {
                    Some(answered) => {
                        let mut difference = None;
                        match &answered.answer {
                            PointAnswer::Asked => {}
                            PointAnswer::Changed(instead) => {
                                difference = on.same(point.id, instead)?;
                            }
                            PointAnswer::In(_) => {}
                        }
                        match &answered.answer {
                            PointAnswer::Asked => {}
                            PointAnswer::Changed(_) if difference.is_some() => {}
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
                        let proposed = answered.answer.proposed();
                        let same = said
                            .filter(|said| said.answered.answer.proposed() == proposed);
                        if let (Some(_), Some(refused), None) =
                            (same, refused, difference)
                        {
                            return Err(Refusal::new(format!(
                                "{} is proposed as before. {refused}. Answer how it is built after that.",
                                point.id
                            )));
                        }
                        taken.answered.push(PointAnswered {
                            row: row.id().to_owned(),
                            answered: answered.clone(),
                            // The same proposal again stays with the question it was put by.
                            asked: same
                                .and_then(|said| said.asked)
                                .filter(|_| difference.is_none()),
                            difference,
                        });
                    }
                    None if refused.is_none()
                        && !is_dropped
                        && (said.is_some()
                            || designed.is_some_and(|said| said.contains(&point.id))) => {
                    }
                    None => {
                        let order = point.id.decision;
                        taken.worded.extend(on.worded.get(&order));
                        taken.open.push(OpenPoint {
                            row: row.id().to_owned(),
                            id: point.id,
                            said: point.said.clone(),
                            refused: refused.cloned(),
                        });
                    }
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
        if let Some(difference) = self.said.difference {
            return write!(f, ". It is {difference}");
        }
        match (&self.said.asked, &self.words) {
            (Some(asked), Some(words)) => {
                write!(f, ". The owner answered {asked}: \"{words}\"")
            }
            (Some(asked), None) => write!(f, ". {asked} asks the owner"),
            (None, _) => Ok(()),
        }
    }
}

/// A row whose points were answered anew.
pub struct PointsSaid {
    /// The row's id.
    pub row: String,
    /// The questions that still ask the owner about an answer that no longer stands.
    pub left: Vec<StillAsks>,
    /// The points of the row that are open still.
    pub open: Vec<OpenPoint>,
}

/// The questions to take back, and the points to answer.
impl fmt::Display for PointsSaid {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for asked in &self.left {
            writeln!(f, "{asked}")?;
        }
        for point in &self.open {
            writeln!(f, "Not answered yet: {point}")?;
        }
        Ok(())
    }
}

/// What the answers to the points of a row led to.
pub struct PointsPut {
    /// The row's id.
    pub row: String,
    /// The points that would be built otherwise than the owner said, each with the question that asks him now.
    pub asked: Vec<PointAnswered>,
    /// The points that were answered before the word on their order was shown, and that are answered once more.
    pub again: Vec<Again>,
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
        for again in &self.again {
            writeln!(
                f,
                "{again}: `co point <task> {row} \"{point}=agreed d{number}\"`, or the same call with your `changed`, which then \
                 goes to the owner.",
                row = self.row,
                point = again.point,
                number = again.stand.first().map_or(1, |id| id.number),
            )?;
        }
        match self.asked.is_empty() {
            true if !self.again.is_empty() => {
                writeln!(
                    f,
                    "Row {} rests until then: build nothing of it before.",
                    self.row
                )
            }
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
    /// behind it.
    pub fn agreed(
        &self,
        task: &Task,
        row: &str,
    ) -> Result<Vec<PointAgreed>, CompanyError> {
        let mut said = BTreeMap::new();
        if let Some(design) = task.design_behind(row) {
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
    /// stand. Refused where one is about a point that the row does not build, leaves it to a row that does not, or
    /// proposes again what the owner refused.
    pub fn answer_points(
        &mut self,
        task: &TaskId,
        words: &[&str],
        given: &[AnsweredPoint],
    ) -> Result<PointsSaid, CompanyError> {
        for one in given {
            self.clean(&one.answer.to_string())?;
        }
        let roster = self.staff()?;
        let member = self.standing(&roster)?;
        let (row, before, open) = self.write_with_questions(|co, write, asked| {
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
            Ok((row.id().to_owned(), before, taken.open))
        })?;
        let left = self.of_these(task, before, |answer| answer.is_none())?;
        let left = left.into_iter().map(StillAsks).collect();
        Ok(PointsSaid { row, left, open })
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
    /// was not asked about, or whose question was taken back, and keeps each question with its answer. A difference from his
    /// order asks him by itself. Unless the member has `read` the word on the order, a point on which he agreed to a
    /// difference is answered once more first.
    pub fn put_points(
        &mut self,
        task: &TaskId,
        row: &str,
        owner: &dyn AsksOwner,
        read: bool,
    ) -> Result<PointsPut, CompanyError> {
        let store = self.store;
        let known = store.load(task.as_str())?;
        let mut put = PointsPut {
            row: row.to_owned(),
            asked: Vec::new(),
            again: Vec::new(),
        };
        let on = self.differences_on(task, [row])?;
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
            if said.difference.is_some()
                || said.asked.is_some_and(|asked| !taken_back.contains(&asked))
            {
                continue;
            }
            let stand = on.agreed(*point);
            if !read && !stand.is_empty() {
                put.again.push(Again {
                    point: *point,
                    stand,
                });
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
