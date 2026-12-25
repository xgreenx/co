//! `msg.held`: the watcher's word of the owner's hold, and of its lift, to the members. The ask carries nothing: the
//! daemon reads the roster for which word is due, and the log for whether it went out, so each hold and each lift is
//! told once and a caller posts no text of its own as `co-watch`.

use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex};

use co_core::company::OWNER;
use co_core::{At, Clock, MANAGER, Refusal, TEAM_LEAD, Whole as _};
use co_store::called::called;
use co_store::roster::Roster;
use co_store::store::ReadStore;
use jiff::Timestamp;

use crate::answer::{Answer, Asking};
use crate::envelope::{HeldRoute, Told};
use crate::members::Staff;
use crate::messages::record::Wake;
use crate::messages::room::Room;
use crate::messages::{HELD, LIFTED, WatcherNotice, held_but, tells_hold};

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
    pub store: Arc<ReadStore>,
    /// Which members run now.
    pub present: Arc<dyn Present>,
    /// The daemon's clock.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// One ask at a time: no other route logs the watcher's word of a hold, so the log's answer stays true until the
    /// post.
    pub turn: Mutex<()>,
}

impl Answer<HeldRoute> for HoldNotices {
    /// Tells the members for a manager or a team lead, who knows it already.
    fn answer(&self, asking: &Asking, (): ()) -> Result<Option<Told>, Refusal> {
        let reach = self.staff.reach()?;
        let me = asking.member.as_str();
        if !reach
            .directory
            .held_by(me)
            .any(|role| role == MANAGER || role == TEAM_LEAD)
        {
            return Err(Refusal::new(format!(
                "the word of {OWNER}'s hold belongs to the {} or a {}",
                called(MANAGER),
                called(TEAM_LEAD)
            )));
        }
        self.tell(Some(me))
    }
}

impl HoldNotices {
    /// Under a hold, tells it, with the rows it lets go on, to every live member and each member a wake runs for; after
    /// the lift, tells it to every live member and each one told of a hold; never the member with session `knows`. None
    /// when this word is the last the watcher gave of the hold, or reaches no one.
    pub fn tell(&self, knows: Option<&str>) -> Result<Option<Told>, Refusal> {
        let now: At = self.clock.now().into();
        let reach = self.staff.reach()?;
        let roster =
            Roster::of(&*self.store).map_err(|e| Refusal::new(format!("the daemon cannot read the roster: {e}")))?;
        let held_at = roster
            .last_held()
            .ok_or_else(|| Refusal::new(format!("{OWNER} has held no work to tell of")))?;
        // A notice is logged to the second and a hold to the microsecond: one told in the hold's own second counts.
        let since = At::from(Timestamp::from(held_at));
        let text = match &roster.hold {
            None => LIFTED.clone(),
            Some(hold) if hold.of_every_turn() => HELD.clone(),
            Some(hold) => held_but(&hold.except),
        };
        let held = roster.hold.is_some();
        let unread = |e: &dyn fmt::Display| Refusal::new(format!("the daemon cannot read its log: {e}"));
        let turn = self.turn.lock().whole();
        let lines = self.room.read(|mailroom| mailroom.watcher_lines(since));
        let told = lines.heard().map_err(|e| unread(&e))?;
        let last = lines
            .last(|said| tells_hold(said) || said == *LIFTED)
            .map_err(|e| unread(&e))?;
        if last.as_deref() == Some(text.as_str()) {
            return Ok(None);
        }
        let members: BTreeSet<String> = reach.directory.roles.values().flatten().cloned().collect();
        let live = self.present.live(&members)?;
        // Under a hold a wake may have read its messages, and a session may have ended: the lift reaches both.
        let more: HashSet<String> = match held {
            true => self.present.wakes()?.into_iter().collect(),
            false => told
                .iter()
                .filter(|(said, _)| tells_hold(said))
                .flat_map(|(_, heard)| heard.iter().cloned())
                .collect(),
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
            text,
            at: now,
            wake: Wake::Now,
        };
        let sent = notice.post(&self.room, &reach.directory)?;
        drop(turn);
        Ok(Some(Told { address, sent }))
    }
}

/// The address of a notice to more than one member.
const EVERY_LIVE: &str = "every live member";
