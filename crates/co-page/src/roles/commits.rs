//! What the roles' answer reads of git, kept: a commit never changes, so each is read once.

use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Sha,
    Whole as _,
};
use co_roles::roles::{
    Catalog,
    Change,
    Committed,
    PersonalityError,
    TaskPin,
};

/// The commits that were read, those that are asked for now alone.
#[derive(Default)]
pub struct Commits {
    main: Mutex<Option<Arc<RolesAt>>>,
    pins: Mutex<BTreeMap<Sha, Arc<Committed>>>,
}

/// The roles as one commit of `main` has them.
pub(crate) struct RolesAt {
    commit: Sha,
    pub(crate) catalog: Catalog,
    /// Each prompt, by file name.
    pub(crate) prompts: BTreeMap<String, String>,
    pub(crate) changes: BTreeMap<String, Change>,
}

impl RolesAt {
    fn of(pin: &TaskPin) -> Result<RolesAt, PersonalityError> {
        Ok(RolesAt {
            commit: pin.commit.clone(),
            catalog: pin.catalog()?,
            prompts: pin.roles()?,
            changes: pin.changes()?,
        })
    }
}

impl Commits {
    /// The roles at `pin`, the commit `main` is at now.
    pub(crate) fn roles(&self, pin: &TaskPin) -> Result<Arc<RolesAt>, PersonalityError> {
        let kept = self.main.lock().whole().clone();
        if let Some(kept) = kept.filter(|kept| kept.commit == pin.commit) {
            return Ok(kept);
        }
        let read = Arc::new(RolesAt::of(pin)?);
        *self.main.lock().whole() = Some(Arc::clone(&read));
        Ok(read)
    }

    /// What each of `pins` commits in the checkout at `root`, by its commit; one that cannot be read is left out, and
    /// asked for again the next time.
    pub(crate) fn committed(
        &self,
        root: &Path,
        pins: &[TaskPin],
    ) -> Result<BTreeMap<Sha, Arc<Committed>>, PersonalityError> {
        let mut kept = self.pins.lock().whole().clone();
        kept.retain(|commit, _| pins.iter().any(|pin| pin.commit == *commit));
        let new = pins.iter().filter(|pin| !kept.contains_key(&pin.commit));
        let new: Vec<TaskPin> = new.cloned().collect();
        if !new.is_empty() {
            let read = TaskPin::committed(root, &new)?;
            let read = new.into_iter().zip(read);
            kept.extend(
                read.filter_map(|(pin, read)| Some((pin.commit, Arc::new(read.ok()?)))),
            );
        }
        self.pins.lock().whole().clone_from(&kept);
        Ok(kept)
    }
}
