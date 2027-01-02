//! What the rows of the plans lack of the word on the owner's orders: worked out from the log at each look, never stored.

use std::{
    borrow::Borrow,
    cell::RefCell,
    collections::{
        BTreeMap,
        BTreeSet,
    },
};

use co_core::{
    Build,
    DecisionId,
    DifferenceId,
    PointId,
    Refusal,
    TaskId,
};
use co_store::{
    OrderWord,
    Plan,
    WordLack,
    difference::{
        DifferenceStand,
        DifferenceStates,
    },
    stamp::UtcDay as _,
    task::Tasks,
};
use jiff::Timestamp;

use super::{
    Compared,
    Decision,
    Difference,
    Hold,
    Ledger,
    Moment,
    ReadRule,
    RowText,
    RowWork,
    Scales,
};
use crate::{
    log::LogError,
    projects::Projects,
};

/// An order that owes a word and has a sentence without a place.
#[derive(Clone, Debug)]
pub struct OpenOrder<'o> {
    /// The order.
    pub order: &'o Decision,
    /// The numbers of the sentences that somebody has to give a place.
    pub sentences: Vec<usize>,
    /// The differences that get their sentences a place once a second person confirms the older decision behind each.
    pub unconfirmed: Vec<DifferenceId>,
}

/// The word on the orders of a ledger, at a moment.
pub struct OrderWords<'t, L, T: Tasks + ?Sized> {
    ledger: L,
    moment: Moment<'t, T>,
    projects: Projects,
    /// Which rows the separate reader holds against their orders.
    rule: ReadRule,
    /// What each order that was asked about lacks of places for its sentences.
    open: RefCell<BTreeMap<DecisionId, Vec<WordLack>>>,
}

impl<'t, T: Tasks + ?Sized> OrderWords<'t, Ledger, T> {
    /// That of the orders which the log of `tasks` holds, at `now`; of none where the company's settings ask for no word, as
    /// `asks_word` says: nothing rests then, and the log is not read. Without a list of projects in `build` that reads, an older
    /// decision for a project settles nothing.
    pub fn read(
        asks_word: bool,
        build: &Build,
        tasks: &'t T,
        now: Timestamp,
    ) -> Result<OrderWords<'t, Ledger, T>, LogError> {
        if !asks_word {
            let (ledger, projects) = (Ledger::default(), Projects::default());
            return Ok(OrderWords::of(ledger, projects, tasks, now));
        }
        let projects = OrderWords::<Ledger, T>::projects(build);
        let words = OrderWords::of(Ledger::of(tasks)?, projects, tasks, now);
        Ok(words.with_reader(build))
    }

    /// The projects of `build`; none where the list does not read.
    pub fn projects(build: &Build) -> Projects {
        let projects = Projects::if_there(build).inspect_err(
            |error| tracing::warn!(%error, "the projects do not read: no decision for one settles a difference"),
        );
        projects.ok().flatten().unwrap_or_default()
    }
}

impl<'t, L: Borrow<Ledger>, T: Tasks + ?Sized> OrderWords<'t, L, T> {
    /// That of the orders of `ledger`, by `tasks` at `now`, `projects` naming the project of each repository.
    pub fn of(
        ledger: L,
        projects: Projects,
        tasks: &'t T,
        now: Timestamp,
    ) -> OrderWords<'t, L, T> {
        OrderWords {
            ledger,
            projects,
            rule: ReadRule::default(),
            moment: Moment::at(tasks, now.utc_day()),
            open: RefCell::default(),
        }
    }

    /// It with the separate reader that the settings in `build` ask for. Where they do not read, no further row is read, and what was
    /// found stays.
    pub fn with_reader(self, build: &Build) -> OrderWords<'t, L, T> {
        let rule = ReadRule::of(build).inspect_err(
            |error| tracing::warn!(%error, "the reader's settings do not read: no further row is held against the owner's words"),
        );
        OrderWords {
            rule: rule.unwrap_or_else(|_| ReadRule::broken()),
            ..self
        }
    }

    /// The orders in place that can keep a row from its work: each that owes a word, and each that somebody gave a
    /// difference from.
    fn holding(&self) -> Vec<&Decision> {
        let ledger = self.ledger.borrow();
        let differs: BTreeSet<DecisionId> = ledger
            .given
            .iter()
            .filter(|given| !given.otherwise.is_empty())
            .map(|given| given.order)
            .collect();
        ledger
            .current()
            .filter(|order| order.owes_word || differs.contains(&order.id))
            .filter(|order| !matches!(ledger.hold(order, &self.moment), Hold::Over(_)))
            .collect()
    }

    /// Whether an order in place can keep a row from its work.
    pub fn holds_rows(&self) -> bool {
        !self.holding().is_empty()
    }

    /// Whether the separate reader can have a row to read: the settings ask for one, and an order can keep a row from its work.
    pub fn reads_rows(&self) -> bool {
        self.rule.is_on() && self.holds_rows()
    }

    fn scales(&self) -> Scales<'_, 't, T> {
        Scales {
            ledger: self.ledger.borrow(),
            moment: &self.moment,
            projects: &self.projects,
        }
    }

    /// How `difference` stands on `row`, `states` being what the owner answered; none where nobody told that.
    pub fn stand(
        &self,
        difference: &Difference,
        row: &RowWork,
        states: Option<&DifferenceStates>,
    ) -> Option<DifferenceStand> {
        let told = states?.of(difference.id);
        let rows = std::slice::from_ref(row);
        Some(self.scales().stand(difference, rows, told))
    }

    /// What `order` lacks of places for its sentences, one that a further decision takes included: each that an older decision
    /// does not settle yet by its difference. Words that do not read have none.
    fn open(&self, order: &Decision, states: &DifferenceStates) -> Vec<WordLack> {
        if let Some(open) = self.open.borrow().get(&order.id) {
            return open.clone();
        }
        let open = match self.sentences(order, states) {
            Ok((numbers, unsettled)) => {
                let bare = numbers.len() > unsettled.len();
                let bare = bare.then_some(WordLack::Place(order.id));
                let unsettled = unsettled
                    .into_iter()
                    .map(|(_, id, stand)| WordLack::Sentence(id, stand));
                bare.into_iter().chain(unsettled).collect()
            }
            Err(error) => {
                tracing::warn!(order = %order.id, %error, "the words of an order do not read: its rows rest");
                vec![WordLack::Place(order.id)]
            }
        };
        self.open.borrow_mut().insert(order.id, open.clone());
        open
    }

    /// The numbers of the sentences of `order` without a place, and those of them that an older decision does not settle yet, each
    /// with its difference.
    #[expect(clippy::type_complexity, reason = "both lists are read here alone")]
    fn sentences(
        &self,
        order: &Decision,
        states: &DifferenceStates,
    ) -> Result<(Vec<usize>, Vec<(usize, DifferenceId, DifferenceStand)>), Refusal> {
        let ledger = self.ledger.borrow();
        let typed = ledger.typed(order, self.moment.tasks())?;
        let stands = |id: DifferenceId| {
            let told = states.of(id);
            let scales = self.scales();
            ledger
                .difference(id)
                .map_or(DifferenceStand::Asked(told), |one| {
                    scales.stand(one, &[], told)
                })
        };
        let open = ledger.open_sentences(order, &typed, &[], stands);
        let mut numbers: Vec<usize> = open.iter().map(|one| one.number).collect();
        numbers.dedup();
        let unsettled = open.iter().filter_map(|one| {
            let id = one.unsettled?;
            Some((one.number, id, stands(id)))
        });
        let mut unsettled: Vec<_> = unsettled.collect();
        unsettled.dedup();
        Ok((numbers, unsettled))
    }

    /// Each order that owes a word and has a sentence without a place.
    pub fn open_orders(&self, states: &DifferenceStates) -> Vec<OpenOrder<'_>> {
        let owing = self.holding().into_iter().filter(|order| order.owes_word);
        let open = owing.filter_map(|order| {
            let (mut sentences, mut waiting) = self
                .sentences(order, states)
                .inspect_err(|error| tracing::warn!(order = %order.id, %error, "the words of an order do not read"))
                .unwrap_or_default();
            waiting.retain(|(_, _, stand)| *stand == DifferenceStand::Unconfirmed);
            sentences.retain(|number| waiting.iter().all(|(one, _, _)| one != number));
            let unconfirmed: Vec<_> = waiting.into_iter().map(|(_, id, _)| id).collect();
            let is_open = !sentences.is_empty() || !unconfirmed.is_empty();
            is_open.then_some(OpenOrder {
                order,
                sentences,
                unconfirmed,
            })
        });
        open.collect()
    }

    /// The differences that stand on `row`, of any order in place behind it.
    pub fn standing(&self, row: &RowText) -> Vec<&Difference> {
        let ledger = self.ledger.borrow();
        let behind = self
            .holding()
            .into_iter()
            .filter(|order| order.is_behind(row));
        behind
            .flat_map(|order| ledger.standing_on(order.id, row))
            .collect()
    }

    /// The orders in place behind `row` on which somebody gave a word.
    pub fn worded(&self, row: &RowText) -> Vec<DecisionId> {
        let ledger = self.ledger.borrow();
        let behind = ledger.behind(row, &self.moment).into_iter();
        behind
            .filter(|order| ledger.words_on(order.id).next().is_some())
            .map(|order| order.id)
            .collect()
    }

    /// Those of [`OrderWords::worded`] whose words say nothing of `row` by its name.
    pub fn silent_on(&self, row: &RowText) -> Vec<DecisionId> {
        let ledger = self.ledger.borrow();
        let mut orders = self.worded(row);
        orders.retain(|order| {
            let mut named = ledger.words_on(*order).flat_map(|given| &given.rows);
            !named.any(|given| given.row == row.row)
        });
        orders
    }

    /// The points of its order that `difference` is about.
    pub fn points_about(&self, difference: &Difference) -> Vec<PointId> {
        self.ledger.borrow().points_about(difference)
    }

    /// Every difference that was given from an order in place behind `row`, also one that does not stand on it, but a wish whose
    /// sentence has another place by now.
    pub fn given_behind(&self, row: &RowText) -> impl Iterator<Item = &Difference> {
        let ledger = self.ledger.borrow();
        let behind = ledger.behind(row, &self.moment).into_iter();
        let given = behind.flat_map(|order| ledger.differences(order.id));
        given.filter(|one| !ledger.is_replaced(one))
    }

    /// What the separate reader found on `row` against `order` and has no answer yet; none where nobody read the row as its text is
    /// now.
    fn found(&self, order: DecisionId, row: &RowText) -> Option<Vec<WordLack>> {
        let read = self.ledger.borrow().reading(order, row)?;
        Some(self.left_of(read, row))
    }

    /// What was found on `row` at its last reading against `order`, whatever its text was then, and has no answer yet. A change of the
    /// text answers nothing of it while the row is in work.
    fn found_before(&self, order: DecisionId, row: &RowText) -> Vec<WordLack> {
        let last = self.ledger.borrow().last_reading(order, &row.row);
        last.map_or_else(Vec::new, |read| self.left_of(read, row))
    }

    fn left_of(&self, read: &Compared, row: &RowText) -> Vec<WordLack> {
        let findings = read.findings.iter().filter(|_| self.rule.keeps_findings());
        findings
            .filter_map(|one| self.ledger.borrow().lack_of(one, row))
            .collect()
    }

    /// What the separate reader found on `row`, which is in work, against the orders in place behind it and has no answer yet.
    pub fn unanswered(&self, row: &RowText) -> Vec<WordLack> {
        let behind = self.holding().into_iter();
        let behind = behind.filter(|order| order.owes_word && order.is_behind(row));
        behind
            .flat_map(|order| {
                let found = self.found(order.id, row);
                found.unwrap_or_else(|| self.found_before(order.id, row))
            })
            .collect()
    }

    fn of_row(
        &self,
        (work, is_taken): (&RowWork, bool),
        is_due: impl Fn() -> bool,
        orders: &[&Decision],
        states: Option<&DifferenceStates>,
    ) -> Vec<WordLack> {
        let row = &work.text;
        let ledger = self.ledger.borrow();
        let untold = DifferenceStates::default();
        let mut lacks = Vec::new();
        for order in orders.iter().filter(|order| order.is_behind(row)) {
            if order.owes_word {
                lacks.extend(self.open(order, states.unwrap_or(&untold)));
                if ledger.owes(order, row) {
                    lacks.push(WordLack::Word(order.id));
                }
                match self.found(order.id, row) {
                    // What was found stays when the row is made smaller.
                    Some(found) => lacks.extend(found),
                    None => {
                        if is_taken {
                            lacks.extend(self.found_before(order.id, row));
                        }
                        if is_due() {
                            lacks.push(WordLack::Unread(order.id));
                        }
                    }
                }
            }
            let differs = ledger.standing_on(order.id, row).into_iter();
            let differs = differs
                .map(|one| (one.id, self.stand(one, work, states)))
                .filter(|(_, stand)| !stand.is_some_and(DifferenceStand::goes_ahead));
            lacks.extend(differs.map(|(id, stand)| WordLack::Difference(id, stand)));
        }
        lacks
    }
}

impl<L: Borrow<Ledger>, T: Tasks + ?Sized> OrderWord for OrderWords<'_, L, T> {
    fn lacks(
        &self,
        task: &str,
        plan: &Plan,
        states: Option<&DifferenceStates>,
    ) -> BTreeMap<String, Vec<WordLack>> {
        let orders = self.holding();
        let Some(task) = task.parse::<TaskId>().ok().filter(|_| !orders.is_empty())
        else {
            return BTreeMap::new();
        };
        // A task that does not read leaves its rows without repositories, which no older decision covers then.
        let held = self.moment.tasks().shared(task.as_str());
        let held = held.ok();
        let rows = plan.every().iter().filter(|row| row.open());
        rows.map(|row| {
            let work = match &held {
                Some(held) => RowWork::of(&task, held, row),
                None => RowWork {
                    text: RowText::of(&task, row),
                    repos: Vec::new(),
                },
            };
            let is_due = || {
                let mut repos = work.repos.clone();
                let of_task = held.iter().flat_map(|held| &held.repos);
                repos.extend(of_task.cloned());
                repos.sort();
                repos.dedup();
                self.rule.is_due(row, &repos)
            };
            let held = (&work, row.taker().is_some());
            (
                row.id().to_owned(),
                self.of_row(held, is_due, &orders, states),
            )
        })
        .filter(|(_, lacks)| !lacks.is_empty())
        .collect()
    }
}
