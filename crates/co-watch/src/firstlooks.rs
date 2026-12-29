//! The first judgement of each linked request, which whoever asks first is answered from.

use std::{
    io,
    sync::Arc,
    time::Duration,
};

use co_messages::messages::room::Room;
use jiff::Timestamp;

use crate::{
    duty::{
        Duty,
        News,
        PassError,
        Tell,
        news::CountNews,
    },
    mergelooks::{
        LooksAtMerges,
        MergeLooks,
    },
};

/// How often the linked requests are gone through with no change of a task.
const EVERY: Duration = Duration::from_secs(60 * 60);

/// The duty: one pass at each change of a task, a link among them.
pub struct FirstLooks<J> {
    /// The last judgement of each request.
    pub looks: MergeLooks<J>,
    /// Whose news of the store brings a pass.
    pub room: Arc<Room>,
}

impl<J: LooksAtMerges> Duty for FirstLooks<J> {
    /// Whoever links a request may ask in the next seconds, and a pass with no new one reads memory alone.
    const REST: Duration = Duration::from_secs(1);
    const NAME: &'static str = "first-looks";
    const EVERY: Duration = EVERY;
    type Told = ();
    type Error = PassError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(CountNews::of_the_store(&self.room))))
    }

    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, PassError> {
        self.looks.judges_new()?;
        Ok(Vec::new())
    }
}
