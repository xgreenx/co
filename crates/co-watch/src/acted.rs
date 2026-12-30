//! Asks their readers' writes answer: a member that gave its verdict on, linked, joined, took or ended all that an ask
//! names owes it no word more.

use std::{
    io,
    sync::Arc,
    time::Duration,
};

use co_messages::{
    members::KeptStaff,
    msg::notices::{
        NoticeError,
        WatcherSends,
    },
};
use jiff::Timestamp;

use crate::duty::{
    Duty,
    News,
    Tell,
    news::CountNews,
};

/// How long the duty sleeps while the store stands still: its news wakes it.
const IDLE: Duration = Duration::from_secs(24 * 60 * 60);

/// The duty, over the asks in the members' queues.
pub struct Acted {
    /// The room the asks stand in.
    pub sends: WatcherSends,
    /// The tasks, which hold what each member wrote.
    pub staff: Arc<KeptStaff>,
}

impl Duty for Acted {
    const NAME: &'static str = "acted";
    const EVERY: Duration = IDLE;
    /// It tells nobody.
    const WAITS: bool = false;
    type Told = ();
    type Error = NoticeError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(CountNews::of_the_store(&self.sends.room))))
    }

    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, NoticeError> {
        self.sends.take_acted(&*self.staff)?;
        Ok(Vec::new())
    }
}
