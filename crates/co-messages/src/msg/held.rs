//! `msg.held`: the watcher's word of the owner's hold, and of its lift, to the members. The ask carries nothing: the
//! daemon reads the roster for which word is due, and the log for whether it went out, so each hold and each lift is
//! told once and a caller posts no text of its own as `co-watch`.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashSet,
    },
    fmt,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    Clock,
    MANAGER,
    Refusal,
    TEAM_LEAD,
    Whole as _,
    company::OWNER,
};
use co_store::{
    called::called,
    roster::{
        Directory,
        Except,
        Hold,
        InHand,
        Roster,
    },
    store::ReadStore,
    task::Tasks as _,
};
use jiff::Timestamp;

use crate::{
    answer::{
        Answer,
        Asking,
    },
    envelope::{
        HeldRoute,
        Told,
    },
    members::Staff,
    messages::{
        HoldWords as _,
        LIFTED,
        WatcherNotice,
        lets_go,
        record::Wake,
        room::Room,
        tells_hold,
    },
};

/// Which members run now, as their session records and the watcher's state say.
pub trait Present: Send + Sync {
    /// Of `members`, those a live Claude session runs.
    fn live(&self, members: &BTreeSet<String>) -> Result<BTreeSet<String>, Refusal>;
    /// The members a watcher's wake runs for.
    fn wakes(&self) -> Result<BTreeSet<String>, Refusal>;
}

/// Which members have a row to work on.
pub trait HaveRows: Send + Sync {
    /// The sessions of those with a row of their own that they can work on now, or an open pull request.
    fn with_rows(&self) -> Result<BTreeSet<String>, Refusal>;
    /// The rows and requests that each member of the staff has in hand, by its session.
    fn in_hand(&self) -> Result<BTreeMap<String, InHand>, Refusal>;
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
    /// Which members have a row to work on.
    pub rows: Arc<dyn HaveRows>,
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
    /// lift, tells it to every live member and each one told of a hold; never the member with session `knows`. The lift
    /// prompts those alone that have work to go on with: the others read it with the next message that does. A hold
    /// said again with another list tells only the members with a row that it starts or stops: to the others nothing
    /// changes, and a take reads the list itself. None when this word is the last the watcher gave of the hold, or
    /// reaches no one.
    pub fn tell(&self, knows: Option<&str>) -> Result<Option<Told>, Refusal> {
        let now: At = self.clock.now().into();
        let reach = self.staff.reach()?;
        let roster = self.store.roster().map_err(|e| {
            Refusal::new(format!("the daemon cannot read the roster: {e}"))
        })?;
        let held_at = roster.last_held().ok_or_else(|| {
            Refusal::new(format!("{OWNER} has held no work to tell of"))
        })?;
        // A notice is logged to the second and a hold to the microsecond: one told in the hold's own second counts.
        let since = At::from(Timestamp::from(held_at));
        let text = roster
            .hold
            .as_ref()
            .map_or_else(|| LIFTED.clone(), |hold| hold.except.held());
        let held = roster.hold.is_some();
        let unread = |e: &dyn fmt::Display| {
            Refusal::new(format!("the daemon cannot read its log: {e}"))
        };
        let turn = self.turn.lock().whole();
        let lines = self.room.read(|mailroom| mailroom.watcher_lines(since));
        let told = lines.heard().map_err(|e| unread(&e))?;
        let last = lines
            .last(|said| tells_hold(said) || said == *LIFTED)
            .map_err(|e| unread(&e))?;
        // What the members heard last, where that hold still stands.
        let before = last.as_deref().and_then(|last| roster.heard_of(last));
        let stands = roster.hold.as_ref().map(|hold| &hold.except);
        if last.as_deref() == Some(text.as_str()) || before.is_some() && before == stands
        {
            return Ok(None);
        }
        let members: BTreeSet<String> =
            reach.directory.roles.values().flatten().cloned().collect();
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
            .filter(|member| {
                (live.contains(*member) || more.contains(*member))
                    && Some(member.as_str()) != knows
            })
            .cloned()
            .collect();
        let post = |to: Vec<String>,
                    many: &str,
                    text: String,
                    wake: Wake|
         -> Result<Option<Told>, Refusal> {
            let address = match to.as_slice() {
                [] => return Ok(None),
                [one] => one.clone(),
                _ => many.to_owned(),
            };
            let notice = WatcherNotice {
                address: address.clone(),
                to,
                text,
                at: now,
                wake,
            };
            let sent = notice.post(&self.room, &reach.directory)?;
            Ok(Some(Told { address, sent }))
        };
        let told = match (&roster.hold, before) {
            // Members end their turns on a stop of every turn, so a list after one is news to each.
            (Some(hold), Some(before)) if !hold.of_every_turn() && !before.is_empty() => {
                let (changed, rows) =
                    self.changed(&reach.directory, &hear, before, hold)?;
                // Rows that go on beside the others are told by their names alone.
                let text = match before.within(&hold.except) {
                    true => rows.let_go(),
                    false => text,
                };
                post(changed.into_iter().collect(), CHANGED, text, Wake::Now)?
            }
            (Some(_), _) => post(hear, EVERY_LIVE, text, Wake::Now)?,
            (None, _) => {
                let (at_work, others) = self.at_work(hear);
                let prompted = post(at_work, AT_WORK, text.clone(), Wake::Now)?;
                let riding = post(others, WITH_THE_NEXT, text, Wake::Ride)?;
                prompted.or(riding)
            }
        };
        drop(turn);
        Ok(told)
    }

    /// Of `members`, those with work to go on with, a row, a request or an ask that they owe an answer to, and the others.
    /// Where the rows do not read, each may have work.
    fn at_work(&self, members: Vec<String>) -> (Vec<String>, Vec<String>) {
        let mut busy = match self.rows.with_rows() {
            Ok(busy) => busy,
            Err(error) => {
                tracing::warn!(%error, "co daemon: who has a row to go on with did not read, so the lift prompts everybody");
                return (members, Vec::new());
            }
        };
        self.room.read(|mailroom| {
            let asks = mailroom.open_asks().into_iter();
            busy.extend(asks.map(|(member, _)| member.to_owned()));
        });
        members
            .into_iter()
            .partition(|member| busy.contains(member))
    }

    /// Those of `members` that own an open row which `before` held and `hold` lets go on, or the other way round, and those
    /// rows.
    fn changed(
        &self,
        directory: &Directory,
        members: &[String],
        before: &Except,
        hold: &Hold,
    ) -> Result<(BTreeSet<String>, Except), Refusal> {
        let (mut changed, mut rows) = (BTreeSet::new(), BTreeSet::new());
        for task in self
            .store
            .tasks()?
            .tasks
            .into_iter()
            .filter(|task| task.open())
        {
            for row in self.store.plan(&task.id)?.open_rows() {
                if before.lets(&task.id, row.id()) == hold.holds(&task.id, row.id()) {
                    let owners: Vec<&String> = members
                        .iter()
                        .filter(|member| row.owned_by(directory.label(member)))
                        .collect();
                    if !owners.is_empty() {
                        rows.insert(format!("{}/{}", task.id, row.id()));
                    }
                    changed.extend(owners.into_iter().cloned());
                }
            }
        }
        Ok((changed, rows.into()))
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
        let mut lists =
            stands.chain(self.ended_holds.iter().rev().map(|ended| &ended.except));
        match lets_go(last) {
            Some(rows) => {
                let holds = |list: &&Except| rows.within(list);
                lists
                    .skip_while(|list| !holds(list))
                    .take_while(holds)
                    .last()
            }
            None => lists.find(|list| list.held() == last),
        }
    }
}

/// The address of a notice to more than one member.
const EVERY_LIVE: &str = "every live member";
/// The address of a lift's notice to more than one member that it prompts.
const AT_WORK: &str =
    "each member with work to go on with; the others read it with their next message";
/// The address of a lift's notice to more than one member without work.
const WITH_THE_NEXT: &str = "each member without work, with its next message";
/// The address of a changed hold's notice to more than one member that it gives or takes a row.
const CHANGED: &str = "each member whose rows it changes";
