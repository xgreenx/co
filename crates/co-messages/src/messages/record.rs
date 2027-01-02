//! The lines of the messages log: a message sent, a read mark, a meeting called and decided, an ask parked, a pull
//! request an ask waits on settled, a task's question asked, passed on and ended, the ask gate switched, an item put on the owner's list, written anew and taken off it, and the
//! genesis line the daemon's own file starts with. Each line is written with the spacing and escaping the Python co writes, so the history it logged and the daemon's lines
//! read alike.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    iter,
    ops::Not,
    str::FromStr,
};

use co_core::{
    At,
    Lenient,
    OneLine as _,
    PullRequestRef,
    Refuses,
    RunRef,
    Sha,
    StoreJson,
    TooLong,
    WordId,
    details::{
        Details,
        Say,
    },
};
use co_github::{
    Act,
    Before,
    RunStand,
    Seen,
};
use co_store::{
    Need,
    Stands,
    action::Action,
    order::Subtask,
};
use jiff::{
    Timestamp,
    civil::Date,
};
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
};
use thiserror::Error;

use crate::{
    files::Attached,
    messages::{
        lists::ListLine,
        questions::{
            self,
            Asked,
            Ended,
            Passed,
            PutToOwner,
        },
        shown::DecisionsShown,
        taken::Taken,
    },
    msg::acted::AskedAct,
};

/// The format version each line carries as `v`.
pub const VERSION: u8 = 1;

/// A text that is no id of its kind: its prefix and at least four digits, as co numbers them.
#[derive(Debug, Error)]
#[error("{text:?} is no {kind} id, such as {kind}-0001")]
pub struct IdError {
    text: String,
    kind: &'static str,
}

/// Declares an id written as a prefix and a number of at least four digits, and its parse, display and order.
macro_rules! numbered {
    ($(#[$doc:meta])* $name:ident, $kind:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(u32);

        impl FromStr for $name {
            type Err = IdError;

            /// Only the spelling co writes reads back: `M-7`, `M-+007` and `M-00007` are no ids, so each id has one
            /// spelling.
            fn from_str(text: &str) -> Result<Self, Self::Err> {
                text.strip_prefix(concat!($kind, "-"))
                    .and_then(|digits| digits.parse().ok())
                    .map(Self)
                    .filter(|id| id.to_string() == text)
                    .ok_or_else(|| IdError { text: text.to_owned(), kind: $kind })
            }
        }

        co_core::as_text!($name);

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!($kind, "-{:04}"), self.0)
            }
        }
    };
}

numbered!(
    /// A message's id, `M-0001` on, ordered by its number, not its text. In the log and on the daemon's
    /// socket it is its text.
    MessageId,
    "M"
);

numbered!(
    /// A meeting's id in the log, `G-0001` on. No co calls a meeting now; the lines logged while one did still read.
    MeetingId,
    "G"
);

impl MessageId {
    /// The first id the daemon hands out, past every one Python's co logged.
    pub const DAEMON: MessageId = MessageId(200_000);

    /// The id after this one. The last id there is stays itself, and an append refuses it as taken.
    pub fn next(self) -> MessageId {
        MessageId(self.0.saturating_add(1))
    }

    /// The ids `text` cites, each once, lowest first: each word spelled as co spells an id.
    pub fn cited(text: &str) -> BTreeSet<MessageId> {
        text.split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
            .filter_map(|word| word.parse().ok())
            .collect()
    }
}

/// When a message reaches its recipient's session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Wake {
    /// Prompts a live session at once and resumes a down one.
    Now,
    /// Waits for the session's next wake, and shows as one line with its next `co` command. One of a member or a person that
    /// lies unread for 30 minutes wakes a session that is down.
    Ride,
}

impl<'de> Deserialize<'de> for Wake {
    /// A value from a later co reads as `Now`: prompting loses no message to a rule this co cannot read.
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Ok(if String::deserialize(deserializer)? == "ride" {
            Wake::Ride
        } else {
            Wake::Now
        })
    }
}

/// One message as the log holds it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sent {
    /// Its number in the log.
    pub id: MessageId,
    /// When it was logged.
    pub at: At,
    /// The sending member's id, or a sender no roster names: [`WATCHER`](super::WATCHER), [`PANEL`](super::PANEL), the
    /// number of the owner's word.
    pub sender: String,
    /// The sender's name as recipients read it.
    pub name: String,
    /// The members it reached, by id; the action it waits at, by its text; for an answer to the owner, the word it
    /// answers.
    pub to: Vec<String>,
    /// What its sender addressed: a member, a name, a role, `manager` or an action.
    pub address: String,
    /// Its words.
    pub text: String,
    /// The files that go with an answer to the owner, or that came from a chat.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<Attached>,
    /// The meeting it belongs to: such a message is answered in the meeting, never by a private reply.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub meeting: Option<MeetingId>,
    /// A notice asks no answer, so it never keeps its recipient busy.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub notice: bool,
    /// A review for a busy reviewer that might go to a free performance engineer, as versions before this one let it.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub no_deadline: bool,
    /// An answer to the recipient's own ask: unless it asks one back, it summons no harness turn.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub answer: bool,
    /// The ask it resolves for its sender: the one an answer answers, or a hand passes on. A moved ask resolves it for
    /// [`Sent::moved_from`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply: Option<MessageId>,
    /// The member whose queue the ask `reply` leaves, for one that moved to another member unbegun, or the action that it lay
    /// at: its asker is still its sender.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_from: Option<String>,
    /// An answer whose sender asks for one back, or a watcher's message that does: it waits in the recipient's queue as
    /// any ask.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub asks_back: bool,
    /// The acts that end it, once each is done or can't come any more. An ask with none waits for words where it asks
    /// back, for its merge where it is a merge line, for its duty where the watcher sent it, and else, from before an ask
    /// said its acts, for any act on each thing its text names.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acts: Vec<AskedAct>,
    /// The recipient's own message it answers, which was no open ask of the sender's, or a merge line that a notice
    /// leaves open: it asks nothing back.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub follows: Option<MessageId>,
    /// An offer of a free plan row to one free member of its role: it prompts, and asks no answer.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub offer: bool,
    /// When it reaches its recipient, as logged; an older line has none ([`Sent::wakes`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wake: Option<Wake>,
    /// The row of its sender's that waits for the answer to it; none where its sender named none and it tells none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<Subtask>,
    /// The action its sender worked on as it was sent and that it names, where the answer goes; none where it names none of
    /// its sender's.
    #[serde(
        default,
        deserialize_with = "Lenient::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub from: Option<Action>,
    /// The duty of the watcher's that tells it; none for any other message.
    #[serde(
        default,
        deserialize_with = "Lenient::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub teller: Option<Teller>,
}

/// The duty that lays the conversations into the chats, and that asks a lent one for its summary.
pub const EXCHANGE: &str = "exchange";

/// The duty that calls the readers of a change to its seats.
pub const CALLS: &str = "calls";

/// The duty that a message of the watcher's comes from, and the one thing that it is of.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Teller {
    /// The duty's name.
    pub duty: String,
    /// The thing; none where the duty names none, or one of a kind that a later `co` knows.
    #[serde(
        default,
        deserialize_with = "Lenient::option",
        skip_serializing_if = "Option::is_none"
    )]
    pub of: Option<Matter>,
}

/// One thing that a duty tells of.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Matter {
    /// A row of a task's plan.
    Row(Subtask),
    /// A message.
    Message(MessageId),
}

/// A member's mark that it read a message in full.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Read {
    /// The message read.
    pub id: MessageId,
    /// The member who read it.
    pub reader: String,
    /// When.
    pub at: At,
}

/// A meeting as its caller called it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Called {
    /// Its number in the log.
    pub id: MeetingId,
    /// When it was called.
    pub at: At,
    /// What it decides.
    pub topic: String,
    /// The member who called it.
    pub caller: String,
    /// Its members, the caller first.
    pub attendees: Vec<String>,
    /// The task whose folder records its decision.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task: Option<String>,
}

/// The decision that closes a meeting, with the member who acts on it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Decided {
    /// The meeting decided.
    pub id: MeetingId,
    /// When.
    pub at: At,
    /// The member who decided: its caller, or a manager.
    pub by: String,
    /// The decision's words.
    pub decision: String,
    /// The member who acts on it.
    pub owner: String,
}

/// The first line of the daemon's own log: the tasks branch's commit its history was copied from, and that history's
/// hash, where its hash chain starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Genesis {
    /// When the daemon started its log.
    pub at: At,
    /// The commit of the tasks branch the history was copied from.
    pub tasks: String,
    /// The SHA-256 of the history's bytes, in hex.
    pub history: String,
}

/// A line of the store's log that Python's co wrote, as the daemon's own file keeps it: byte for byte, and with where
/// Python wrote it, so an audit tells it from a line of the daemon's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Imported {
    /// The line, without its end.
    pub line: String,
    /// The file of the store's log it was read from, by its name then.
    pub file: String,
    /// Where it starts in that file, in bytes.
    pub offset: u64,
}

/// What returns a parked ask to its member's queue, written as `co msg park --until` reads it: a message's id, a pull
/// request's link, or what a plan's row can wait for beside these.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Until {
    /// An answer to this message: one sent as an answer that names it as its `reply`.
    Answer(MessageId),
    /// This pull request merged or closed, so a pull request closed unmerged never parks an ask for good.
    Settled(PullRequestRef),
    /// A moment or a day, as a line of the log has it: no park takes one, and an ask with it stands in the queue.
    Past(String),
    /// A row of a named task done, a question of a task answered, a release out or a run of the queue over, or that it
    /// never comes.
    Need(Need),
}

/// A text that names no event a park waits for.
#[derive(Debug, Error)]
#[error(
    "{0:?} names nothing a park waits for: an ask waits for what `co` sees come, never for a time. Give a message \
     (M-0001), a pull request's link, a row with its task (T-0001 Name), a question (Q-0001), a release \
     (release:<owner>/<repo>@<tag>) or a run (run 128); with none of these, do it now, or hand it on with `co msg hand`"
)]
pub struct UntilError(pub(crate) String);

impl Refuses for UntilError {}

impl FromStr for Until {
    type Err = UntilError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if let Ok(id) = text.parse() {
            return Ok(Until::Answer(id));
        }
        if let Ok(pr) = text.parse() {
            return Ok(Until::Settled(pr));
        }
        let need = Need::of(text.trim());
        match need.is_whole() {
            true => Ok(Until::Need(need)),
            false => Err(UntilError(text.to_owned())),
        }
    }
}

impl fmt::Display for Until {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Until::Answer(id) => id.fmt(f),
            Until::Settled(pr) => pr.fmt(f),
            Until::Past(text) => f.write_str(text),
            Until::Need(need) => f.write_str(&need.text),
        }
    }
}

impl TryFrom<String> for Until {
    type Error = UntilError;

    /// What a line of the log has: a moment or a day too, which `co msg park` refuses.
    fn try_from(text: String) -> Result<Until, UntilError> {
        let time = text.parse::<Timestamp>().is_ok() || text.parse::<Date>().is_ok();
        match time {
            true => Ok(Until::Past(text)),
            false => text.parse(),
        }
    }
}

impl From<Until> for String {
    fn from(until: Until) -> String {
        until.to_string()
    }
}

/// A member's park of an ask in its queue: out of the queue until an event, for a reason it gives.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parked {
    /// The ask parked.
    pub id: MessageId,
    /// The member whose ask it is.
    pub by: String,
    /// When.
    pub at: At,
    /// The event that returns it.
    pub until: Until,
    /// Why it waits.
    pub reason: String,
}

impl From<Parked> for Record {
    /// Its line, of a kind of its own where what returns the ask is a plan's need.
    fn from(parked: Parked) -> Record {
        match parked.until {
            Until::Need(_) => Record::ParkedNeed(parked),
            Until::Answer(_) | Until::Settled(_) | Until::Past(_) => {
                Record::Parked(parked)
            }
        }
    }
}

/// The daemon's word that a pull request an ask waits for merged or closed, read from GitHub after `watch.github`
/// reported it: each ask parked until it returns to its member's queue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settled {
    /// The pull request.
    pub pr: PullRequestRef,
    /// When GitHub read it settled.
    pub at: At,
    /// Whether it closed unmerged, which ends each open merge line naming it.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub closed: bool,
}

/// The daemon's word that what an ask waits for beside a message and a pull request has come, or never does:
/// each ask parked until it returns to its member's queue.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Met {
    /// What the asks were parked until.
    pub until: Until,
    /// When it was read.
    pub at: At,
    /// How it stands.
    pub stands: Stands,
}

/// How GitHub read a pull request settled.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Settling {
    /// It merged; none where GitHub names no commit yet.
    Merged(Option<Merge>),
    /// It closed unmerged.
    Closed,
}

/// What a merge does to the rows that its request is for, by the session of who has each.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RowsAtMerge {
    /// Those whose row it leaves with each request merged: the word on that row tells them of it.
    pub ended: BTreeSet<String>,
    /// The row of those that have another request open for it, and go on with that.
    pub open: BTreeMap<String, Subtask>,
}

/// An ask sent as a merge line (`co msg send --merge`): the pull request its author asks to have merged and the head
/// it names. That pull request's merge answers it, and its close unmerged ends it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct MergeLine {
    /// The ask.
    pub id: MessageId,
    /// Its author.
    pub by: String,
    /// The pull request.
    pub pr: PullRequestRef,
    /// The head its author asks to have merged.
    pub sha: String,
    /// The main commit that head was tested on; none in a line written before co named one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tested_on: Option<String>,
    /// The test runs `build/approvals.toml` asks for the files it changes that its author's words leave out; none where
    /// the table asks none of the repository, or GitHub did not list the files, or in a line that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unnamed: Option<Vec<String>>,
    /// Its author's word that nothing else has to happen before the merge; none where they gave none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_itself: Option<ByItself>,
    /// What the merge is good for; none where its author's words don't say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub what: Option<What>,
}

impl MergeLine {
    /// The pull requests that merge before its own.
    pub fn first(&self) -> impl Iterator<Item = &PullRequestRef> {
        self.by_itself.iter().flat_map(|word| &word.after)
    }
}

/// What gets better with a merge and for whom, in one sentence of its author's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct What(String);

impl What {
    /// What a line of `text` has to open with, a list's mark and bold letters aside.
    pub const OPENS: &str = "What:";

    /// A line that says it, for an author who left it out.
    pub const EXAMPLE: &str =
        "What: People with a long name can use the links, which refused them until now.";

    /// The first sentence behind [`What::OPENS`], read on to the next empty line or list mark; none where no line opens
    /// with it or nothing follows it there. None either for a sentence with a link, which the owner reads below it, and for
    /// one that no item takes: longer than [`LONGEST_TEXT`](co_core::LONGEST_TEXT), or not on one line.
    pub fn said(text: &str) -> Option<What> {
        let mut lines = text.lines().map(|line| line.replace("**", ""));
        let first = lines.find_map(|line| {
            let line = line
                .trim_start_matches(['-', '*', ' '])
                .strip_prefix(What::OPENS)?;
            Some(line.trim().to_owned())
        })?;
        let more = lines.map(|line| line.trim().to_owned());
        let more = more.take_while(|line| {
            !line.is_empty() && !line.starts_with("- ") && !line.starts_with("* ")
        });
        let whole = iter::once(first)
            .chain(more)
            .collect::<Vec<String>>()
            .join(" ");
        let whole = whole.trim();
        let ends = [". ", "! ", "? "]
            .iter()
            .filter_map(|end| whole.find(end))
            .min();
        let sentence = ends.map_or(whole, |end| &whole[..=end]);
        let taken = sentence.is_one_line() && TooLong::check(sentence).is_ok();
        (taken && !sentence.is_empty() && !sentence.contains("://"))
            .then(|| What(sentence.to_owned()))
    }
}

impl fmt::Display for What {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The author's word on a merge line that nothing else has to happen before its merge, but for the merges it names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ByItself {
    /// The pull requests that merge first.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub after: Vec<PullRequestRef>,
}

impl fmt::Display for ByItself {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("by itself")?;
        for (n, pr) in self.after.iter().enumerate() {
            write!(f, "{}{pr}", if n == 0 { ", after " } else { " and " })?;
        }
        f.write_str(": nothing else has to happen first")
    }
}

/// How a pull request merged, as GitHub reads it: the head it merged and the commit the merge made on its base.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Merge {
    /// The head merged.
    pub head: String,
    /// The merge's commit.
    pub commit: String,
}

/// The daemon's word that a pull request a merge line names merged, read from GitHub after `watch.github` reported
/// it: each open merge line naming it is answered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Merged {
    /// The pull request.
    pub pr: PullRequestRef,
    /// When GitHub read it merged.
    pub at: At,
    /// The head it merged.
    pub head: String,
    /// The commit the merge made on its base.
    pub commit: String,
}

/// Who switched something, and when. From a `gated` line on, each ask sent since it keeps its member's turn from ending
/// until answered, handed on or parked; an `ungated` line ends that. From a `self_merge_on` line on, complete merge lines
/// merge by themselves; a `self_merge_off` line ends that.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Switch {
    /// The member's session.
    pub by: String,
    /// When.
    pub at: At,
}

/// Who ended that complete merge lines merge by themselves, and when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfMergeOff {
    /// The member's session, or the watcher.
    pub by: String,
    /// When.
    pub at: At,
    /// The pull request whose merge ended otherwise than the watcher started it; none for a member's word.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pr: Option<PullRequestRef>,
}

/// A member's stop of one pull request's merge, at whatever head it is, until a `pr_unheld` line ends it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrHold {
    /// The pull request.
    pub pr: PullRequestRef,
    /// The session of the member who holds it.
    pub by: String,
    /// When.
    pub at: At,
    /// Why it must not merge.
    pub reason: String,
    /// The session of the member whose finding it stands for, by whose word alone it ends; none where it stops the merge
    /// alone.
    #[serde(rename = "for", default, skip_serializing_if = "Option::is_none")]
    pub finder: Option<String>,
}

/// The end of one member's hold of a pull request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrUnhold {
    /// The pull request.
    pub pr: PullRequestRef,
    /// The session of the member whose hold ends.
    pub holder: String,
    /// The session of the member whose finding that hold stood for.
    #[serde(rename = "for", default, skip_serializing_if = "Option::is_none")]
    pub finder: Option<String>,
    /// The message of that member's which let the holder end it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub yes: Option<MessageId>,
    /// The session that ended it: the holder's own, the finder's, or a manager's.
    pub by: String,
    /// When.
    pub at: At,
}

/// An item a manager put on the owner's list: what waits on the owner now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Awaited {
    /// Its number, 1 on, never used twice.
    pub n: u32,
    /// The manager's session.
    pub by: String,
    /// When.
    pub at: At,
    /// What the owner is asked to do.
    pub what: String,
    /// What the manager recommends.
    pub recommend: Say,
    /// The pull request that ends the item once it merges, closes or gets the owner's approval.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<PullRequestRef>,
    /// The workflow run that ends the item, for one of no pull request.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<AwaitedRun>,
    /// What the owner needs to decide on it; none on an item added before a new one had to give them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub details: Option<Details>,
    /// What its button does; none without a button.
    #[serde(
        default,
        deserialize_with = "Act::known",
        skip_serializing_if = "Option::is_none"
    )]
    pub button: Option<Act>,
}

/// An item of the owner's list as a manager wrote it anew: its number, its adder, its moment and what ends it stay.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AwaitedEdited {
    /// The item.
    pub n: u32,
    /// The manager's session.
    pub by: String,
    /// When.
    pub at: At,
    /// What the owner is asked to do.
    pub what: String,
    /// What the manager recommends.
    pub recommend: Say,
    /// What the owner needs to decide on it.
    pub details: Details,
    /// What its button does; none without a button, as an edit by a `co` older than buttons leaves it.
    #[serde(
        default,
        deserialize_with = "Act::known",
        skip_serializing_if = "Option::is_none"
    )]
    pub button: Option<Act>,
}

impl From<Awaited> for Record {
    /// The kind every `co` that reads the log can take `item` in.
    fn from(item: Awaited) -> Record {
        match matches!(item.recommend.as_str(), "yes" | "no") {
            true => Record::Awaited(item),
            false => Record::AwaitedChoice(item),
        }
    }
}

impl AwaitedEdited {
    /// Writes `item` anew.
    pub(crate) fn write_on(&self, item: &mut Awaited) {
        item.what.clone_from(&self.what);
        item.recommend.clone_from(&self.recommend);
        item.details = Some(self.details.clone());
        item.button.clone_from(&self.button);
    }
}

/// A workflow run an item waits on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AwaitedRun {
    /// The run.
    pub link: RunRef,
    /// The answers given before the item was added. A later one ends it once the run waits for no other, and else the
    /// run's end does.
    #[serde(default)]
    pub before: Answers,
    /// Whether the run waited for a person's approval then: it ends the item once it goes on.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub waited: bool,
}

/// How many approvals and rejections a workflow run had.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Answers {
    /// The approvals.
    pub approved: usize,
    /// The rejections.
    pub rejected: usize,
}

impl AwaitedRun {
    /// `link` as an item added now waits on it, while it stands as `now`.
    pub(crate) fn of(link: RunRef, now: &RunStand) -> AwaitedRun {
        AwaitedRun {
            link,
            before: Answers {
                approved: now.approved.len(),
                rejected: now.rejected.len(),
            },
            waited: now.waits,
        }
    }

    /// What ends the item that waits on the run, which stands as `now`; none while it waits on.
    pub(crate) fn ending(&self, now: &RunStand) -> Option<RunEnding> {
        if now.waits {
            return None;
        }
        let since = |by: &[String], before: usize| {
            by.get(before..).and_then(<[String]>::last).cloned()
        };
        let rejected =
            since(&now.rejected, self.before.rejected).map(RunEnding::Rejected);
        // One that waited and goes on was let go, though GitHub may list no new approval of a run started again.
        let approved = match now.ended {
            None if self.waited => now.approved.last().cloned(),
            _ => since(&now.approved, self.before.approved),
        };
        rejected
            .or_else(|| approved.map(RunEnding::Approved))
            .or_else(|| {
                now.ended
                    .as_ref()
                    .map(|how| RunEnding::Ended(how.to_string()))
            })
    }
}

/// What took an item that waits on a workflow run off the owner's list.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RunEnding {
    /// This GitHub login approved the run, and it waits for no other approval.
    Approved(String),
    /// This GitHub login rejected it.
    Rejected(String),
    /// It ended, so in GitHub's word.
    Ended(String),
}

impl fmt::Display for RunEnding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            RunEnding::Approved(by) => write!(f, "was approved by {by}"),
            RunEnding::Rejected(by) => write!(f, "was rejected by {by}"),
            RunEnding::Ended(how) => write!(f, "ended: {how}"),
        }
    }
}

/// An item taken off the owner's list by its workflow run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AwaitedRunDone {
    /// The item.
    pub n: u32,
    /// When the daemon saw what ended it; GitHub names no time of an approval.
    pub at: At,
    /// What ended it.
    pub ending: RunEnding,
}

/// The end of a workflow run whose approval took an item off the owner's list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunEnded {
    /// The run.
    pub run: RunRef,
    /// When the daemon saw it.
    pub at: At,
    /// How, in GitHub's word.
    pub how: String,
}

/// What took an item off the owner's list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Ending {
    /// Its pull request merged, by this GitHub login; empty where GitHub names none.
    Merged(String),
    /// Its pull request closed unmerged.
    Closed,
    /// The owner, by this GitHub login, approved its pull request.
    Approved(String),
    /// The manager with this session took it off.
    Removed(String),
}

impl fmt::Display for Ending {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Ending::Merged(by) if by.is_empty() => f.write_str("was merged"),
            Ending::Merged(by) => write!(f, "was merged by {by}"),
            Ending::Closed => f.write_str("was closed unmerged"),
            Ending::Approved(by) => write!(f, "was approved by {by}"),
            Ending::Removed(by) => write!(f, "was taken off by {by}"),
        }
    }
}

/// An item taken off the owner's list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AwaitedDone {
    /// The item.
    pub n: u32,
    /// When what ended it came.
    pub at: At,
    /// What ended it.
    pub ending: Ending,
}

/// Members who hear the answer to an item of the owner's list beside those it names: they would have asked the same.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AwaitedJoined {
    /// The item.
    pub n: u32,
    /// When.
    pub at: At,
    /// Their sessions.
    pub members: Vec<String>,
}

/// An item of the owner's list that the owner put off, or took back from there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AwaitedLater {
    /// The item.
    pub n: u32,
    /// When it was said.
    pub at: At,
    /// When it comes back; none for one that is back at once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<At>,
    /// The owner's word that says so.
    pub word: WordId,
}

/// One step of a pressed button's act, written down before it starts: a merge with an approval has two.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pressed {
    /// The item the button stands at.
    pub n: u32,
    /// When.
    pub at: At,
    /// The browser that sent the press, by the name it gave itself.
    pub browser: String,
    /// What the button does; none for an act this co does not know, which a later one wrote.
    #[serde(
        default,
        deserialize_with = "Act::known",
        skip_serializing_if = "Option::is_none"
    )]
    pub button: Option<Act>,
    /// Which of its steps this is, from 0.
    pub step: usize,
    /// The commit it is done at where that isn't the button's: one that only takes the base in since then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub head: Option<Sha>,
    /// What stood on GitHub then.
    pub before: Before,
}

/// What became of the last step of an item's press that was written down.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PressSeen {
    /// The item.
    pub n: u32,
    /// When it was read.
    pub at: At,
    /// What it showed; for an end this co does not know, that nobody can tell.
    #[serde(deserialize_with = "PressSeen::known")]
    pub seen: Seen,
}

impl PressSeen {
    /// `seen` as this co knows it.
    fn known<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Seen, D::Error> {
        let seen = Lenient::deserialize(deserializer).map(Lenient::into_option)?;
        Ok(seen.unwrap_or_else(|| Seen::Unknown {
            why: "A later version of co wrote down how it ended.".to_owned(),
            until: None,
        }))
    }
}

/// An act on GitHub that a manager ordered by a command, written down before it starts.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderStarted {
    /// Its number among the orders of the log, from 1.
    pub n: u32,
    /// The manager who ordered it.
    pub by: String,
    /// The act; none for one this co does not know, which a later one wrote.
    #[serde(
        default,
        deserialize_with = "Act::known",
        skip_serializing_if = "Option::is_none"
    )]
    pub act: Option<Act>,
    /// What stood on GitHub then.
    pub before: Before,
    /// When.
    pub at: At,
    /// The message that asked for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub re: Option<MessageId>,
}

/// What became of an order: GitHub took it, or refused it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OrderEnded {
    /// The order's number.
    pub n: u32,
    /// When it was read.
    pub at: At,
    /// What GitHub showed; for an end this co does not know, that nobody can tell.
    #[serde(deserialize_with = "PressSeen::known")]
    pub seen: Seen,
}

/// The merge of a complete merge line's pull request, written down before the daemon starts it by itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfMergeStarted {
    /// The merge line.
    pub line: MessageId,
    /// When.
    pub at: At,
    /// The merge.
    pub act: Act,
    /// Whose approves counted, by name.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub approved: Vec<String>,
    /// What stood on GitHub then.
    pub before: Before,
}

/// How a merge that the daemon started by itself ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelfMergeEnded {
    /// The pull request.
    pub pr: PullRequestRef,
    /// When it was read.
    pub at: At,
    /// What GitHub showed; for an end this co does not know, that nobody can tell.
    #[serde(deserialize_with = "PressSeen::known")]
    pub seen: Seen,
    /// Whether it may start once more at its head: GitHub refused it though nothing was missing.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub again: bool,
}

/// One line of the messages log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Record {
    /// A message sent.
    Sent(Sent),
    /// A read mark.
    Read(Read),
    /// A meeting called.
    Meeting(Called),
    /// A meeting decided.
    Decided(Decided),
    /// An ask parked.
    Parked(Parked),
    /// One parked until a plan's need: a `co` that reads none in a `parked` line passes over this kind, its daemon
    /// starts, and the ask stands in its member's queue.
    #[serde(rename = "parked_need")]
    ParkedNeed(Parked),
    /// A pull request an ask waits on merged or closed.
    Settled(Settled),
    /// What an ask waits for came, or never comes.
    Met(Met),
    /// An ask sent as a merge line.
    #[serde(rename = "merge_line")]
    MergeLine(MergeLine),
    /// A pull request a merge line names merged.
    Merged(Merged),
    /// The ask gate turned on.
    Gated(Switch),
    /// The ask gate turned off.
    Ungated(Switch),
    /// Complete merge lines merge by themselves from here.
    #[serde(rename = "self_merge_on")]
    SelfMergeOn(Switch),
    /// None does from here.
    #[serde(rename = "self_merge_off")]
    SelfMergeOff(SelfMergeOff),
    /// A merge the daemon starts by itself, before it starts.
    #[serde(rename = "self_merge_started")]
    SelfMergeStarted(SelfMergeStarted),
    /// How it ended.
    #[serde(rename = "self_merge_ended")]
    SelfMergeEnded(SelfMergeEnded),
    /// A manager's order of an act on GitHub, before it starts. A `co` older than this kind passes over it.
    #[serde(rename = "order_started")]
    OrderStarted(OrderStarted),
    /// What became of it.
    #[serde(rename = "order_ended")]
    OrderEnded(OrderEnded),
    /// A pull request held back from its merge.
    #[serde(rename = "pr_held")]
    PrHeld(PrHold),
    /// The end of a hold.
    #[serde(rename = "pr_unheld")]
    PrUnheld(PrUnhold),
    /// An item put on the owner's list.
    Awaited(Awaited),
    /// One whose recommended answer is neither `yes` nor `no`: a `co` that reads only those two in an `awaited` line
    /// passes over this kind, and its daemon starts.
    #[serde(rename = "awaited_choice")]
    AwaitedChoice(Awaited),
    /// An item on it written anew.
    #[serde(rename = "awaited_edited")]
    AwaitedEdited(AwaitedEdited),
    /// Members who hear the answer to an item on it too. A `co` older than this kind passes over it.
    #[serde(rename = "awaited_joined")]
    AwaitedJoined(AwaitedJoined),
    /// An item on it put off, or taken back.
    #[serde(rename = "awaited_later")]
    AwaitedLater(AwaitedLater),
    /// An item taken off it.
    #[serde(rename = "awaited_done")]
    AwaitedDone(AwaitedDone),
    /// An item taken off it by its workflow run.
    #[serde(rename = "awaited_run_done")]
    AwaitedRunDone(AwaitedRunDone),
    /// The end of an approved run.
    #[serde(rename = "run_ended")]
    RunEnded(RunEnded),
    /// A step of a pressed button's act, before it starts.
    Pressed(Pressed),
    /// What became of it.
    #[serde(rename = "press_seen")]
    PressSeen(PressSeen),
    /// A step of a pressed list.
    #[serde(rename = "pressed_list")]
    PressedList(ListLine),
    /// A question of a task asked.
    #[serde(rename = "question_asked")]
    QuestionAsked(Asked),
    /// One passed on to who answers next.
    #[serde(rename = "question_passed")]
    QuestionPassed(Passed),
    /// One put to the owner.
    #[serde(rename = "question_put_to_owner")]
    QuestionPutToOwner(PutToOwner),
    /// One ended.
    #[serde(rename = "question_ended")]
    QuestionEnded(Ended),
    /// The owner's answer to one, on record as a decision.
    #[serde(rename = "question_decided")]
    QuestionDecided(questions::Decided),
    /// How far a member was shown the owner's decisions.
    #[serde(rename = "decisions_shown")]
    DecisionsShown(DecisionsShown),
    /// A message a member has and says no more to.
    Taken(Taken),
    /// Where the daemon's log starts.
    Genesis(Genesis),
    /// A line Python's co wrote to the store's log, in the daemon's own file.
    Imported(Imported),
    /// A line of a kind this co does not know, which a later one wrote: read past, and never written.
    #[serde(other, skip_serializing)]
    Unknown,
}

/// The kind of a line, whichever it is.
#[derive(Deserialize)]
pub(crate) struct KindOf {
    pub(crate) kind: String,
}

/// A record's line: the format's version, the record's kind and fields, then in the daemon's own file its chain, in the
/// order they are written.
#[derive(Serialize)]
struct Versioned<'a> {
    v: u8,
    #[serde(flatten)]
    record: &'a Record,
    #[serde(skip_serializing_if = "Option::is_none")]
    chain: Option<&'a str>,
}

impl Record {
    /// The line as the Python co writes it, without its newline. A read mark escapes every character past ASCII, as
    /// Python's default does; the other kinds keep them, as their writers ask.
    pub fn line(&self) -> Result<String, serde_json::Error> {
        self.write(None)
    }

    /// The line as the daemon's own file holds it: [`Record::line`] with `chain` as its last key.
    pub(crate) fn chained(&self, chain: &str) -> Result<String, serde_json::Error> {
        self.write(Some(chain))
    }

    fn write(&self, chain: Option<&str>) -> Result<String, serde_json::Error> {
        let ascii = matches!(self, Record::Read(_));
        StoreJson { ascii }.write(&Versioned {
            v: VERSION,
            record: self,
            chain,
        })
    }
}
