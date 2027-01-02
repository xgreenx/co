//! The differences from the owner's orders that stand on rows: what keeps a request of theirs from its approve, which answers to
//! the owner's points they are, and what whoever took the rows reads of them once their own answer is stored.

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
    DifferenceId,
    Instead,
    OneLine as _,
    PointAnswer,
    PointId,
    PointSays,
    PullRequestRef,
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
    Does,
    Mover,
    WordLack,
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
    difference: Difference,
    /// The first row that it stands on.
    row: Subtask,
    /// How it stands with the owner; none where nobody told.
    state: Option<DifferenceState>,
}

/// The differences on some rows.
#[derive(Clone, Debug, Default)]
pub(crate) struct Differences {
    standing: Vec<Standing>,
    /// The others from the orders behind these rows, which a word dropped there or which stand on other rows.
    others: Vec<Difference>,
    /// The orders behind the rows on which a word was given.
    pub(crate) worded: BTreeSet<DecisionId>,
}

impl Differences {
    /// These, with those of other rows.
    fn and(mut self, other: Differences) -> Differences {
        for one in other.standing {
            if !self.has(one.difference.id) {
                self.standing.push(one);
            }
        }
        self.others.extend(other.others);
        self.worded.extend(other.worded);
        self.without_doubles()
    }

    /// These, where none that stands is among the others.
    fn without_doubles(mut self) -> Differences {
        let standing: BTreeSet<DifferenceId> =
            self.standing.iter().map(|one| one.difference.id).collect();
        self.others.retain(|one| !standing.contains(&one.id));
        self
    }

    /// Whether `instead` is what `difference` says in place of the order that `point` is of.
    fn is_same(difference: &Difference, point: PointId, instead: &Instead) -> bool {
        difference.id.order == point.decision
            && difference.instead.proposed.one_line() == instead.proposed.one_line()
    }

    /// The one that the answer `instead` to `point` is, which the owner is asked about by itself; none where it is another.
    /// Refused for one that stands on the rows no more: its text is not proposed again.
    pub(crate) fn same(
        &self,
        point: PointId,
        instead: &Instead,
    ) -> Result<Option<DifferenceId>, Refusal> {
        let is_same = |one: &Difference| Differences::is_same(one, point, instead);
        let standing = self.standing.iter().map(|one| &one.difference);
        if let Some(one) = standing.clone().find(|one| is_same(one)) {
            return Ok(Some(one.id));
        }
        match self.others.iter().find(|one| is_same(one)) {
            Some(gone) => Err(Refusal::new(format!(
                "{point} is proposed as {} says, which does not stand on this row: answer how it is built without that, or have \
                 the lead name it for the row, `co decision word {} --row <task/row> --otherwise d{}`",
                gone.id, gone.id.order, gone.id.number
            ))),
            None => Ok(None),
        }
    }

    /// Whether `id` stands on one of the rows.
    pub(crate) fn has(&self, id: DifferenceId) -> bool {
        self.standing.iter().any(|one| one.difference.id == id)
    }

    /// How `id` stands with the owner, where it stands on one of the rows.
    pub(crate) fn state(&self, id: DifferenceId) -> Option<Option<DifferenceState>> {
        let mut standing = self.standing.iter();
        standing
            .find(|one| one.difference.id == id)
            .map(|one| one.state)
    }

    /// Those from the order of `point` to which the owner agreed.
    pub(crate) fn agreed(&self, point: PointId) -> Vec<DifferenceId> {
        self.standing
            .iter()
            .filter(|one| one.difference.id.order == point.decision)
            .filter(|one| DifferenceState::goes_ahead(one.state))
            .map(|one| one.difference.id)
            .collect()
    }

    /// Why a request of the rows is not approved yet, and who moves; none where the owner agreed to each.
    pub(crate) fn waits(&self) -> Option<PointsWait> {
        let open = self
            .standing
            .iter()
            .filter(|one| !DifferenceState::goes_ahead(one.state))
            .map(|one| (WordLack::Difference(one.difference.id, one.state), &one.row));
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
                false => Mover::Author(Does::Clear),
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
        Ok(rows
            .into_values()
            .fold(Differences::default(), Differences::and))
    }

    /// The differences on each of `rows` of `task`, by the row's id, as they stand now. The daemon is asked once, and only where
    /// there is one.
    pub(crate) fn differences_by_row<'r>(
        &self,
        task: &TaskId,
        rows: impl IntoIterator<Item = &'r str>,
    ) -> Result<BTreeMap<String, Differences>, CompanyError> {
        let store = self.store.as_ref();
        let words = OrderWords::read(self.config.routing.asks_word, store, store.now())?;
        let plan = store.plan(task.as_str())?;
        let rows: BTreeSet<&str> = rows.into_iter().collect();
        let named = plan.every().iter().filter(|row| rows.contains(row.id()));
        let on_row = |row: RowText| {
            let standing = words.standing(&row).into_iter();
            let standing = standing.map(|difference| Standing {
                difference: difference.clone(),
                row: row.row.clone(),
                state: None,
            });
            let on = Differences {
                standing: standing.collect(),
                others: words.given_behind(&row).cloned().collect(),
                worded: words.worded(&row).into_iter().collect(),
            };
            (row.row.row, on.without_doubles())
        };
        let mut found: BTreeMap<String, Differences> =
            named.map(|row| on_row(RowText::of(task, row))).collect();
        if found.values().any(|on| !on.standing.is_empty()) {
            let told = self.questions.of(slice::from_ref(task))?;
            for one in found.values_mut().flat_map(|on| &mut on.standing) {
                one.state = told
                    .differences()
                    .map(|states| states.of(one.difference.id));
            }
        }
        Ok(found)
    }

    /// The differences on the rows whose work or design the request `pr` of `task_id` is.
    pub(crate) fn differences_at(
        &self,
        task_id: &str,
        pr: &PullRequestRef,
    ) -> Result<Differences, CompanyError> {
        let task = self.store.as_ref().load(task_id)?;
        let id: TaskId = task_id.parse().map_err(Refusal::of)?;
        self.differences_on(&id, task.rows_of(pr, Of::Any).iter().map(String::as_str))
    }

    /// Why this session approves `pr` of `task_id` not yet, for what its rows build otherwise than the owner said. Its author's own
    /// review lets nothing in, so that waits for nobody.
    pub(crate) fn keeps_approve(
        &self,
        task_id: &str,
        pr: &PullRequestRef,
    ) -> Result<Option<PointsWait>, CompanyError> {
        let task = self.store.as_ref().load(task_id)?;
        match task.self_reviewer(pr) == Some(task.member_id(&self.session.id)) {
            true => Ok(None),
            false => Ok(self.differences_at(task_id, pr)?.waits()),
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
        let lines = on.worded.iter().map(|order| {
            let differs = on
                .standing
                .iter()
                .filter(|one| one.difference.id.order == *order)
                .map(|one| {
                    let state = one.state.map_or_else(
                        || format!("how it stands with {OWNER} is not known"),
                        |state| state.to_string(),
                    );
                    let said = ledger.difference_for(&one.difference, store, &reader);
                    format!("\n- {said}. {state}")
                });
            let differs: String = differs.collect();
            match differs.is_empty() {
                true => format!("The word on {order}, given beside yours: nothing will be otherwise.\n"),
                false => format!("The word on {order}, given beside yours:{differs}\n"),
            }
        });
        Ok(lines.collect())
    }

    /// The answers `said` for the row of `task` that `words` name, where `agreed d1` is the difference of that number in its
    /// own words. Refused where that one does not stand on the row.
    pub fn answers_named(
        &self,
        task: &TaskId,
        words: &[&str],
        said: &[SaidPoint],
    ) -> Result<Vec<AnsweredPoint>, CompanyError> {
        let plan = self.store.as_ref().plan(task.as_str())?;
        let on =
            self.differences_on(task, plan.named(words).iter().map(|row| row.id()))?;
        let answers = said.iter().map(|SaidPoint { point, says }| {
            let answer = match says {
                PointSays::Answer(answer) => answer.clone(),
                PointSays::Agreed(number) => {
                    let id = DifferenceId {
                        order: point.decision,
                        number: *number,
                    };
                    let mut standing = on.standing.iter().map(|one| &one.difference);
                    let difference =
                        standing.find(|one| one.id == id).ok_or_else(|| {
                            Refusal::new(format!("{id} does not stand on this row"))
                        })?;
                    PointAnswer::Changed(difference.instead.clone())
                }
            };
            Ok(AnsweredPoint {
                point: *point,
                answer,
            })
        });
        answers.collect()
    }
}
