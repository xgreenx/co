//! The judgement of each open linked request, made anew once something of it changed: whoever asks whose move one is, is
//! answered from it, and who has something to clear is told of it.

mod lacks;

use std::{
    io,
    sync::Arc,
    time::Duration,
};

use co_core::PullRequestRef;
use co_messages::members::KeptStaff;
use co_store::settings::Settings;
use jiff::Timestamp;

use crate::{
    duty::{
        Duty,
        News,
        PassError,
        Tell,
    },
    mergelooks::{
        LooksAtMerges,
        MergeLooks,
    },
};

/// How often the linked requests are gone through though nothing told of a change.
const EVERY: Duration = Duration::from_secs(60 * 60);

pub use lacks::LacksTold;

/// The duty: one pass once a task changed, the open requests were looked at or an event made a judgement old, for all that
/// came by then.
pub struct FirstLooks<J> {
    /// The last judgement of each request.
    pub looks: MergeLooks<J>,
    /// The staff, whose tasks name who hears.
    pub staff: Arc<KeptStaff>,
    /// Who of the staff is gone.
    pub settings: Settings,
}

impl<J: LooksAtMerges> Duty for FirstLooks<J> {
    /// The jobs of one run end within seconds of each other, and one look answers them all.
    const REST: Duration = Duration::from_secs(5);
    const NAME: &'static str = "first-looks";
    const EVERY: Duration = EVERY;
    type Told = LacksTold;
    type Error = PassError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(self.looks.wakes()))
    }

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.looks.next()
    }

    fn pass(
        &mut self,
        told: &mut LacksTold,
        _: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        self.looks.judges_due()?;
        let limits = &self.settings.now().limits;
        let judge = self.looks.judge();
        // One plan that does not read keeps nothing from the authors of the others.
        let joint = |pr: &PullRequestRef| {
            let read = judge.joint(pr);
            read.unwrap_or_else(|why| {
                tracing::warn!(%pr, %why, "co_watch::firstlooks: whose rows a request holds is not known");
                None
            })
        };
        let mut tells = told.tells(self.looks.found(), &joint, &self.staff, limits)?;
        if tells.is_empty() {
            return Ok(Vec::new());
        }
        // A merge takes the merge line away before the tasks hear of it, and nobody hands in what merged.
        let prs: Vec<PullRequestRef> = tells.keys().cloned().collect();
        match judge.ended(&prs) {
            Ok(ended) => {
                tells.retain(|pr, _| !ended.contains(pr));
                told.forget(&ended);
            }
            Err(why) => {
                tracing::warn!(%why, "co_watch::firstlooks: whether what is told of has ended is not known");
            }
        }
        Ok(tells.into_values().flatten().collect())
    }
}
