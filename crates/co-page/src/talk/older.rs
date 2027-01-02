//! How the differences stand that older decisions are said to settle.

use std::{
    cell::OnceCell,
    sync::Arc,
};

use co_ledger::{
    Projects,
    decisions::{
        Difference,
        DifferencePlans,
        DifferenceStand,
        DifferenceState,
        DifferenceStates,
        Ledger,
        Moment,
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
    /// The plans that all the differences stand by, read at the first ask; none where one does not read.
    pub(crate) plans: OnceCell<Option<DifferencePlans>>,
}

impl Olders<'_> {
    /// How `difference`, which an older decision is said to settle, stands; none where nothing rests on it, or a plan does not read.
    pub(crate) fn stands(&self, difference: &Difference) -> Option<OlderStands> {
        let plans = self.plans.get_or_init(|| self.read()).as_ref()?;
        let scales = Scales {
            ledger: self.ledger,
            moment: &self.moment,
            projects: self.projects,
        };
        let told = self.states.of(difference.id);
        scales
            .stand_by(difference, plans, told)
            .map(OlderStands::from)
    }

    fn read(&self) -> Option<DifferencePlans> {
        let plan = |id: &str| self.store.plan(id);
        let all = self.ledger.all_by_older();
        DifferencePlans::of(self.ledger, &self.tasks, plan, all)
            .inspect_err(|error| tracing::warn!(%error, "co-page: how the differences stand that older decisions settle is not known"))
            .ok()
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
