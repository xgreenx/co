//! What the settings check finds at the merge of a request under review, kept while the commits stand.

use std::{
    collections::BTreeMap,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Build,
    Env,
    Home,
    PullRequestRef,
    Refusal,
    Sha,
    Whole as _,
    company::main_ref,
    daemon::{
        Daemon,
        Unanswered,
        ask,
    },
};
use co_review::merge::{
    Files,
    FilesRoute,
};

use super::{
    check::Found,
    head::HeadCheck,
    staff::{
        RollCall,
        StaffRoll,
    },
};
use crate::{
    Company,
    cmd::{
        msg::ANSWER,
        update::pin::PIN,
    },
};

/// The check of the requests into the company's repository, each made once for its head and main.
pub struct KeptChecks {
    /// The company's repository, as `owner/name`.
    pub repository: String,
    /// The main checkout.
    pub checkout: PathBuf,
    /// The home whose skills the check knows.
    pub home: Home,
    /// The members that the settings may name.
    pub staff: Arc<dyn RollCall + Send + Sync>,
    /// What was found.
    pub kept: Mutex<AtMain>,
}

/// What was found at one commit of main, with one staff.
#[derive(Default)]
pub struct AtMain {
    main: String,
    staff: StaffRoll,
    found: BTreeMap<(PullRequestRef, Sha), Slot>,
}

/// What was found of one head, locked while it is checked: who asks for the same meanwhile gets its answer, and nobody
/// waits for the check of another.
type Slot = Arc<Mutex<Option<String>>>;

impl KeptChecks {
    /// What the daemon of `place` tells of `pr`; none where it has nothing to tell, or none runs.
    pub(crate) fn told(place: &Company<'_>, pr: &PullRequestRef) -> Option<String> {
        Self::told_by(place.daemon().ok()?, pr)
    }

    /// What `daemon` tells of `pr`. A check that takes too long is told: silence would read as nothing found.
    pub fn told_by(daemon: &dyn Daemon, pr: &PullRequestRef) -> Option<String> {
        match ask::<FilesRoute>(daemon, pr, ANSWER) {
            Ok(found) => found,
            Err(Unanswered::Late(after) | Unanswered::Deadline(after)) => Some(format!(
                "`co settings check` at the merge of {pr} did not end within {after:?}: ask again"
            )),
            Err(error) => {
                tracing::debug!(%error, %pr, "co settings: what the check finds at its merge is not told");
                None
            }
        }
    }

    /// What the check finds at the merge of `pr`, or why it can't be checked; none where the check reads none of the
    /// files it changes. `head` is its head with their paths, none while they are not read: that is told, since silence
    /// would read as nothing found.
    pub fn at_merge(
        &self,
        pr: &PullRequestRef,
        head: Option<(&Sha, &[String])>,
    ) -> Result<Option<String>, Refusal> {
        if !pr.repo.as_str().eq_ignore_ascii_case(&self.repository) {
            return Ok(None);
        }
        let Some((sha, paths)) = head else {
            return Ok(Some(format!(
                "`co settings check` at the merge of {pr} is not made: the files it changes at its head are not read yet"
            )));
        };
        if !Found::reads(&Build::at(self.checkout.join("build")), paths) {
            return Ok(None);
        }
        let env = Env::current();
        let staff = self.staff.roll();
        let check = HeadCheck {
            repository: &self.repository,
            checkout: &self.checkout,
            home: &self.home,
            env: &env,
            staff: &staff,
        };
        let main = check
            .git(&["rev-parse", main_ref()], None)
            .map_err(Refusal::new)?;
        let slot = self.slot(main, &staff, (pr.clone(), sha.clone()));
        let mut kept = slot.lock().whole();
        if let Some(found) = &*kept {
            return Ok(Some(found.clone()));
        }
        let found = match check.merging(pr, sha)? {
            Files::Elsewhere => return Ok(None),
            Files::Conflicts(why) => return Err(Refusal::new(why)),
            Files::Clean(found) | Files::Pass(found) | Files::Faulty(found) => {
                format!("at {sha}: {found}")
            }
        };
        // The trial of a version, which may still pass, says which texts its request may bring.
        if !paths.iter().any(|path| path == PIN) {
            *kept = Some(found.clone());
        }
        Ok(Some(found))
    }

    /// The slot of the head `at` for this `main` and `staff`; what was found with others goes.
    fn slot(&self, main: String, staff: &StaffRoll, at: (PullRequestRef, Sha)) -> Slot {
        let mut kept = self.kept.lock().whole();
        if kept.main != main || kept.staff != *staff {
            *kept = AtMain {
                main,
                staff: staff.clone(),
                found: BTreeMap::new(),
            };
        }
        Arc::clone(kept.found.entry(at).or_default())
    }
}
