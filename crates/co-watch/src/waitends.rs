//! The members that stay with a row that waits for somebody else: once the time for that is over, each hears of its next
//! piece, as it does when a turn of its own ends.

use std::{
    collections::BTreeSet,
    io,
    sync::Arc,
    time::Duration,
};

use co_core::Refusal;
use co_ledger::times::WaitsEnd;
use co_messages::messages::{
    mailroom::Mailroom,
    record::Wake,
    room::{
        Part,
        Room,
    },
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::duty::{
    Duty,
    News,
    RETRY,
    Tell,
    news::CountNews,
};

/// How long the duty sleeps while no wait begins or ends.
const IDLE: Duration = Duration::from_secs(24 * 60 * 60);
/// The rest after a pass, which reads every open plan while each message and each write is news.
const REST: Duration = Duration::from_secs(60);

/// Who stays with a waiting row, and what such a member goes on with after it.
pub trait Staying: Send + 'static {
    /// When each member that stays with a waiting row may take another one.
    fn ends(&self) -> Result<WaitsEnd, Refusal>;

    /// What `member`, a session whose wait is over at `now`, hears; none for one at work, which hears of its next piece as
    /// its turn ends, and where there is nothing to name.
    fn after(&self, member: &str, now: Timestamp) -> Result<Option<String>, Refusal>;
}

/// The duty, over the members that `staying` tells of.
pub struct WaitEnds<S> {
    /// Tells who stays, and names the pieces.
    pub staying: S,
    /// What tells of a change of the messages and the tasks.
    pub room: Arc<Room>,
    /// When the next wait ends, as the last pass saw it.
    pub next: Option<Timestamp>,
}

/// The ends that no pass has told of yet, each with the session of its member.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct WaitEndsTold(BTreeSet<(Timestamp, String)>);

impl<S: Staying> Duty for WaitEnds<S> {
    const REST: Duration = REST;
    const NAME: &'static str = "wait-ends";
    const EVERY: Duration = IDLE;
    type Told = WaitEndsTold;
    type Error = Refusal;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.next
    }

    /// A message, a question or a change of the tasks: a wait began or ended with it.
    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        let count =
            |room: &Room, mailroom: &Mailroom| (mailroom.seq(), room.moves(Part::Store));
        Ok(Some(Box::new(CountNews::since(None, &self.room, count))))
    }

    fn pass(
        &mut self,
        WaitEndsTold(told): &mut WaitEndsTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Refusal> {
        let WaitsEnd { at, ends } = self.staying.ends()?;
        self.next = ends.first().map(|(end, _)| *end);
        let over: Vec<(Timestamp, String)> =
            told.iter().filter(|(end, _)| *end <= at).cloned().collect();
        *told = ends;
        let mut tells = Vec::new();
        let mut heard = BTreeSet::new();
        for (end, member) in over {
            if !heard.insert(member.clone()) {
                continue;
            }
            match self.staying.after(&member, now) {
                Ok(text) => {
                    tells.extend(
                        text.map(|text| Tell::notice(member, text, Wake::Now).personal()),
                    );
                }
                Err(error) => {
                    tracing::warn!(%error, member, "co_watch::waitends: a member is not told that its wait is over");
                    told.insert((end, member));
                    let retry = now + RETRY;
                    self.next = Some(self.next.map_or(retry, |next| next.min(retry)));
                }
            }
        }
        Ok(tells)
    }
}
