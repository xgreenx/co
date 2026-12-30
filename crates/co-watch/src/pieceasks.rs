//! What waits at an action nobody works on: the lead of its task hears of an ask that waits long and who asked of an
//! answer, and once the action is over the sender of an ask hears that nobody answered it.

use std::{
    collections::BTreeSet,
    io,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Minute,
    TEAM_LEAD,
};
use co_messages::{
    envelope::OVERDUE,
    members::{
        Staff,
        Standing,
        Told,
    },
    messages::{
        left_open::Owed,
        mailroom::Mailroom,
        record::{
            MessageId,
            Sent,
            Wake,
        },
        room::{
            Part,
            Room,
        },
    },
    msg::notices::{
        NoticeError,
        WatcherSends,
    },
    queue::Owing,
};
use co_store::{
    action::Action,
    called::called,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::duty::{
    Duty,
    News,
    Tell,
    news::CountNews,
};

/// How long the duty sleeps while nothing waits at such an action.
const IDLE: Duration = Duration::from_secs(24 * 60 * 60);

/// The duty.
pub struct PieceAsks {
    /// The room the messages lie in, and what tells their senders.
    pub sends: WatcherSends,
    /// How an action stands.
    pub staff: Arc<dyn Staff>,
    /// The tasks, which hold what each member wrote.
    pub tasks: Arc<dyn Owing>,
    /// When the next message waits long, as the last pass saw it.
    pub next: Option<Timestamp>,
}

/// The messages that somebody heard of.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PieceAsksTold(BTreeSet<MessageId>);

impl Duty for PieceAsks {
    const NAME: &'static str = "piece-asks";
    const EVERY: Duration = IDLE;
    const REST: Duration = Duration::from_secs(60);
    type Told = PieceAsksTold;
    type Error = NoticeError;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.next
    }

    /// A message, or a change of the tasks or the staff: a take, or the end of a row.
    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        let count =
            |room: &Room, mailroom: &Mailroom| (mailroom.seq(), room.moves(Part::Store));
        Ok(Some(Box::new(CountNews::since(
            None,
            &self.sends.room,
            count,
        ))))
    }

    fn pass(
        &mut self,
        PieceAsksTold(told): &mut PieceAsksTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, NoticeError> {
        // An ask whose act was done is no unanswered one, though that act ended the action too.
        self.sends.take_acted(&*self.tasks)?;
        let unrun = |mailroom: &Mailroom| -> Vec<(Action, Sent)> {
            let unrun = mailroom.unrun().into_iter();
            unrun.map(|(action, sent)| (action, sent.clone())).collect()
        };
        let lie = self.sends.room.read(unrun);
        told.retain(|id| lie.iter().any(|(_, sent)| sent.id == *id));
        self.next = None;
        let (mut over, mut late) = (BTreeSet::new(), Vec::new());
        for (action, sent) in lie {
            let Told { standing, lead, .. } = self.staff.told(&action)?;
            if standing == Standing::Over {
                over.insert(action);
                continue;
            }
            if told.contains(&sent.id) {
                continue;
            }
            let due = Timestamp::from(sent.at) + OVERDUE;
            match due > now {
                true => self.next = Some(self.next.map_or(due, |next| next.min(due))),
                false => late.push((action, sent, lead)),
            }
        }
        if !over.is_empty() {
            self.sends.end_at(&over)?;
        }
        let askers = self.sends.askers(late.iter().map(|(_, sent, _)| sent))?;
        let tells = late.into_iter().map(|(action, sent, lead)| {
            told.insert(sent.id);
            let (id, from) = (sent.id, called(sent.sender_name()));
            let since = Minute(sent.at.into());
            let (to, text) = match askers.get(&id) {
                Some(asker) => (
                    asker.clone(),
                    format!(
                        "{id} from {from} answers what you asked from {action}, where nobody works since: `co msg show {id}`."
                    ),
                ),
                None => {
                    // The words open to a lead of the task alone: the role reaches those of every other task.
                    let words = lead.as_ref().map(|_| Owed::from(&sent).to_string());
                    let text = format!(
                        "Nobody works on {action}, and {id} from {from} waits there since {since} UTC. Who takes it on reads \
                         it then.{}",
                        words.unwrap_or_default()
                    );
                    (lead.unwrap_or_else(|| TEAM_LEAD.to_owned()), text)
                }
            };
            Tell::notice(to, text, Wake::Now)
        });
        Ok(tells.collect())
    }
}
