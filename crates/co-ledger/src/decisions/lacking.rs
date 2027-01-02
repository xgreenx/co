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
        DifferenceState,
        DifferenceStates,
    },
    stamp::UtcDay as _,
    task::Tasks,
};
use jiff::Timestamp;

use super::{
    Decision,
    Difference,
    Hold,
    Ledger,
    Moment,
    OpenSentence,
    RowText,
};
use crate::log::LogError;

/// The word on the orders of a ledger, at a moment.
pub struct OrderWords<'t, L, T: Tasks + ?Sized> {
    ledger: L,
    moment: Moment<'t, T>,
    /// Whether each order that was asked about has a sentence without a place.
    open: RefCell<BTreeMap<DecisionId, bool>>,
}

impl<'t, T: Tasks + ?Sized> OrderWords<'t, Ledger, T> {
    /// That of the orders which the log of `tasks` holds, at `now`; of none where the company's settings ask for no word, as
    /// `asks_word` says: nothing rests then, and the log is not read.
    pub fn read(
        asks_word: bool,
        tasks: &'t T,
        now: Timestamp,
    ) -> Result<OrderWords<'t, Ledger, T>, LogError> {
        let ledger = match asks_word {
            true => Ledger::of(tasks)?,
            false => Ledger::default(),
        };
        Ok(OrderWords::of(ledger, tasks, now))
    }
}

impl<'t, L: Borrow<Ledger>, T: Tasks + ?Sized> OrderWords<'t, L, T> {
    /// That of the orders of `ledger`, by `tasks` at `now`.
    pub fn of(ledger: L, tasks: &'t T, now: Timestamp) -> OrderWords<'t, L, T> {
        OrderWords {
            ledger,
            moment: Moment::at(tasks, now.utc_day()),
            open: RefCell::default(),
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

    /// Whether a sentence of `order` has no place, one that a further decision takes included. Words that do not read have
    /// none.
    fn is_open(&self, order: &Decision, states: &DifferenceStates) -> bool {
        if let Some(open) = self.open.borrow().get(&order.id) {
            return *open;
        }
        let open = match self.sentences(order, states) {
            Ok(open) => !open.is_empty(),
            Err(error) => {
                tracing::warn!(order = %order.id, %error, "the words of an order do not read: its rows rest");
                true
            }
        };
        self.open.borrow_mut().insert(order.id, open);
        open
    }

    fn sentences(
        &self,
        order: &Decision,
        states: &DifferenceStates,
    ) -> Result<Vec<usize>, Refusal> {
        let ledger = self.ledger.borrow();
        let typed = ledger.typed(order, self.moment.tasks())?;
        let open = ledger.open_sentences(order, &typed, &[], states);
        let mut numbers: Vec<usize> = open
            .iter()
            .map(|OpenSentence { number, .. }| *number)
            .collect();
        numbers.dedup();
        Ok(numbers)
    }

    /// Each order that owes a word and has a sentence without a place, with the numbers of these sentences.
    pub fn open_orders(&self, states: &DifferenceStates) -> Vec<(&Decision, Vec<usize>)> {
        let owing = self.holding().into_iter().filter(|order| order.owes_word);
        let open = owing.filter_map(|order| {
            let numbers = self
                .sentences(order, states)
                .inspect_err(|error| tracing::warn!(order = %order.id, %error, "the words of an order do not read"))
                .unwrap_or_default();
            (!numbers.is_empty()).then_some((order, numbers))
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

    /// Every difference that was given from an order in place behind `row`, also one that does not stand on it.
    pub fn given_behind(&self, row: &RowText) -> impl Iterator<Item = &Difference> {
        let ledger = self.ledger.borrow();
        let behind = ledger.behind(row, &self.moment).into_iter();
        behind.flat_map(|order| ledger.differences(order.id))
    }

    fn of_row(
        &self,
        row: &RowText,
        orders: &[&Decision],
        states: Option<&DifferenceStates>,
    ) -> Vec<WordLack> {
        let ledger = self.ledger.borrow();
        let untold = DifferenceStates::default();
        let mut lacks = Vec::new();
        for order in orders.iter().filter(|order| order.is_behind(row)) {
            if order.owes_word {
                if self.is_open(order, states.unwrap_or(&untold)) {
                    lacks.push(WordLack::Place(order.id));
                }
                if ledger.owes(order, row) {
                    lacks.push(WordLack::Word(order.id));
                }
            }
            let stands = |id: DifferenceId| states.map(|states| states.of(id));
            let differs = ledger.standing_on(order.id, row).into_iter();
            let differs = differs
                .map(|one| (one.id, stands(one.id)))
                .filter(|(_, state)| !DifferenceState::goes_ahead(*state));
            lacks.extend(differs.map(|(id, state)| WordLack::Difference(id, state)));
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
        let rows = plan.every().iter().filter(|row| row.open());
        rows.map(|row| {
            let text = RowText::of(&task, row);
            (row.id().to_owned(), self.of_row(&text, &orders, states))
        })
        .filter(|(_, lacks)| !lacks.is_empty())
        .collect()
    }
}
