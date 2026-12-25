//! What a member whose turn ends left with nobody, as the daemon answers it.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};

use co_core::{CompanyRoles, Home, MANAGER, Refusal, TEAM_LEAD, TaskId, Whole as _};
use co_messages::answer::{Answer, Asking};
use co_messages::messages::room::Room;
use co_review::at_rest::{AtRest, RestRoute, Unheld};
use co_review::free::FreeRow;
use co_run::Runs;
use co_store::roster::{Member, Roster};
use co_store::store::Store;
use jiff::{SignedDuration, Timestamp};

use super::pressing::LiveLooks;
use crate::cmd::msg::asking::asks;

/// So long nothing already said to a member is said again: what held its row may be another thing by then.
const SAID: SignedDuration = SignedDuration::from_hours(1);

/// Tells a member whose turn ends what it left with nobody.
pub struct Rests {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
    /// The tasks and the roster.
    pub store: Arc<Store>,
    /// The messages and the questions.
    pub room: Arc<Room>,
    /// Whose folder of runs is the queue.
    pub home: Home,
    /// What each member heard last, and when.
    pub said: Mutex<HashMap<String, Said>>,
}

/// What a member heard: no message a second time, and a row again only after [`SAID`].
#[derive(Default)]
pub struct Said {
    unheld: Option<Unheld>,
    rows: HashMap<(String, String), Timestamp>,
}

impl Said {
    /// What of `rest` is new to the member at `now`, which counts as said from here on.
    fn new_in(&mut self, rest: AtRest, now: Timestamp) -> AtRest {
        self.rows.retain(|_, at| now.duration_since(*at) < SAID);
        let unheld = rest.unheld.filter(|one| self.unheld.as_ref() != Some(one));
        if unheld.is_some() {
            self.unheld.clone_from(&unheld);
        }
        let new = |row: &(String, String)| !self.rows.contains_key(row);
        let key = |one: &FreeRow| (one.task.clone(), one.row.id().to_owned());
        let rows: Vec<_> = rest.rows.into_iter().filter(|one| new(&key(one))).collect();
        self.rows.extend(rows.iter().map(|one| (key(one), now)));
        AtRest { unheld, rows }
    }
}

impl Rests {
    /// The last message of `member`, where it asks a lead or a manager something and none of those has to answer it, or
    /// wrote to the member since.
    fn unheld(&self, member: &Member, roster: &Roster) -> Result<Option<Unheld>, Refusal> {
        let session = member.session.as_str();
        let last = self
            .room
            .read(|mailroom| mailroom.traffic().sent(session).last().and_then(|id| mailroom.line(id)));
        let Some(line) = last else {
            return Ok(None);
        };
        let sent = line.message()?;
        if sent.asks_answer() || sent.meeting.is_some() || !asks(&sent.text) {
            return Ok(None);
        }
        let decides = |one: &&Member| one.role == MANAGER || CompanyRoles::position_of(&one.role) == TEAM_LEAD;
        let mut leads = sent.to.iter().filter_map(|to| roster.by_session(to)).filter(decides);
        let quiet = |lead: &&Member| {
            self.room.read(|mailroom| {
                let traffic = mailroom.traffic();
                let mut since = traffic.sent(&lead.session).filter(|id| *id > sent.id);
                !mailroom.owes(&lead.session, session) && !since.any(|id| traffic.received(session, id))
            })
        };
        let to = leads.find(quiet).map(|lead| lead.name.clone());
        Ok(to.map(|to| Unheld { id: sent.id, to }))
    }

    /// The tasks whose rows of `member` something moves on: a run of its own that waits or goes on, or an open question
    /// it asked. None where a run of its own names no task, which may be for any of them.
    fn moved(&self, member: &Member) -> Result<Option<BTreeSet<TaskId>>, Refusal> {
        let queued = Runs::home(&self.home)
            .and_then(|runs| runs.queued(&member.name))
            .map_err(|error| Refusal::new(format!("the runs do not read: {error}")))?;
        let Some(mut moved) = queued.into_iter().collect::<Option<BTreeSet<TaskId>>>() else {
            return Ok(None);
        };
        self.room.read(|mailroom| {
            let open = mailroom.questions().open().map(|open| &open.question);
            let asked = open.filter(|question| question.asker == member.session);
            moved.extend(asked.map(|question| question.about.task.clone()));
        });
        Ok(Some(moved))
    }

    /// The rows of `member` that nothing moves on.
    fn rows(&self, member: &Member, roster: &Roster) -> Result<Vec<FreeRow>, Refusal> {
        match self.moved(member)? {
            Some(moved) => Ok(self.looks.company().standing_still(member, roster, &moved)?),
            None => Ok(Vec::new()),
        }
    }
}

impl Answer<RestRoute> for Rests {
    fn answer(&self, asking: &Asking, (): ()) -> Result<Option<String>, Refusal> {
        let session = asking.member.as_str();
        let roster = Roster::of(&**self.store.reading())?;
        let Some(member) = roster.by_session(session) else {
            return Ok(None);
        };
        // Whoever owes it an answer moves it on.
        let rows = match self.room.read(|mailroom| mailroom.awaits(session)) {
            true => Vec::new(),
            false => self.rows(member, &roster).unwrap_or_else(|error| {
                tracing::warn!(%error, member = member.name, "what a member's rows wait for was not read");
                Vec::new()
            }),
        };
        let rest = AtRest {
            unheld: self.unheld(member, &roster)?,
            rows,
        };
        let mut said = self.said.lock().whole();
        let rest = said
            .entry(session.to_owned())
            .or_default()
            .new_in(rest, Timestamp::now());
        drop(said);
        Ok((!rest.is_empty()).then(|| rest.to_string()))
    }
}
