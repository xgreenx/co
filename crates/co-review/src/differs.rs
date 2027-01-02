//! The differences from the owner's orders that stand on rows: what keeps a request of theirs from its approve, which answers to
//! the owner's points they are, and what whoever took the rows reads of them once their own answer is stored.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
};

use co_core::{
    AnsweredPoint,
    DecisionId,
    DifferenceId,
    Instead,
    NamesChange,
    OneLine as _,
    PointAnswer,
    PointId,
    PointSays,
    Refusal,
    SaidPoint,
    TaskId,
    company::OWNER,
};
use co_ledger::decisions::{
    Difference,
    DifferenceState,
    Ledger,
    OrderWords,
    Reader,
    RowText,
};
use co_store::{
    Comes,
    Mover,
    WordLack,
    difference::DifferenceStates,
    order::Subtask,
    store::ReadStore,
    task::{
        Of,
        Tasks as _,
    },
};

use crate::{
    answers::PointsWait,
    company::{
        Company,
        CompanyError,
    },
};

/// A difference that stands on a row.
#[derive(Clone, Debug)]
struct Standing {
    given: Given,
    /// The first row that it stands on.
    row: Subtask,
}

/// A difference with the points of its order that it is about.
#[derive(Clone, Debug)]
struct Given {
    difference: Difference,
    points: Vec<PointId>,
}

impl Given {
    /// Whether `instead` is what it says in place of `point`.
    fn is_same(&self, point: PointId, instead: &Instead) -> bool {
        self.points.contains(&point)
            && self.difference.instead.proposed.one_line() == instead.proposed.one_line()
    }
}

/// The differences on some rows.
#[derive(Clone, Debug, Default)]
pub(crate) struct Differences {
    /// Whether the company's settings ask for a word on the orders: without that no difference is read, so none was dropped.
    asks: bool,
    standing: Vec<Standing>,
    /// The others from the orders behind these rows, which a word dropped there or which stand on other rows.
    others: Vec<Given>,
    /// How each stands with the owner; none where nobody told.
    told: Option<DifferenceStates>,
    /// The orders behind the rows on which a word was given.
    pub(crate) worded: BTreeSet<DecisionId>,
    /// Those of them whose words say nothing of one of the rows.
    silent: BTreeSet<DecisionId>,
}

impl Differences {
    /// These, with those of other rows.
    fn and(mut self, other: Differences) -> Differences {
        for one in other.standing {
            if !self.has(one.given.difference.id) {
                self.standing.push(one);
            }
        }
        for one in other.others {
            let id = one.difference.id;
            if !self.others.iter().any(|held| held.difference.id == id) {
                self.others.push(one);
            }
        }
        self.asks |= other.asks;
        self.told = self.told.or(other.told);
        self.worded.extend(other.worded);
        self.silent.extend(other.silent);
        self.without_doubles()
    }

    /// These, where none that stands is among the others.
    fn without_doubles(mut self) -> Differences {
        let standing: BTreeSet<DifferenceId> = self
            .standing
            .iter()
            .map(|one| one.given.difference.id)
            .collect();
        self.others
            .retain(|one| !standing.contains(&one.difference.id));
        self
    }

    /// The one that the answer `instead` to `point` is, which the owner is asked about by itself; none where it is another.
    /// Refused for one that stands on the rows no more: its text is not proposed again.
    pub(crate) fn same(
        &self,
        point: PointId,
        instead: &Instead,
    ) -> Result<Option<DifferenceId>, Refusal> {
        let mut standing = self.standing.iter().map(|one| &one.given);
        if let Some(one) = standing.find(|one| one.is_same(point, instead)) {
            return Ok(Some(one.difference.id));
        }
        let mut others = self.others.iter();
        let gone = others.find(|one| one.is_same(point, instead));
        match gone.map(|gone| &gone.difference) {
            Some(gone) => Err(Refusal::new(format!(
                "{point} is proposed as {} says, which does not stand on this row: answer how it is built without that, or have \
                 the lead name it for the row, `co decision word {} --row <task/row> --otherwise d{}`",
                gone.id, gone.id.order, gone.id.number
            ))),
            None => Ok(None),
        }
    }

    /// Whether `id` stands on one of the rows.
    fn has(&self, id: DifferenceId) -> bool {
        self.standing
            .iter()
            .any(|one| one.given.difference.id == id)
    }

    /// Whether `id`, which an answer named once, stands on none of the rows any more.
    pub(crate) fn is_dropped(&self, id: DifferenceId) -> bool {
        self.asks && !self.has(id)
    }

    /// How `id` stands with the owner; none where nobody told.
    fn told(&self, id: DifferenceId) -> Option<DifferenceState> {
        self.told.as_ref().map(|states| states.of(id))
    }

    /// How `id` stands with the owner, where it stands on one of the rows and somebody told.
    pub(crate) fn state(&self, id: DifferenceId) -> Option<DifferenceState> {
        self.told(id).filter(|_| self.has(id))
    }

    /// Those about `point` to which the owner agreed.
    pub(crate) fn agreed(&self, point: PointId) -> Vec<DifferenceId> {
        self.standing
            .iter()
            .filter(|one| one.given.points.contains(&point))
            .map(|one| one.given.difference.id)
            .filter(|id| DifferenceState::goes_ahead(self.told(*id)))
            .collect()
    }

    /// Why a request of the rows is not approved yet, and who moves; none where the owner agreed to each.
    pub(crate) fn waits(&self) -> Option<PointsWait> {
        let standing = self.standing.iter().map(|one| {
            let id = one.given.difference.id;
            (id, self.told(id), &one.row)
        });
        let open = standing
            .filter(|(_, state, _)| !DifferenceState::goes_ahead(*state))
            .map(|(id, state, row)| (WordLack::Difference(id, state), row));
        let open: Vec<(WordLack, &Subtask)> = open.collect();
        if open.is_empty() {
            return None;
        }
        let whys: Vec<String> = open
            .iter()
            .map(|(lack, row)| lack.told(row).to_string())
            .collect();
        Some(PointsWait {
            why: whys.join("; "),
            by: match open.iter().all(|(lack, _)| lack.is_the_owners()) {
                true => Mover::Nobody(Comes::Answer),
                // Only the lead of the rows gives a word on them.
                false => Mover::Lead,
            },
        })
    }
}

/// What a member who answered `changed` before the word was shown answers once more.
#[derive(Clone, Debug)]
pub struct Again {
    /// The point.
    pub(crate) point: PointId,
    /// The differences that stand there.
    pub(crate) stand: Vec<DifferenceId>,
}

impl fmt::Display for Again {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let stand: Vec<String> = self.stand.iter().map(ToString::to_string).collect();
        write!(
            f,
            "{}: {OWNER} is not asked about your `changed` yet, since {OWNER} agreed to {} on that order before. Say once more \
             whether yours is the same",
            self.point,
            stand.join(" and ")
        )
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The differences on `rows` of `task` together, as they stand now.
    pub(crate) fn differences_on<'r>(
        &self,
        task: &TaskId,
        rows: impl IntoIterator<Item = &'r str>,
    ) -> Result<Differences, CompanyError> {
        let rows = self.differences_by_row(task, rows)?;
        Ok(self.together(rows.into_values()))
    }

    /// The differences on each of `rows` of `task`, by the row's id, as they stand now.
    pub(crate) fn differences_by_row<'r>(
        &self,
        task: &TaskId,
        rows: impl IntoIterator<Item = &'r str>,
    ) -> Result<BTreeMap<String, Differences>, CompanyError> {
        let rows = rows.into_iter().map(|row| Subtask {
            task: task.clone(),
            row: row.to_owned(),
        });
        let found = self.differences_of(&rows.collect())?.into_iter();
        Ok(found.map(|(row, on)| (row.row, on)).collect())
    }

    /// The differences on the rows, of whatever task, whose work or design the change `pr` is: a join brings rows of another
    /// task into a request.
    pub(crate) fn differences_at(
        &self,
        pr: &impl NamesChange,
    ) -> Result<Differences, CompanyError> {
        if !self.config.routing.asks_word {
            return Ok(Differences::default());
        }
        let mut rows = BTreeSet::new();
        for task in self.store.as_ref().tasks()?.tasks.iter() {
            let named = task.rows_of(pr, Of::Any);
            if named.is_empty() {
                continue;
            }
            let id: TaskId = task.id.parse().map_err(Refusal::of)?;
            rows.extend(named.iter().map(|row| Subtask {
                task: id.clone(),
                row: row.clone(),
            }));
        }
        Ok(self.together(self.differences_of(&rows)?.into_values()))
    }

    fn together(&self, rows: impl Iterator<Item = Differences>) -> Differences {
        let none = Differences {
            asks: self.config.routing.asks_word,
            ..Differences::default()
        };
        rows.fold(none, Differences::and)
    }

    /// The differences on each of `rows`, as they stand now. The log is read once, and the daemon is asked once, only where
    /// there is one.
    fn differences_of(
        &self,
        rows: &BTreeSet<Subtask>,
    ) -> Result<BTreeMap<Subtask, Differences>, CompanyError> {
        let asks = self.config.routing.asks_word;
        let mut found = BTreeMap::new();
        if rows.is_empty() || !asks {
            return Ok(found);
        }
        let store = self.store.as_ref();
        let words = OrderWords::read(asks, store, store.now())?;
        let given = |difference: &Difference| Given {
            difference: difference.clone(),
            points: words.points_about(difference),
        };
        let tasks: BTreeSet<&TaskId> = rows.iter().map(|row| &row.task).collect();
        let tasks: Vec<TaskId> = tasks.into_iter().cloned().collect();
        for task in &tasks {
            let plan = store.plan(task.as_str())?;
            let texts = plan.every().iter().map(|row| RowText::of(task, row));
            for row in texts.filter(|text| rows.contains(&text.row)) {
                let standing = words.standing(&row).into_iter();
                let standing = standing.map(|difference| Standing {
                    given: given(difference),
                    row: row.row.clone(),
                });
                let on = Differences {
                    asks,
                    standing: standing.collect(),
                    others: words.given_behind(&row).map(given).collect(),
                    told: None,
                    worded: words.worded(&row).into_iter().collect(),
                    silent: words.silent_on(&row).into_iter().collect(),
                };
                found.insert(row.row, on.without_doubles());
            }
        }
        let is_asked = |on: &Differences| {
            !on.standing.is_empty()
                || on.others.iter().any(|one| one.difference.not_built)
        };
        if found.values().any(is_asked) {
            let told = self.questions.of(&tasks)?;
            for on in found.values_mut() {
                on.told = told.differences().cloned();
            }
        }
        Ok(found)
    }

    /// Why this session approves `pr` of `task_id` not yet, for what its rows build otherwise than the owner said. Its author's own
    /// review lets nothing in, so that waits for nobody.
    pub(crate) fn keeps_approve(
        &self,
        task_id: &str,
        pr: &impl NamesChange,
    ) -> Result<Option<PointsWait>, CompanyError> {
        let task = self.store.as_ref().load(task_id)?;
        match task.self_reviewer(pr) == Some(task.member_id(&self.session.id)) {
            true => Ok(None),
            false => Ok(self.differences_at(pr)?.waits()),
        }
    }

    /// What was said of `rows` of `task` on each order behind them, as this member may read it: for whoever answered the
    /// points of those rows by themselves already. Empty where nobody gave a word.
    pub fn word_told<'r>(
        &self,
        task: &TaskId,
        rows: impl IntoIterator<Item = &'r str>,
    ) -> Result<String, CompanyError> {
        let on = self.differences_on(task, rows)?;
        if on.worded.is_empty() {
            return Ok(String::new());
        }
        let store = self.store.as_ref();
        let closed = self.build.closed_tasks().map_err(Refusal::of)?;
        let reader = Reader::member(store, &self.session, closed);
        let ledger = Ledger::of(store)?;
        let told = |one: &Difference| {
            let state = on.told(one.id).map_or_else(
                || format!("how it stands with {OWNER} is not known"),
                |state| state.to_string(),
            );
            format!(
                "\n- {}. {state}",
                ledger.difference_for(one, store, &reader)
            )
        };
        let lines = on.worded.iter().map(|order| {
            let standing = on.standing.iter().map(|one| &one.given.difference);
            let differs: String = standing
                .filter(|one| one.id.order == *order)
                .map(told)
                .collect();
            let others = on.others.iter().map(|one| &one.difference);
            let not_built: String = others
                .filter(|one| one.id.order == *order && one.not_built)
                .map(told)
                .collect();
            let says = match differs.is_empty() {
                false => format!(":{differs}"),
                true if on.silent.contains(order) => {
                    ": it says nothing of this row.".to_owned()
                }
                true => ": nothing will be otherwise.".to_owned(),
            };
            let without = match not_built.is_empty() {
                true => String::new(),
                false => format!("\nNo row builds these of it:{not_built}"),
            };
            format!("The word on {order}, given beside yours{says}{without}\n")
        });
        Ok(lines.collect())
    }

    /// The answers `said` for the row of `task` that `words` name, where `agreed d1` is the difference of that number in its
    /// own words. Refused where that one does not stand on the row, is not about the point, or is not for this member to read.
    pub fn answers_named(
        &self,
        task: &TaskId,
        words: &[&str],
        said: &[SaidPoint],
    ) -> Result<Vec<AnsweredPoint>, CompanyError> {
        let plan = self.store.as_ref().plan(task.as_str())?;
        let on =
            self.differences_on(task, plan.named(words).iter().map(|row| row.id()))?;
        let names_one = |said: &SaidPoint| matches!(said.says, PointSays::Agreed(_));
        let hidden = match said.iter().any(names_one) {
            true => self.hidden(&on)?,
            false => BTreeSet::new(),
        };
        let answers = said.iter().map(|SaidPoint { point, says }| {
            let answer = match says {
                PointSays::Answer(answer) => answer.clone(),
                PointSays::Agreed(number) => {
                    let id = DifferenceId {
                        order: point.decision,
                        number: *number,
                    };
                    let mut standing = on.standing.iter().map(|one| &one.given);
                    let one =
                        standing.find(|one| one.difference.id == id).ok_or_else(|| {
                            Refusal::new(format!("{id} does not stand on this row"))
                        })?;
                    if !one.points.contains(point) {
                        return Err(Refusal::new(format!(
                            "{id} is not about {point}: say how that one is built, `{point}=changed: <what>; why: <why>`"
                        ))
                        .into());
                    }
                    if hidden.contains(&id) {
                        return Err(Refusal::new(format!(
                            "{id} stays with those who may read the words that it is from: answer in your own, \
                             `{point}=changed: <what>; why: <why>`"
                        ))
                        .into());
                    }
                    PointAnswer::Changed(one.difference.instead.clone())
                }
            };
            Ok(AnsweredPoint {
                point: *point,
                answer,
            })
        });
        answers.collect()
    }
    /// Those that stand in `on` and that this member may not read.
    fn hidden(&self, on: &Differences) -> Result<BTreeSet<DifferenceId>, CompanyError> {
        let store = self.store.as_ref();
        let closed = self.build.closed_tasks().map_err(Refusal::of)?;
        let reader = Reader::member(store, &self.session, closed);
        let standing = on.standing.iter().map(|one| one.given.difference.id);
        Ok(Ledger::of(store)?.hidden_from(standing, store, &reader))
    }
}
