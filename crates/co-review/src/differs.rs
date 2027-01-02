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
    DifferenceStand,
    Ledger,
    OrderWords,
    Reader,
    RowWork,
};
use co_store::{
    Comes,
    Mover,
    WordLack,
    order::Subtask,
    raised::TaskQuestions,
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
    /// The row that it stands on.
    row: Subtask,
    /// How it stands there; none where nobody told how it stands with the owner.
    stand: Option<DifferenceStand>,
}

/// A difference with the points of its order that it is about.
#[derive(Clone, Debug)]
struct Given {
    difference: Difference,
    points: Vec<PointId>,
}

impl Standing {
    fn goes_ahead(&self) -> bool {
        self.stand.is_some_and(DifferenceStand::goes_ahead)
    }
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
    /// What the separate reader found on the rows and has no answer yet, each with its row.
    findings: Vec<(WordLack, Subtask)>,
    /// The others from the orders behind these rows, which a word dropped there or which stand on other rows.
    others: Vec<Given>,
    /// How each wish without work stands, for these rows too; none where nobody told how it stands with the owner.
    wishes: BTreeMap<DifferenceId, Option<DifferenceStand>>,
    /// The orders behind the rows on which a word was given.
    pub(crate) worded: BTreeSet<DecisionId>,
    /// Those of them whose words say nothing of one of the rows.
    silent: BTreeSet<DecisionId>,
}

impl Differences {
    /// These, with those of other rows.
    fn and(mut self, other: Differences) -> Differences {
        for one in other.standing {
            let id = one.given.difference.id;
            let is_same =
                |held: &Standing| held.given.difference.id == id && held.row == one.row;
            if !self.standing.iter().any(is_same) {
                self.standing.push(one);
            }
        }
        for one in other.others {
            let id = one.difference.id;
            if !self.others.iter().any(|held| held.difference.id == id) {
                self.others.push(one);
            }
        }
        for one in other.findings {
            if !self.findings.contains(&one) {
                self.findings.push(one);
            }
        }
        self.asks |= other.asks;
        self.wishes.extend(other.wishes);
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

    /// How `id` stands on the rows, where it stands on one and somebody told: as on the first where it does not go ahead, since a
    /// request of them all waits for that one.
    pub(crate) fn stand(&self, id: DifferenceId) -> Option<DifferenceStand> {
        let on = || {
            let standing = self.standing.iter();
            standing.filter(move |one| one.given.difference.id == id)
        };
        let waiting = on().find(|one| !one.goes_ahead());
        waiting.or_else(|| on().next())?.stand
    }

    /// Those about `point` that go ahead on each of the rows.
    pub(crate) fn agreed(&self, point: PointId) -> Vec<DifferenceId> {
        let about = self.standing.iter();
        let about = about.filter(|one| one.given.points.contains(&point));
        let ids: BTreeSet<DifferenceId> =
            about.map(|one| one.given.difference.id).collect();
        let goes_ahead =
            |id: &DifferenceId| self.stand(*id).is_some_and(DifferenceStand::goes_ahead);
        ids.into_iter().filter(goes_ahead).collect()
    }

    /// Why a request of the rows is not approved yet, and who moves; none where each goes ahead and each finding has its answer.
    pub(crate) fn waits(&self) -> Option<PointsWait> {
        let standing = self.standing.iter().filter(|one| !one.goes_ahead());
        let open = standing.map(|one| {
            let id = one.given.difference.id;
            (WordLack::Difference(id, one.stand), &one.row)
        });
        let found = self.findings.iter().map(|(lack, row)| (lack.clone(), row));
        let open: Vec<(WordLack, &Subtask)> = open.chain(found).collect();
        if open.is_empty() {
            return None;
        }
        let whys: Vec<String> = open
            .iter()
            .map(|(lack, row)| lack.told(row).to_string())
            .collect();
        Some(PointsWait {
            why: whys.join("; "),
            by: match open.iter().all(|(lack, _)| {
                lack.is_asked() || matches!(lack, WordLack::Unseconded(_))
            }) {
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
            "{}: {OWNER} is not asked about your `changed` yet, since {} on that order goes ahead already. Say once more \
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
        let words = OrderWords::read(asks, self.build, store, store.now())?;
        let plans = rows.iter().map(|row| &row.task).collect::<BTreeSet<_>>();
        let plans = plans.into_iter().map(|task| {
            Ok((task, store.load(task.as_str())?, store.plan(task.as_str())?))
        });
        let plans: Vec<_> = plans.collect::<Result<_, CompanyError>>()?;
        let works = plans.iter().flat_map(|(id, task, plan)| {
            let all = plan.every().iter();
            all.map(|row| RowWork::of(id, task, row))
        });
        let works: Vec<RowWork> =
            works.filter(|work| rows.contains(&work.text.row)).collect();
        let is_asked = |work: &RowWork| {
            !words.standing(&work.text).is_empty()
                || words.given_behind(&work.text).any(|one| one.not_built)
        };
        let told = match works.iter().any(is_asked) {
            true => {
                let tasks: Vec<TaskId> =
                    plans.iter().map(|(id, ..)| (*id).clone()).collect();
                self.questions.of(&tasks)?
            }
            false => TaskQuestions::default(),
        };
        let states = told.differences();
        let given = |difference: &Difference| Given {
            difference: difference.clone(),
            points: words.points_about(difference),
        };
        for work in works {
            let standing = words.standing(&work.text).into_iter();
            let standing = standing.map(|difference| Standing {
                given: given(difference),
                row: work.text.row.clone(),
                stand: words.stand(difference, &work, states),
            });
            let wishes = words.given_behind(&work.text).filter(|one| one.not_built);
            let on = Differences {
                asks,
                standing: standing.collect(),
                findings: words
                    .unanswered(&work.text)
                    .into_iter()
                    .map(|lack| (lack, work.text.row.clone()))
                    .collect(),
                others: words.given_behind(&work.text).map(given).collect(),
                wishes: wishes
                    .map(|one| (one.id, words.stand(one, &work, states)))
                    .collect(),
                worded: words.worded(&work.text).into_iter().collect(),
                silent: words.silent_on(&work.text).into_iter().collect(),
            };
            found.insert(work.text.row, on.without_doubles());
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
        if !self.config.routing.asks_word {
            return Ok(String::new());
        }
        let names: Vec<&str> = rows.into_iter().collect();
        let on = self.differences_on(task, names.iter().copied())?;
        let store = self.store.as_ref();
        let closed = self.build.closed_tasks().map_err(Refusal::of)?;
        let reader = Reader::member(store, &self.session, closed);
        let ledger = Ledger::of(store)?;
        let read = ledger.readings(|read| {
            let row = &read.row.row;
            row.task == *task && names.contains(&row.row.as_str())
        });
        let found = read.into_iter();
        let found: String = found
            .map(|read| ledger.reading_for(read, store, &reader))
            .collect();
        let told = |one: &Difference, stand: Option<DifferenceStand>| {
            let stand = stand.map_or_else(
                || format!("how it stands with {OWNER} is not known"),
                |stand| stand.to_string(),
            );
            format!(
                "\n- {}. {stand}",
                ledger.difference_for(one, store, &reader)
            )
        };
        let lines = on.worded.iter().map(|order| {
            let mut shown = BTreeSet::new();
            let standing = on.standing.iter().map(|one| &one.given.difference);
            let differs: String = standing
                .filter(|one| one.id.order == *order && shown.insert(one.id))
                .map(|one| told(one, on.stand(one.id)))
                .collect();
            let wishes = on.others.iter().map(|one| &one.difference);
            let wishes = wishes.filter(|one| one.id.order == *order && one.not_built);
            let wishes = |by_older: bool| -> String {
                let wishes = wishes.clone().filter(|one| one.by.is_some() == by_older);
                let stand = |one: &Difference| on.wishes.get(&one.id).copied().flatten();
                wishes.map(|one| told(one, stand(one))).collect()
            };
            let (not_built, settled) = (wishes(false), wishes(true));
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
            let older = match settled.is_empty() {
                true => String::new(),
                false => {
                    format!("\nOlder words are said to answer these of it:{settled}")
                }
            };
            format!("The word on {order}, given beside yours{says}{without}{older}\n")
        });
        Ok(lines.chain([found]).collect())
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
