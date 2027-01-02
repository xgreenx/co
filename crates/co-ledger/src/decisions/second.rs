//! Who says whether an older decision of the owner's settles a difference, or whether a finding is none: a second person beside
//! whoever gave the word.

use std::collections::BTreeSet;

use co_core::{
    Build,
    ClosedTasks,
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
        Absent,
        Directory,
        Session,
    },
    store::ReadStore,
    task::Tasks,
};

use super::{
    Difference,
    Finding,
    Reader,
    Reply,
    RowWork,
    Scales,
};

/// Those of whom some may be second persons, read once for all the differences of a call.
pub struct People<'s> {
    store: &'s ReadStore,
    closed: ClosedTasks,
    gone: Absent,
    /// The members.
    pub directory: Directory,
}

impl<'s> People<'s> {
    /// Those of `store`, by the settings in `build`.
    pub fn load(store: &'s ReadStore, build: &Build) -> Result<People<'s>, Refusal> {
        let limits = build.limits().map_err(Refusal::of)?;
        let roster = store.roster().map_err(Refusal::of)?;
        Ok(People {
            store,
            closed: build.closed_tasks().map_err(Refusal::of)?,
            gone: roster.gone(&limits),
            directory: Directory::load(store)?,
        })
    }

    /// The sessions of those who are second persons for a word that `by` gave on the work of `tasks`: for a manager's word the lead of
    /// each, for any other's the managers. Never `by`.
    fn beside<'t>(
        &self,
        by: &str,
        tasks: impl IntoIterator<Item = &'t str>,
    ) -> Result<BTreeSet<String>, Refusal> {
        let (directory, gone) = (&self.directory, &self.gone);
        let managers = directory.holders(MANAGER);
        let mut seconds = BTreeSet::new();
        if managers.iter().any(|one| directory.label(one) == by) {
            for task in tasks {
                let task = self.store.load(task).map_err(Refusal::of)?;
                let lead = task.lead(gone).filter(|_| task.open());
                seconds.extend(lead.map(str::to_owned));
            }
        } else {
            let here = managers.iter().filter(|one| !gone.runs_nothing(one));
            seconds.extend(here.map(|one| (*one).to_owned()));
        }
        seconds.retain(|second| directory.label(second) != by);
        Ok(seconds)
    }

    /// Those of `candidates` who are readers that `reads_all` is true of.
    fn reading(
        &self,
        candidates: BTreeSet<String>,
        reads_all: impl Fn(&Reader<'_>) -> bool,
    ) -> Vec<String> {
        let mut seconds: Vec<String> = candidates.into_iter().collect();
        seconds.retain(|second| {
            let session = Session {
                id: second.clone(),
                claude: None,
            };
            reads_all(&Reader::member(self.store, &session, self.closed.clone()))
        });
        seconds
    }
}

impl<T: Tasks + ?Sized> Scales<'_, '_, T> {
    /// The sessions of those whose word on the older decision behind `difference`, which stands on `rows`, would count, whatever they
    /// may read: for a manager's word the lead of each row's task, or of the order's where it stands on none; for a lead's the
    /// managers. Never whoever gave it.
    pub fn candidates(
        &self,
        difference: &Difference,
        rows: &[RowWork],
        people: &People<'_>,
    ) -> Result<BTreeSet<String>, Refusal> {
        let id = difference.id;
        let order = self.ledger.known(id.order)?;
        let by = self.ledger.giver(id).unwrap_or_default();
        let mut tasks: BTreeSet<&str> =
            rows.iter().map(|row| row.text.row.task.as_str()).collect();
        if tasks.is_empty() {
            tasks.extend(order.task.as_deref());
        }
        people.beside(by, tasks)
    }

    /// Those of `candidates` who may read `difference` and every part of each text that bears on it, a later decision included: who may
    /// not is no second person.
    pub fn readers(
        &self,
        difference: &Difference,
        candidates: BTreeSet<String>,
        people: &People<'_>,
    ) -> Vec<String> {
        let Some(to_read) = self.ledger.to_read(difference) else {
            return Vec::new();
        };
        let tasks = self.moment.tasks();
        people.reading(candidates, |reader| {
            let is_whole = |one| self.ledger.texts(one, tasks, reader).is_whole();
            to_read.iter().all(|one| is_whole(one))
                && self.ledger.shows_difference(difference, tasks, reader)
        })
    }

    /// The sessions of those who may say whether the older decision behind `difference`, which stands on `rows`, settles it: nobody is
    /// left where there are none.
    pub fn seconds(
        &self,
        difference: &Difference,
        rows: &[RowWork],
        people: &People<'_>,
    ) -> Result<Vec<String>, Refusal> {
        let candidates = self.candidates(difference, rows, people)?;
        Ok(self.readers(difference, candidates, people))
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
    /// The sessions of those who may say whether `reply`, which `by` gave on `finding`, holds: who may not read every part of the
    /// order's texts, and the difference that the reply names, is no second person. Nobody is left where there are none.
    pub fn seconds_of(
        &self,
        finding: &Finding,
        (reply, by): (Reply<'_>, &str),
        tasks: &(impl Tasks + ?Sized),
        people: &People<'_>,
    ) -> Result<Vec<String>, Refusal> {
        let order = self.known(finding.id.order)?;
        let row = self.finding(finding.id).map(|(read, _)| &read.row.row);
        let candidates = people.beside(by, row.map(|row| row.task.as_str()))?;
        let met = reply.difference().and_then(|id| self.difference(id));
        Ok(people.reading(candidates, |reader| {
            self.texts(order, tasks, reader).is_whole()
                && self.shows_finding(finding, tasks, reader)
                && met.is_none_or(|met| self.shows_difference(met, tasks, reader))
        }))
    }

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
