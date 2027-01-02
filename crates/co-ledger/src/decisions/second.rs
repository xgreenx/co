//! Who says whether an older decision of the owner's settles a difference: a second person beside whoever gave it.

use std::collections::BTreeSet;

use co_core::{
    Build,
    DifferenceId,
    MANAGER,
    Refusal,
};
use co_store::{
    difference::{
        DifferenceStand,
        DifferenceStates,
    },
    roster::{
        Directory,
        Session,
    },
    store::ReadStore,
    task::Tasks,
};

use super::{
    Difference,
    Reader,
    RowWork,
    Scales,
};

impl<T: Tasks + ?Sized> Scales<'_, '_, T> {
    /// The sessions of those who may say whether the older decision behind `difference`, which stands on `rows`, settles it: for a
    /// manager's word the lead of each row's task, or of the order's where it stands on none; for a lead's the managers. Never
    /// whoever gave it, and nobody who may not read one of the texts: nobody is left where that is all.
    pub fn seconds(
        &self,
        difference: &Difference,
        rows: &[RowWork],
        store: &ReadStore,
        build: &Build,
    ) -> Result<Vec<String>, Refusal> {
        let id = difference.id;
        let order = self.ledger.known(id.order)?;
        let by = self.ledger.giver(id).unwrap_or_default();
        let limits = build.limits().map_err(Refusal::of)?;
        let roster = store.roster().map_err(Refusal::of)?;
        let gone = roster.gone(&limits);
        let directory = Directory::load(store)?;
        let managers = directory.holders(MANAGER);
        let seconds: BTreeSet<String> =
            match managers.iter().any(|one| directory.label(one) == by) {
                true => {
                    let mut tasks: BTreeSet<&str> =
                        rows.iter().map(|row| row.text.row.task.as_str()).collect();
                    if tasks.is_empty() {
                        tasks.extend(order.task.as_deref());
                    }
                    let mut leads = BTreeSet::new();
                    for task in tasks {
                        let task = store.load(task).map_err(Refusal::of)?;
                        let lead = task.lead(&gone).filter(|_| task.open());
                        leads.extend(lead.map(str::to_owned));
                    }
                    leads
                }
                false => {
                    let here = managers.iter().filter(|one| !gone.runs_nothing(one));
                    here.map(|one| (*one).to_owned()).collect()
                }
            };
        let closed = build.closed_tasks().map_err(Refusal::of)?;
        let reads_all = |second: &String| {
            let session = Session {
                id: second.clone(),
                claude: None,
            };
            let reader = Reader::member(store, &session, closed.clone());
            let case = self.ledger.case(id, self, &reader);
            case.is_some_and(|case| case.is_whole())
        };
        let others = seconds
            .into_iter()
            .filter(|second| directory.label(second) != by);
        Ok(others.filter(reads_all).collect())
    }

    /// Whether `difference`, which stands on `rows`, waits for a second person, where the owner's answers are `states`.
    pub fn is_unconfirmed(
        &self,
        difference: &Difference,
        rows: &[RowWork],
        states: &DifferenceStates,
    ) -> bool {
        let told = states.of(difference.id);
        self.stand(difference, rows, told) == DifferenceStand::Unconfirmed
    }
}

impl super::Ledger {
    /// The differences of every order in place that name an older decision and of which no second person spoke yet.
    pub fn unconfirmed_differences(&self) -> Vec<DifferenceId> {
        let given = self.given.iter().filter(|given| self.stands(given.order));
        let named = given
            .flat_map(|given| &given.otherwise)
            .filter(|one| one.by.is_some() && self.fits_of(one.id).is_none())
            .filter(|one| !self.is_replaced(one));
        named.map(|one| one.id).collect()
    }
}
