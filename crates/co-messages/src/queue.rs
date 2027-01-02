//! A member's queue: the messages it has not read and the closed tasks it owes its answer on what it learned, which it
//! resolves before a forward step, the asks it owes an answer, which it resolves before its turn ends, and how it
//! resolves an ask.

use std::{
    convert::Infallible,
    fmt,
    path::PathBuf,
    str::FromStr,
};

use co_core::{
    At,
    MemberName,
    PullRequestRef,
    Refusal,
    TaskId,
    daemon::Route,
};
use co_store::{
    Mover,
    called::called,
    order::Subtask,
    roster::Directory,
    stamp::UtcDay as _,
};
use jiff::{
    Timestamp,
    ToSpan as _,
    civil::Date,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    envelope::{
        AnsweredBy,
        MessageId,
        SentTo,
    },
    files::Picked,
    messages::{
        record::{
            MergeLine,
            PrHold,
            Until,
            Wake,
        },
        self_merges::StartedMerge,
    },
    msg::acted::{
        Acts,
        Named,
        OwedAct,
    },
};

/// One open item in a member's queue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Item {
    /// A message to the member that owes its answer: answering it, handing it on or parking it clears the item.
    Ask {
        /// The message.
        id: MessageId,
        /// Its sender, by name.
        from: MemberName,
        /// When it was sent.
        at: At,
        /// The review that answers it, when one pull request's does.
        review: Option<ReviewAsk>,
        /// What it names that the member has not written on yet, once it wrote on another part of it.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        left: Vec<Named>,
    },
    /// A message to the member that it has not read: reading it clears the item.
    Unread {
        /// The message.
        id: MessageId,
        /// Its sender, by name, as `co msg inbox` names it: a member, the watcher or the owner's panel.
        from: MemberName,
        /// When it was sent.
        at: At,
        /// When it reaches the member's session: at once, or with its next wake.
        wake: Wake,
        /// Whether it asks for nothing ([`Sent::quiet`](crate::messages::record::Sent::quiet)), so it is shown and
        /// holds nothing back.
        #[serde(default)]
        quiet: bool,
        /// The transcript that holds it, in a request whose answer is not written there yet; none for a message that
        /// has not landed.
        landed: Option<PathBuf>,
    },
    /// A closed task the member has not said yet what it learned on: `co memory learned`, with a note or `nothing`,
    /// clears the item.
    Learned {
        /// The task.
        task: TaskId,
    },
}

impl Item {
    /// Whether it refuses the member's forward step: a closed task's owed answer, and an unread message but a quiet one.
    /// An ask the member read refuses none.
    pub fn holds_a_step(&self) -> bool {
        match self {
            Item::Ask { .. } => false,
            Item::Unread { quiet, .. } => !quiet,
            Item::Learned { .. } => true,
        }
    }

    /// Whether it keeps the member's turn from ending: an ask, and what refuses a step, but for a line that rides, which
    /// waits for the session's next wake.
    pub fn holds_a_turn(&self) -> bool {
        match self {
            Item::Ask { .. } => true,
            Item::Unread {
                wake: Wake::Ride, ..
            } => false,
            Item::Unread { .. } | Item::Learned { .. } => self.holds_a_step(),
        }
    }
}

/// An ask that names one pull request, whose review answers it when its sender is that pull request's author.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewAsk {
    /// The pull request.
    pub pr: PullRequestRef,
    /// The asker's member id.
    pub sender: String,
}

/// Where the daemon reads what the tasks say of the asks and the answers a member owes.
pub trait Owing: Send + Sync {
    /// The closed tasks whose close left the member with session `member` owing its
    /// answer on what it learned, not given since.
    fn learned(&self, member: &str) -> Result<Vec<TaskId>, Refusal>;

    /// What came of what `owed` wait for.
    fn acts(&self, owed: &[OwedAct]) -> Result<Acts, Refusal>;
}

/// How the caller resolves one ask of its own queue. The daemon refuses to hand on or park an ask that is not the
/// caller's; an answer to one goes out and resolves nothing.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolve {
    /// Answer the ask to its sender, as a message that answers it.
    Re {
        /// The ask.
        item: MessageId,
        /// Its sender, as the caller addresses it: a name or a session.
        to: String,
        /// The answer.
        text: String,
        /// An acknowledgement: it closes the ask and rides with the asker's next wake. It prompts where the ask waits for
        /// words.
        #[serde(default)]
        notice: bool,
        /// What answers what it asks back, so it waits in the asker's queue; any other closes as it is read.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ask: Option<AnsweredBy>,
        /// The files that go with it, stored before; only an answer to the owner carries any.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<Picked>,
        /// With `ask`: the row of the caller's that waits for what it asks back.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        about: Option<Subtask>,
    },
    /// Hand the ask on to another member of the staff, as a new ask in that member's queue.
    Hand {
        /// The ask.
        item: MessageId,
        /// The member it goes to.
        to: MemberName,
        /// What the caller adds.
        text: String,
    },
    /// Park the ask until an event: a message's answer, a pull request's merge or close, a row done, a question answered, a
    /// release out or a run over.
    Park {
        /// The ask.
        item: MessageId,
        /// What returns it.
        until: Until,
        /// Why it waits.
        reason: String,
    },
}

/// What resolving an ask did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolved {
    /// The answer or the handed ask was sent.
    Sent(SentTo),
    /// The answer was sent as a message of its own: what it names is no message of its recipient's to the caller.
    Plain(SentTo),
    /// The ask is parked until the event.
    Parked(Until),
}

/// A step that stops or holds work. It never waits on the queue, so a full queue never weakens a veto.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stop {
    /// `co staff hold`, `co pr hold` of one pull request, `co self-merge off` and `co task keep-back`.
    Hold,
    /// A `changes` verdict.
    Changes,
    /// `co block` and `co ask`.
    Block,
    /// A manager's switch of the ask gate, so a gate that holds too much can always be turned off.
    Gate,
}

/// How a co command meets its caller's queue. Each command declares one; the dispatcher refuses a `Forward` while
/// the caller has an open item that holds a step ([`Item::holds_a_step`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueCheck {
    /// A forward step: refused while an open item of the caller's queue holds it.
    Forward,
    /// A stop: never waits on the queue.
    Stop(Stop),
    /// Resolves a queue item, or asks the caller's lead.
    Resolve,
    /// Never waits on the queue: a process that each write starts, which writes only what the store's logs already say.
    Upkeep,
    /// Never waits on the queue, and gets the company's store open to read only: a read, or a server launchd starts.
    Read,
}

/// `queue.open`: the caller's open items.
pub struct OpenRoute;

impl Route for OpenRoute {
    const NAME: &'static str = "queue.open";
    type Ask = ();
    type Answer = Vec<Item>;
    const WRITES: bool = false;
}

/// `queue.merge_lines`: of the messages asked, each that is a merge line whose pull request's merge is not logged.
pub struct MergeLinesRoute;

impl Route for MergeLinesRoute {
    const NAME: &'static str = "queue.merge_lines";
    type Ask = Vec<MessageId>;
    type Answer = Vec<MergeLine>;
    const WRITES: bool = false;
}

/// `queue.last_merge_lines`: each member's last merge line on the pull request asked, but for an answered one.
pub struct LastMergeLinesRoute;

impl Route for LastMergeLinesRoute {
    const NAME: &'static str = "queue.last_merge_lines";
    type Ask = PullRequestRef;
    type Answer = Vec<MergeLine>;
    const WRITES: bool = false;
}

/// `queue.standing_merge_lines`: each member's last merge line on each pull request, but for an answered one and one
/// whose merge by itself was started at its head.
pub struct StandingLinesRoute;

impl Route for StandingLinesRoute {
    const NAME: &'static str = "queue.standing_merge_lines";
    type Ask = ();
    type Answer = Vec<MergeLine>;
    const WRITES: bool = false;
}

/// `self_merge.switch`: a manager lets complete merge lines merge by themselves, and any member ends it.
pub struct SelfMergeSwitchRoute;

impl Route for SelfMergeSwitchRoute {
    const NAME: &'static str = "self_merge.switch";
    type Ask = SelfMergeSwitch;
    type Answer = SelfMerge;
}

/// `self_merge.look`: what would keep a pull request from merging by itself.
pub struct MergeLookRoute;

impl Route for MergeLookRoute {
    const NAME: &'static str = "self_merge.look";
    type Ask = PullRequestRef;
    type Answer = MergeLook;
    const WRITES: bool = false;
}

/// How a pull request was judged last. No merge goes by it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeLook {
    /// What keeps it from merging by itself, in words.
    pub text: String,
    /// Whose move it waits for; none where a daemon of an earlier version judged it, which did not tell.
    pub mover: Option<Mover>,
    /// When it was judged.
    pub at: At,
    /// Whether something of it changed since, or that was long ago: it is judged anew by now.
    pub old: bool,
    /// Why the last try to judge it anew failed; none where it did not.
    pub failed: Option<String>,
}

/// `self_merge.standing`: whether they do.
pub struct SelfMergeRoute;

impl Route for SelfMergeRoute {
    const NAME: &'static str = "self_merge.standing";
    type Ask = ();
    type Answer = SelfMerge;
    const WRITES: bool = false;
}

/// `self_merge.list`: the merges the daemon started by itself from a UTC day on, or of the last days, in that order.
pub struct SelfMergesRoute;

impl SelfMergesRoute {
    /// How many days back it goes when none is asked.
    pub const DAYS: i64 = 7;

    /// The first UTC day it goes back to at `now` when none is asked.
    pub fn first_day(now: Timestamp) -> Date {
        now.utc_day().saturating_sub(Self::DAYS.days())
    }
}

impl Route for SelfMergesRoute {
    const NAME: &'static str = "self_merge.list";
    type Ask = Option<Date>;
    type Answer = Vec<StartedMerge>;
    const WRITES: bool = false;
}

/// Which way it is switched.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelfMergeSwitch {
    /// Complete merge lines merge by themselves.
    On,
    /// None does.
    Off,
}

/// Whether complete merge lines merge by themselves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SelfMerge {
    /// They do.
    On {
        /// Who turned it on, by the name the staff has for the member now, else its session.
        by: String,
        /// When.
        at: At,
    },
    /// None does.
    Off,
}

impl fmt::Display for SelfMerge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SelfMerge::On { by, at } => write!(f, "on since {at}, by {}", called(by)),
            SelfMerge::Off => f.write_str("off"),
        }
    }
}

/// `pr.hold`: the caller keeps one pull request from merging, whatever head it is at.
pub struct HoldRoute;

impl Route for HoldRoute {
    const NAME: &'static str = "pr.hold";
    type Ask = HoldPr;
    type Answer = ();
}

/// A hold as its member asks it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HoldPr {
    /// The pull request.
    pub pr: PullRequestRef,
    /// Why it must not merge.
    pub reason: String,
    /// The finding it stands for; none where it stops the merge alone, such as for a landing order.
    #[serde(rename = "for", default, skip_serializing_if = "Option::is_none")]
    pub finding: Option<Finding>,
}

/// The finding of a member, as a hold names it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Finding {
    /// The caller's own.
    Own,
    /// By the member's address.
    Of(String),
    /// By the message that tells it.
    In(MessageId),
}

impl FromStr for Finding {
    type Err = Infallible;

    /// A message by its number, such as `M-…`; anything else is an address.
    fn from_str(text: &str) -> Result<Finding, Infallible> {
        Ok(text
            .parse()
            .map_or_else(|_| Finding::Of(text.to_owned()), Finding::In))
    }
}

/// The end of a hold as a member asks it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnholdPr {
    /// The pull request.
    pub pr: PullRequestRef,
    /// The message by which another member lets the caller end a hold for that member's finding.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yes: Option<MessageId>,
}

/// `pr.unhold`: the caller lets a pull request go, a manager for everyone who holds it; answers the holds ended.
pub struct UnholdRoute;

impl Route for UnholdRoute {
    const NAME: &'static str = "pr.unhold";
    type Ask = UnholdPr;
    type Answer = Vec<HeldPr>;
}

/// `pr.holds`: the holds that stand on the pull requests asked.
pub struct HoldsRoute;

impl Route for HoldsRoute {
    const NAME: &'static str = "pr.holds";
    type Ask = Vec<PullRequestRef>;
    type Answer = Vec<HeldPr>;
    const WRITES: bool = false;
}

/// A hold that stands on a pull request, its member by name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeldPr {
    /// The pull request.
    pub pr: PullRequestRef,
    /// Who holds it.
    pub by: String,
    /// Since when.
    pub at: At,
    /// Why.
    pub reason: String,
    /// Whose finding it stands for; none where it stops the merge alone.
    #[serde(rename = "for", default, skip_serializing_if = "Option::is_none")]
    pub finder: Option<String>,
}

impl HeldPr {
    /// `hold`, its members by their names in `directory`.
    pub(crate) fn of(hold: &PrHold, directory: &Directory) -> HeldPr {
        let named = |member: &String| directory.label(member).to_owned();
        HeldPr {
            pr: hold.pr.clone(),
            by: named(&hold.by),
            at: hold.at,
            reason: hold.reason.clone(),
            finder: hold.finder.as_ref().map(named),
        }
    }

    /// Whose word ends it, but for a manager's.
    pub fn speaks(&self) -> &str {
        self.finder.as_ref().unwrap_or(&self.by)
    }

    /// `holds` as why the merge button of their pull request can't be pressed.
    pub fn closes(holds: &[HeldPr]) -> Vec<String> {
        holds
            .iter()
            .map(|hold| format!("On hold: {hold}"))
            .collect()
    }
}

impl fmt::Display for HeldPr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let HeldPr {
            pr,
            by,
            at,
            reason,
            finder,
        } = self;
        write!(f, "{} holds {pr} since {at}", called(by))?;
        match finder {
            Some(finder) if finder == by => f.write_str(", for a finding of its own")?,
            Some(finder) => write!(f, ", for a finding of {}", called(finder))?,
            None => {}
        }
        write!(f, ": {reason}")
    }
}

/// `queue.resolve`: resolve one of the caller's asks.
pub struct ResolveRoute;

impl Route for ResolveRoute {
    const NAME: &'static str = "queue.resolve";
    type Ask = Resolve;
    type Answer = Resolved;
}

impl Resolved {
    /// The message it sent; the park it logged instead.
    pub fn sent(self) -> Result<SentTo, Until> {
        match self {
            Resolved::Sent(sent) | Resolved::Plain(sent) => Ok(sent),
            Resolved::Parked(until) => Err(until),
        }
    }
}

/// A manager's switch of the ask gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gate {
    /// From now on, each new ask waits in its member's queue until resolved.
    On,
    /// Asks no longer wait in a queue.
    Off,
}

/// What a switch of the ask gate did.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gating {
    /// When it switched.
    pub at: At,
    /// Each member told of its older asks, which stay out of its queue: none when it turned off.
    pub told: Vec<Listed>,
}

/// A member the gate's notice listed older asks to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Listed {
    /// The member as the staff names it now: its name, else its session.
    pub member: String,
    /// How many of its asks the notice listed.
    pub asks: usize,
}

/// `queue.gate`: a manager turns the ask gate on or off; the daemon refuses anyone else.
pub struct GateRoute;

impl Route for GateRoute {
    const NAME: &'static str = "queue.gate";
    type Ask = Gate;
    type Answer = Gating;
}
