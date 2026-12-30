//! What waits at an action nobody works on: a member at rest that has the row hears at once that it waits there, the lead
//! of its task hears of a member's ask that waits long and who asked of an answer, and once the action is over the sender of
//! an ask hears that nobody answered it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Minute,
    Presence,
    TEAM_LEAD,
    WATCHER,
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
    action::{
        Act,
        Action,
    },
    called::called,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    duty::{
        Duty,
        News,
        Tell,
        To,
        news::{
            Bell,
            CountNews,
        },
    },
    unbegun::Attendance,
};

/// How long the duty sleeps while nothing waits at such an action.
const IDLE: Duration = Duration::from_secs(24 * 60 * 60);

/// How soon it looks again whether a member at work that has such a row is at rest.
const LOOK: Duration = Duration::from_secs(60);

/// The duty.
pub struct PieceAsks<A> {
    /// The room the messages lie in, and what tells their senders.
    pub sends: WatcherSends,
    /// How an action stands.
    pub staff: Arc<dyn Staff>,
    /// The tasks, which hold what each member wrote.
    pub tasks: Arc<dyn Owing>,
    /// What each member does now.
    pub attendance: A,
    /// Rings where something waits at a research that nobody works on: a free chat goes on with it.
    pub offers: Bell,
    /// When the next message waits long or a member may be at rest, as the last pass saw it.
    pub next: Option<Timestamp>,
}

/// The messages that somebody heard of.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "Kept")]
pub struct PieceAsksTold {
    /// Those that a lead or who asked heard of.
    told: BTreeSet<MessageId>,
    /// Those that the member who has their row heard of.
    rung: BTreeSet<MessageId>,
    /// Whether the open asks that lay with members went to their pieces, once.
    moved: bool,
}

/// The record as a file holds it.
#[derive(Deserialize)]
#[serde(untagged)]
enum Kept {
    /// What a lead or who asked heard of, as an earlier version wrote it.
    Told(BTreeSet<MessageId>),
    /// All of it.
    Whole {
        told: BTreeSet<MessageId>,
        rung: BTreeSet<MessageId>,
        moved: bool,
    },
}

impl From<Kept> for PieceAsksTold {
    fn from(kept: Kept) -> PieceAsksTold {
        match kept {
            Kept::Told(told) => PieceAsksTold {
                told,
                rung: BTreeSet::new(),
                moved: false,
            },
            Kept::Whole { told, rung, moved } => PieceAsksTold { told, rung, moved },
        }
    }
}

impl<A: Attendance> PieceAsks<A> {
    /// The word to each member at rest that has a row where something of `lie` waits which it did not hear of, by `rung`: it
    /// went to another conversation. One at work hears of it once it rests.
    fn rings(
        &mut self,
        lie: &[(Action, Sent)],
        rung: &mut BTreeSet<MessageId>,
        now: Timestamp,
    ) -> Result<Vec<Tell>, NoticeError> {
        let mut waits: BTreeMap<(String, &Action), Vec<MessageId>> = BTreeMap::new();
        self.sends.room.read(|mailroom| {
            for (action, sent) in lie.iter().filter(|(_, sent)| !rung.contains(&sent.id))
            {
                if matches!(action.act, Act::Work(_))
                    && let Some(member) = mailroom.holder(action)
                {
                    let ids = waits.entry((member.to_owned(), action)).or_default();
                    ids.push(sent.id);
                }
            }
        });
        if waits.is_empty() {
            return Ok(Vec::new());
        }
        let staff = self.attendance.rows()?;
        let mut tells = Vec::new();
        for ((member, action), ids) in waits {
            let Act::Work(row) = &action.act else {
                continue;
            };
            let state = staff.iter().find(|one| one.session == member);
            match state.map(|one| one.state) {
                // Nobody hears where the member is off or gone: whoever takes the row reads it.
                None | Some(Presence::Off) => continue,
                Some(Presence::Working | Presence::Stuck) => {
                    self.looks_at(now + LOOK);
                    continue;
                }
                Some(_) => {}
            }
            let what = match ids.len() {
                1 => "A message waits".to_owned(),
                many => format!("{many} messages wait"),
            };
            let text = format!(
                "{what} at {row}, which you have: `co take {} {}` goes on there and brings what waits.",
                row.task, row.row
            );
            tells.push(Tell::notice(
                To::called(member, action.clone()),
                text,
                Wake::Now,
            ));
            rung.extend(ids);
        }
        Ok(tells)
    }

    /// Has the next pass run at `at` at the latest.
    fn looks_at(&mut self, at: Timestamp) {
        self.next = Some(self.next.map_or(at, |next| next.min(at)));
    }
}

impl<A: Attendance> Duty for PieceAsks<A> {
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
        PieceAsksTold { told, rung, moved }: &mut PieceAsksTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, NoticeError> {
        // An ask whose act was done is no unanswered one, though that act ended the action too.
        self.sends.take_acted(&*self.tasks)?;
        if !*moved && self.sends.room.read(Mailroom::knows_runners) {
            self.sends.move_to_pieces()?;
            *moved = true;
        }
        let unrun = |mailroom: &Mailroom| -> Vec<(Action, Sent)> {
            let unrun = mailroom.unrun().into_iter();
            unrun.map(|(action, sent)| (action, sent.clone())).collect()
        };
        let lie = self.sends.room.read(unrun);
        for heard in [&mut *told, &mut *rung] {
            heard.retain(|id| lie.iter().any(|(_, sent)| sent.id == *id));
        }
        self.next = None;
        let rings = self.rings(&lie, rung, now)?;
        let (mut over, mut late) = (BTreeSet::new(), Vec::new());
        let mut is_offered = false;
        for (action, sent) in lie {
            let Told { standing, lead, .. } = self.staff.told(&action)?;
            if standing == Standing::Over {
                over.insert(action);
                continue;
            }
            is_offered |= matches!(action.act, Act::Research(_));
            // Whoever goes on with the action reads the watcher's own: no lead has to find somebody for it.
            if told.contains(&sent.id) || sent.sender == WATCHER {
                continue;
            }
            let due = Timestamp::from(sent.at) + OVERDUE;
            match due > now {
                true => self.looks_at(due),
                false => late.push((action, sent, lead)),
            }
        }
        if !over.is_empty() {
            self.sends.end_at(&over)?;
        }
        // Behind the end of those that are over: no chat gives up its place for one.
        if is_offered {
            self.offers.ring();
        }
        let askers = self.sends.askers(late.iter().map(|(_, sent, _)| sent))?;
        let directory = self.staff.reach()?.directory;
        let tells = late.into_iter().map(|(action, sent, lead)| {
            told.insert(sent.id);
            let (id, from) = (sent.id, called(sent.sender_name()));
            let since = Minute(sent.at.into());
            let (to, text) = match askers.get(&id) {
                Some(asker) => (
                    asker.clone(),
                    format!(
                        "{id} from {from} answers what {} asked from {action}, where nobody works since: `co msg show {id}`.",
                        directory.label(asker)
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
            // It names the action, and is for whom it goes to.
            Tell::notice(to, text, Wake::Now)
        });
        Ok(rings.into_iter().chain(tells).collect())
    }
}
