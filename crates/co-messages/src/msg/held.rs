//! `msg.held`: the watcher's word of the owner's hold, and of its lift, to the members, as Python's `co staff hold` and
//! `co staff lift` post it. The ask carries nothing: the daemon reads the roster for which word is due, and the log for
//! whether it went out, so each hold and each lift is told once and a caller posts no text of its own as `co-watch`.

use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use co_core::company::OWNER;
use co_core::{At, Clock, MANAGER, Refusal};
use co_store::called::called;
use co_store::roster::Roster;
use co_store::store::Store;
use jiff::Timestamp;

use crate::answer::{Answer, Asking};
use crate::envelope::{HeldRoute, Told};
use crate::members::Staff;
use crate::messages::record::Wake;
use crate::messages::room::Room;
use crate::messages::{HELD, LIFTED, WatcherNotice};

/// Which members run now, as their session records and the watcher's state say.
pub trait Present: Send + Sync {
    /// Of `members`, those a live Claude session runs.
    fn live(&self, members: &BTreeSet<String>) -> Result<BTreeSet<String>, Refusal>;
    /// The members a watcher's wake runs for.
    fn wakes(&self) -> Result<BTreeSet<String>, Refusal>;
}

/// `msg.held`'s answer, over the daemon's mailroom, the store's roster and the members' sessions.
pub struct HoldNotices {
    /// The daemon's mailroom.
    pub room: Arc<Room>,
    /// Who the members are, and which of them manage.
    pub staff: Arc<dyn Staff>,
    /// The store whose roster holds the owner's hold.
    pub store: Arc<Store>,
    /// Which members run now.
    pub present: Arc<dyn Present>,
    /// The daemon's clock.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// One ask at a time: no other route logs the watcher's word of a hold, so the log's answer stays true until the
    /// post.
    pub turn: Mutex<()>,
}

impl Answer<HeldRoute> for HoldNotices {
    /// Tells the members for a manager, who knows it already.
    fn answer(&self, asking: &Asking, (): ()) -> Result<Option<Told>, Refusal> {
        let reach = self.staff.reach()?;
        let me = asking.member.as_str();
        if !reach
            .directory
            .roles
            .get(MANAGER)
            .is_some_and(|managers| managers.contains(me))
        {
            return Err(Refusal::new(format!(
                "the word of {OWNER}'s hold belongs to the {}",
                called(MANAGER)
            )));
        }
        self.tell(Some(me))
    }
}

impl HoldNotices {
    /// Under a hold, tells it to every live member and each member a wake runs for; after the lift, tells it to every
    /// live member and each one told of the hold; never the member with session `knows`. None when this word went out
    /// already or reaches no one.
    pub fn tell(&self, knows: Option<&str>) -> Result<Option<Told>, Refusal> {
        let now: At = self.clock.now().into();
        let reach = self.staff.reach()?;
        let roster =
            Roster::of(&self.store).map_err(|e| Refusal::new(format!("the daemon cannot read the roster: {e}")))?;
        let held_at = roster
            .last_held()
            .ok_or_else(|| Refusal::new(format!("{OWNER} has held no work to tell of")))?;
        // A notice is logged to the second and a hold to the microsecond: one told in the hold's own second counts.
        let since = At::from(Timestamp::from(held_at));
        let held = roster.hold.is_some();
        let text: &str = if held { &HELD } else { &LIFTED };
        let unread = |e: &dyn fmt::Display| Refusal::new(format!("the daemon cannot read its log: {e}"));
        // The whole log is read outside the mailroom's lock: the read takes seconds, which every send would wait out.
        let turn = self.turn.lock().unwrap_or_else(PoisonError::into_inner);
        let told = self
            .room
            .read(|mailroom| mailroom.written())
            .told(since)
            .map_err(|e| unread(&e))?;
        if told.contains_key(text) {
            return Ok(None);
        }
        let members: BTreeSet<String> = reach.directory.roles.values().flatten().cloned().collect();
        let live = self.present.live(&members)?;
        // Under a hold a wake may have read its messages, and a session may have ended: the lift reaches both.
        let more: HashSet<String> = match held {
            true => self.present.wakes()?.into_iter().collect(),
            false => told.get(HELD.as_str()).cloned().unwrap_or_default(),
        };
        let hear: Vec<String> = members
            .iter()
            .filter(|member| (live.contains(*member) || more.contains(*member)) && Some(member.as_str()) != knows)
            .cloned()
            .collect();
        let address = match hear.as_slice() {
            [] => return Ok(None),
            [one] => one.clone(),
            _ => EVERY_LIVE.to_owned(),
        };
        let notice = WatcherNotice {
            address: address.clone(),
            to: hear,
            text: text.to_owned(),
            at: now,
            wake: Wake::Now,
        };
        let sent = notice
            .post(&self.room, &reach.directory)
            .map_err(|e| Refusal::new(e.to_string()))?;
        drop(turn);
        Ok(Some(Told { address, sent }))
    }
}

/// The address of a notice to more than one member, as Python's `notice` logs it.
const EVERY_LIVE: &str = "every live member";
