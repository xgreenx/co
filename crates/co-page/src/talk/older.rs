//! How the differences stand that older decisions are said to settle.

use std::{
    collections::BTreeSet,
    sync::Arc,
};

use co_core::{
    Refusal,
    TaskId,
};
use co_ledger::{
    Projects,
    decisions::{
        Difference,
        DifferenceStand,
        DifferenceState,
        DifferenceStates,
        Ledger,
        Moment,
        RowText,
        RowWork,
        Scales,
    },
};
use co_store::{
    store::ReadStore,
    task::{
        Task,
        Tasks as _,
    },
};

use super::OlderStands;

/// The decisions, and all that says how a difference from one of them stands now.
pub(crate) struct Olders<'o> {
    pub(crate) ledger: &'o Ledger,
    /// What the owner answered.
    pub(crate) states: DifferenceStates,
    pub(crate) projects: &'o Projects,
    pub(crate) store: &'o ReadStore,
    pub(crate) moment: Moment<'o, ReadStore>,
    /// Every task whose log reads.
    pub(crate) tasks: Vec<Arc<Task>>,
}

impl Olders<'_> {
    /// How `difference`, which an older decision is said to settle, stands; none where a plan that says so does not read.
    pub(crate) fn stands(&self, difference: &Difference) -> Option<OlderStands> {
        let rows = self
            .works(difference)
            .inspect_err(|error| tracing::warn!(id = %difference.id, %error, "co-page: how a difference stands is not known"))
            .ok()?;
        let scales = Scales {
            ledger: self.ledger,
            moment: &self.moment,
            projects: self.projects,
        };
        let told = self.states.of(difference.id);
        Some(scales.stand(difference, &rows, told).into())
    }

    /// The rows that `difference` stands on, those that are done too: without them an older decision for one row would be held against
    /// the whole order.
    fn works(&self, difference: &Difference) -> Result<Vec<RowWork>, Refusal> {
        let mut works = Vec::new();
        if difference.not_built {
            return Ok(works);
        }
        let named = self.named(difference);
        for task in &self.tasks {
            let id: TaskId = task.id.parse().map_err(Refusal::of)?;
            if !task.open() && !named.contains(&id) {
                continue;
            }
            let plan = self.store.plan(&task.id).map_err(Refusal::of)?;
            let rows = plan.every().iter();
            let on =
                rows.filter(|row| self.ledger.is_on(difference, &RowText::of(&id, row)));
            works.extend(on.map(|row| RowWork::of(&id, task, row)));
        }
        Ok(works)
    }

    /// The tasks that `difference`, a word on its order or a feature of that names: a closed one of them has rows of it too.
    fn named(&self, difference: &Difference) -> BTreeSet<TaskId> {
        let order = difference.id.order;
        let words = self.ledger.words_on(order).flat_map(|given| &given.rows);
        let rows = difference.rows.iter().chain(words.map(|given| &given.row));
        let features = self.ledger.recorded(order).into_iter();
        let features = features.flat_map(|order| order.points());
        rows.map(|row| row.task.clone())
            .chain(features.filter_map(|point| point.feature.task.clone()))
            .collect()
    }
}

impl From<DifferenceStand> for OlderStands {
    fn from(stand: DifferenceStand) -> OlderStands {
        match stand {
            DifferenceStand::Unconfirmed => OlderStands::Unconfirmed,
            DifferenceStand::Settled => OlderStands::Settled,
            DifferenceStand::Lapsed
            | DifferenceStand::Asked(DifferenceState::NotAsked) => OlderStands::Unsettled,
            DifferenceStand::Asked(DifferenceState::Waits) => OlderStands::Waits,
            DifferenceStand::Asked(DifferenceState::Agreed) => OlderStands::Agreed,
            DifferenceStand::Asked(DifferenceState::Refused) => OlderStands::Refused,
        }
    }
}
