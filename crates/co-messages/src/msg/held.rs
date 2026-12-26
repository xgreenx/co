//! `msg.held`: the watcher's word of the owner's hold, and of its lift, to the members. The ask carries nothing: the
//! daemon reads the roster for which word is due, and the log for whether it went out, so each hold and each lift is
//! told once and a caller posts no text of its own as `co-watch`.

use std::collections::{BTreeSet, HashSet};
use std::fmt;
use std::sync::{Arc, Mutex};

use co_core::company::OWNER;
use co_core::{At, Clock, MANAGER, Refusal, TEAM_LEAD, Whole as _};
use co_store::Plan;
use co_store::called::called;
use co_store::roster::{Directory, Except, Hold, Roster};
use co_store::store::ReadStore;
use co_store::task::{TaskFile, Tasks as _};
use jiff::Timestamp;

use crate::answer::{Answer, Asking};
use crate::envelope::{HeldRoute, Told};
use crate::members::Staff;
use crate::messages::record::Wake;
use crate::messages::room::Room;
use crate::messages::{HELD, LIFTED, WatcherNotice, held_but, let_go, lets_go, tells_hold};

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
    /// Under a hold, tells it, with what it lets go on, to every live member and each member a wake runs for; after the
    /// lift, tells it to every live member and each one told of a hold; never the member with session `knows`. A hold
    /// said again with another list prompts only the members with a row that it starts or stops; the others hear it with
    /// their next work. None when this word is the last the watcher gave of the hold, or reaches no one.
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
        let text = roster
            .hold
            .as_ref()
            .map_or_else(|| LIFTED.clone(), |hold| word(&hold.except));
        let held = roster.hold.is_some();
        let unread = |e: &dyn fmt::Display| Refusal::new(format!("the daemon cannot read its log: {e}"));
        let turn = self.turn.lock().whole();
        let lines = self.room.read(|mailroom| mailroom.watcher_lines(since));
        let told = lines.heard().map_err(|e| unread(&e))?;
        let last = lines
            .last(|said| tells_hold(said) || said == *LIFTED)
            .map_err(|e| unread(&e))?;
        // What the members heard last, where that hold still stands.
        let before = last.as_deref().and_then(|last| roster.heard_of(last));
        let stands = roster.hold.as_ref().map(|hold| &hold.except);
        if last.as_deref() == Some(text.as_str()) || before.is_some() && before == stands {
            return Ok(None);
        }
        // Rows that go on beside the others are told by their names alone.
        let text = match (before, stands) {
            (Some(before), Some(stands)) if !before.is_empty() && before.within(stands) => {
                let_go(&stands.beside(before))
            }
            _ => text,
        };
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
        let post = |to: Vec<String>, many: &str, wake: Wake| -> Result<Option<Told>, Refusal> {
            let address = match to.as_slice() {
                [] => return Ok(None),
                [one] => one.clone(),
                _ => many.to_owned(),
            };
            let notice = WatcherNotice {
                address: address.clone(),
                to,
                text: text.clone(),
                at: now,
                wake,
            };
            let sent = notice.post(&self.room, &reach.directory)?;
            Ok(Some(Told {
                address,
                sent,
                later: None,
            }))
        };
        let told = match (&roster.hold, before) {
            // Members end their turns on a stop of every turn, so a list after one is news to each.
            (Some(hold), Some(before)) if !hold.of_every_turn() && !before.is_empty() => {
                let changed = self.changed(&reach.directory, &hear, before, hold)?;
                let (changed, others) = hear.into_iter().partition(|member| changed.contains(member));
                // Those whose work it changes first: a daemon that ends between the two leaves out no one who must act.
                let changed = post(changed, CHANGED, Wake::Now)?;
                let others = post(others, EVERY_LIVE, Wake::Ride)?;
                match changed {
                    Some(changed) => Some(Told {
                        later: others.map(|others| others.sent),
                        ..changed
                    }),
                    None => others,
                }
            }
            _ => post(hear, EVERY_LIVE, Wake::Now)?,
        };
        drop(turn);
        Ok(told)
    }

    /// Those of `members` that own an open row which `before` held and `hold` lets go on, or the other way round.
    fn changed(
        &self,
        directory: &Directory,
        members: &[String],
        before: &Except,
        hold: &Hold,
    ) -> Result<BTreeSet<String>, Refusal> {
        let mut changed = BTreeSet::new();
        for task in self.store.tasks()?.tasks.into_iter().filter(|task| task.open()) {
            let plan = self.store.text(&task.id, TaskFile::Plan)?;
            for row in Plan::from(plan.as_str()).open_rows() {
                if before.lets(&task.id, row.id()) == hold.holds(&task.id, row.id()) {
                    let owners = members.iter().filter(|member| row.owned_by(directory.label(member)));
                    changed.extend(owners.cloned());
                }
            }
        }
        Ok(changed)
    }
}

/// What a word of the watcher's told of the holds.
trait Heard {
    /// What went on by the watcher's word `last`: the rows and tasks of the newest list it tells, or, of one that let rows go
    /// on beside others, those of the first list that held them all.
    fn heard_of(&self, last: &str) -> Option<&Except>;
}

impl Heard for Roster {
    fn heard_of(&self, last: &str) -> Option<&Except> {
        let stands = self.hold.iter().map(|hold| &hold.except);
        let mut lists = stands.chain(self.ended_holds.iter().rev().map(|ended| &ended.except));
        match lets_go(last) {
            Some(rows) => {
                let holds = |list: &&Except| rows.within(list);
                lists.skip_while(|list| !holds(list)).take_while(holds).last()
            }
            None => lists.find(|list| word(list) == last),
        }
    }
}

/// The watcher's word of a hold that lets `except` go on.
fn word(except: &Except) -> String {
    match except.is_empty() {
        true => HELD.clone(),
        false => held_but(except),
    }
}

/// The address of a notice to more than one member.
const EVERY_LIVE: &str = "every live member";
/// The address of a changed hold's notice to more than one member that it gives or takes a row.
const CHANGED: &str = "each member whose rows it changes";
