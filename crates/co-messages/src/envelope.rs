//! What travels between co and its daemon about messages: a message and its envelope, and the routes that send and read
//! them. The log's own lines are [`Record`](crate::messages::record::Record)'s.

use std::{
    collections::{
        BTreeSet,
        VecDeque,
    },
    fmt,
    path::PathBuf,
    str::FromStr,
    sync::Mutex,
    time::Duration,
};

use co_core::{
    At,
    ChatTaskId,
    CompanySession,
    HookRoom,
    MemberName,
    PANEL,
    PassedOver,
    PullRequestRef,
    QuestionId,
    RunRef,
    SettingsStamp,
    WATCHER,
    Whole as _,
    WordId,
    daemon::Route,
};
use co_session::session::SessionId;
use co_store::{
    action::Action,
    order::Subtask,
    publish::Stall,
    roster::Directory,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

pub use crate::messages::record::{
    ByItself,
    MessageId,
};
use crate::{
    messages::record::{
        MeetingId,
        Sent,
    },
    msg::{
        acted::AskedAct,
        decisions::LogEnd,
        shown::Shown,
    },
};

/// Who sends a message. On the wire it is the log's text: the member's session, `co-watch`, [`PANEL`] or the number of
/// the owner's word or of a chat's task.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Sender {
    /// A member, by its session.
    Member(CompanySession),
    /// The watcher, as which no session sends.
    Watcher,
    /// The owner's members panel, through a member's launcher.
    Panel,
    /// The owner, with this word from the page.
    Owner(WordId),
    /// Somebody in a chat, with this task.
    Chat(ChatTaskId),
}

/// A text that is no sender: neither a member's session, the watcher's name, the panel's nor the number of a word or a
/// chat's task.
#[derive(Debug, Error)]
#[error(
    "{0:?} is no sender: a member's session such as local_0123, {WATCHER} or {PANEL}"
)]
pub struct SenderError(String);

impl FromStr for Sender {
    type Err = SenderError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        match text {
            WATCHER => Ok(Sender::Watcher),
            panel if panel == PANEL => Ok(Sender::Panel),
            text => text
                .parse()
                .map(Sender::Owner)
                .or_else(|_| text.parse().map(Sender::Chat))
                .or_else(|_| text.parse().map(Sender::Member))
                .map_err(|_| SenderError(text.to_owned())),
        }
    }
}

co_core::as_text!(Sender);

impl fmt::Display for Sender {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Sender::Member(session) => session.fmt(f),
            Sender::Watcher => f.write_str(WATCHER),
            Sender::Panel => f.write_str(&PANEL),
            Sender::Owner(word) => word.fmt(f),
            Sender::Chat(task) => task.fmt(f),
        }
    }
}

/// Who a message is from and to, and what it answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    /// Its id.
    pub id: MessageId,
    /// Who sent it: a member's session, which the daemon read from the socket's peer, or the watcher, the panel or the
    /// owner.
    pub sender: Sender,
    /// The sender's name on the staff.
    pub name: MemberName,
    /// The sessions it went to.
    pub to: Vec<CompanySession>,
    /// The address the sender wrote: a name, a role or a session.
    pub address: String,
    /// What it asks of its recipients.
    pub kind: Sort,
    /// The acts that answer it; none where words or its merge do, and of an ask that says none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acts: Vec<AskedAct>,
    /// `--no-deadline`: a review for `reviewer` may go to a free performance engineer when no reviewer is free.
    pub no_deadline: bool,
    /// The message it replies to.
    pub re: Option<MessageId>,
    /// Whether it answers `re`, which resolves that ask, rather than handing it on.
    pub answer: bool,
    /// The meeting it belongs to, from co's earlier meetings; its sender is answered with `co msg send`.
    pub meeting: Option<MeetingId>,
}

/// What answers an ask.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnsweredBy {
    /// Its reader's words: no act does.
    Words,
    /// Each of these acts; at least one.
    Acts(Vec<AskedAct>),
    /// The merge of its pull request.
    Merge(MergeAsk),
}

/// What a message asks of its recipients.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// It wakes each recipient and waits in its queue until answered so, handed on or parked.
    Ask(AnsweredBy),
    /// It answers a message of its recipient's and asks nothing back: it wakes the recipient and enters no queue. One
    /// that names no such message is an ask.
    Answer,
    /// It needs no answer and enters no queue. A notice of a member or a person rides with the recipient's next
    /// prompt, an answer sent as one (an acknowledgement) included. Unread for 30 minutes, it wakes a recipient whose
    /// session is down. The watcher's reaches its recipient as its producer says.
    Notice,
    /// A notice that prompts each recipient, whose next step it is: the changes a round of reviews asks of a PR's
    /// author, or the commits that another member put onto its branch. It is logged and read as a notice.
    Prompt,
    /// A free plan row offered to its recipient: it wakes the recipient, needs no answer and enters no queue, so
    /// the recipient's `co take` goes through.
    Offer,
}

impl Kind {
    /// Whether it waits in its recipient's queue.
    pub fn asks(&self) -> bool {
        matches!(self, Kind::Ask(_))
    }

    /// Each pull request whose verdict it asks for.
    pub fn verdicts(&self) -> impl Iterator<Item = &PullRequestRef> {
        let acts = match self {
            Kind::Ask(AnsweredBy::Acts(acts)) => acts.as_slice(),
            _ => &[],
        };
        acts.iter().filter_map(AskedAct::judged)
    }
}

/// What a logged message is to who reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Sort {
    /// An ask, which waits in its reader's queue.
    Ask,
    /// An ask that words alone answer.
    Question,
    /// An answer that asks nothing back.
    Answer,
    /// A notice.
    Notice,
    /// The offer of a free plan row.
    Offer,
}

/// A message: its envelope and its text.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    /// Who it is from and to.
    #[serde(flatten)]
    pub envelope: Envelope,
    /// What it says.
    pub text: String,
}

/// A message as a session receives it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Received {
    /// When it was sent.
    pub at: At,
    /// The message.
    pub message: Message,
    /// Each of its recipients as the staff names it now, in `to`'s order: a member's name, else its session.
    pub labels: Vec<String>,
    /// The member an ask moved from unbegun, as the staff names it now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub moved_from: Option<String>,
}

/// The recipients nobody has the name of that the log was told of: each read of a message to one meets it again.
static NAMED: Mutex<BTreeSet<String>> = Mutex::new(BTreeSet::new());

impl Received {
    /// `sent` as a session receives it, each recipient named by `directory`; the owner, whom an answer goes to, is none, and
    /// neither is an action.
    /// A recipient that is no session, and whose name nobody on the staff has, is left out of `to` and the labels, with a
    /// warning told once in a process.
    pub fn of(sent: &Sent, directory: &Directory) -> Result<Received, SenderError> {
        let sender: Sender = sent.sender.parse()?;
        let (to, labels) = sent
            .to
            .iter()
            .filter(|to| to.parse::<WordId>().is_err() && !Action::is_named(to))
            .filter_map(|member| {
                let Some(session) = directory.recipient(member) else {
                    let mut named = NAMED.lock().whole();
                    if named.insert(member.clone()) {
                        tracing::warn!(
                            id = %sent.id,
                            member,
                            "co daemon: a message went to a name that nobody on the staff has, so nobody reads it by \
                             that name: send it again to a member with `co msg send`"
                        );
                    }
                    return None;
                };
                let label = directory.label(session.as_str()).to_owned();
                Some((session, label))
            })
            .unzip();
        let kind = if sent.notice {
            Sort::Notice
        } else if sent.offer {
            Sort::Offer
        } else if sent.closes() {
            Sort::Answer
        } else if sent.wants_words() {
            Sort::Question
        } else {
            Sort::Ask
        };
        Ok(Received {
            moved_from: sent
                .moved_from
                .as_deref()
                .map(|member| directory.label(member).to_owned()),
            at: sent.at,
            message: Message {
                envelope: Envelope {
                    id: sent.id,
                    sender,
                    name: sent
                        .member()
                        .ok_or_else(|| SenderError(sent.sender.clone()))?,
                    to,
                    address: sent.address.clone(),
                    kind,
                    acts: sent.acts.clone(),
                    no_deadline: sent.no_deadline,
                    re: sent.reply.or(sent.follows),
                    answer: sent.answer,
                    meeting: sent.meeting,
                },
                text: sent.text.clone(),
            },
            labels,
        })
    }
}

/// `co msg send`: a new message. An answer to an ask goes through `queue.resolve`'s `Re`, the one path that
/// resolves it. It is always the asking member's: an ask that names another sender is refused, never sent under the
/// asker's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outgoing {
    /// An action, or a team lead or the manager by name, role or session.
    pub address: String,
    /// What it says.
    pub text: String,
    /// What it asks of its recipients.
    pub kind: Kind,
    /// `--no-deadline`: a review for `reviewer` may go to a free performance engineer when no reviewer is free.
    pub no_deadline: bool,
    /// The row of its sender's that waits for the answer to it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<Subtask>,
}

impl Outgoing {
    /// A notice of `text` to `address`, which rides with its reader's next message.
    pub fn notice(address: &str, text: String) -> Outgoing {
        Outgoing {
            address: address.to_owned(),
            text,
            kind: Kind::Notice,
            no_deadline: false,
            about: None,
        }
    }
}

/// What a merge line asks: the pull request to merge, the head its author names and the main commit that head was
/// tested on.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MergeAsk {
    /// The pull request.
    pub pr: PullRequestRef,
    /// The head to merge.
    pub sha: String,
    /// The main commit the head last merged in, where its author's checks ran: the merge base of the head and the
    /// repository's main when the line was sent.
    pub tested_on: String,
    /// The test runs `build/approvals.toml` asks for the files it changes that its author's words leave out; none where
    /// the table asks none of the repository, or GitHub did not list the files.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unnamed: Option<Vec<String>>,
    /// `--by-itself`, with each `--after`: nothing else has to happen before the merge.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub by_itself: Option<ByItself>,
}

/// One recipient of a sent message.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Recipient {
    /// Its name on the staff.
    pub name: MemberName,
    /// Its session.
    pub session: CompanySession,
    /// Whether its session had a `co msg wait` parked in the daemon as the send was answered, for a message due now.
    /// Only a message that prompts now counts, not one that rides with the session's
    /// next wake, and from `msg.send` none
    /// that the owner's hold, a person's stop, a watcher's wake or its quiet window keeps from the wait; `co msg send`
    /// prints these as `rang the session of …`.
    pub rang: bool,
    /// When its quiet window ends, where that alone keeps the message from its parked wait; `co msg send` prints it as
    /// `wakes … at …`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub due: Option<At>,
    /// What the sender reads for a recipient that hears nothing yet, printed as `<name> was <this>`: co-session's
    /// `Stopped::deaf` for a person's stop, that it left the staff, or that it sleeps.
    pub deaf: Option<String>,
}

/// What `co msg send` answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentTo {
    /// The new message's id.
    pub id: MessageId,
    /// Who it went to.
    pub to: Vec<Recipient>,
    /// The action it waits at, where it went to one: `to` holds who works on it now, and nobody where nobody does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub action: Option<Action>,
    /// The messages its text cites by id that its sender or one it went to cannot open: sent neither by nor to that
    /// member, or none at all. The sender alone reads it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unopened: Vec<MessageId>,
    /// The members of the role it was sent to whose limits kept it from them; of a research all of its role, where each is at rest.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub passed_over: Vec<PassedOver>,
    /// The open question whose ask it answers. A message ends no question, so it stays open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<QuestionId>,
    /// The merge line it answers as a notice, which stays open until its pull request merges.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub line: Option<MessageId>,
    /// The draft it names beside a word of a review: nobody reviews one. The sender alone reads it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draft: Option<PullRequestRef>,
}

impl SentTo {
    /// Who got it, with its id.
    pub fn receipt(&self) -> String {
        if let (Some(action), []) = (&self.action, self.to.as_slice()) {
            return format!("{action} with {}", self.id);
        }
        let names: Vec<&str> = self.to.iter().map(|to| to.name.as_str()).collect();
        format!("{} with {}", names.join(", "), self.id)
    }
}

/// What `co msg wait` answers once messages are due: ids, senders and a count, never a body.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Arrived {
    /// The messages that arrived.
    pub ids: Vec<MessageId>,
    /// Their senders.
    pub senders: Vec<MemberName>,
    /// The caller's unread count after them.
    pub unread: u32,
}

/// One member's messages a ring is due for, by id alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Due {
    /// The member, as the daemon's directory labels it: its session name, else its session.
    pub name: MemberName,
    /// The member's session, which its messages are kept under: the one a ring of them reaches, whichever session
    /// `name` names by then.
    pub session: CompanySession,
    /// Its unread messages in the daemon's range that prompt: an ask, an offer, an answer to its own ask, the watcher's
    /// notice.
    pub ids: Vec<Prompting>,
}

/// So long a notice lies unread before it wakes a member whose session is down.
pub const OVERDUE: Duration = Duration::from_secs(30 * 60);

/// A member's notices that lay unread for [`OVERDUE`]: they wake it where no session of it runs, and ring nobody.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Overdue {
    /// The member's name.
    pub name: MemberName,
    /// Its session.
    pub session: CompanySession,
    /// The notices, in the order logged.
    pub ids: Vec<MessageId>,
}

/// An unread message that prompts its member.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Prompting {
    /// The message.
    pub id: MessageId,
    /// Whether it also rings the member's launcher; a Claude member is woken for every prompting message.
    pub summons: bool,
}

/// `msg.send`: send one message from the caller.
pub struct SendRoute;

impl Route for SendRoute {
    const NAME: &'static str = "msg.send";
    type Ask = Outgoing;
    type Answer = SentTo;
}

/// `msg.inbox`: the caller's messages with their bodies, oldest first. Reading them marks nothing read: a message
/// stays unread until `msg.read` names it.
pub struct InboxRoute;

impl Route for InboxRoute {
    const NAME: &'static str = "msg.inbox";
    type Ask = InboxAsk;
    type Answer = Vec<Received>;
}

/// Which of the caller's messages `msg.inbox` answers; the default, and each field an ask leaves out, is every unread
/// one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct InboxAsk {
    /// Every message to or from the caller's session, read or not.
    pub all: bool,
    /// Only messages numbered above this one, so a caller that saw up to it reads only what came after.
    pub after: Option<MessageId>,
}

/// The member a request comes from, and the session it asks in.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asking {
    /// The member's name on the staff.
    pub name: MemberName,
    /// The member's id on the roster: its inbox's key, the sender its messages log, and the recipient a message to
    /// it names.
    pub member: CompanySession,
    /// The session the request comes from; a Claude session that joined as the member differs from `member`.
    pub session: CompanySession,
}

/// `msg.read`: mark the caller's messages read.
pub struct ReadRoute;

impl Route for ReadRoute {
    const NAME: &'static str = "msg.read";
    type Ask = Vec<MessageId>;
    /// The ones it marked: those of the asked that were the caller's and unread, which `co msg read` names.
    type Answer = Vec<MessageId>;
}

/// `msg.find`: the newest of the caller's messages, read or not, that an ask describes. The daemon looks through its log
/// from its end, no further than it needs, and keeps no more of it than it answers. It marks nothing read.
pub struct FindRoute;

impl Route for FindRoute {
    const NAME: &'static str = "msg.find";
    type Ask = FindAsk;
    type Answer = FoundMail;
    const WRITES: bool = false;
}

/// Which messages `msg.find` answers: those that meet every field it gives.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FindAsk {
    /// Words that all stand in the text, in any case.
    pub words: Vec<String>,
    /// The member it is from or to.
    pub with: Option<MemberName>,
    /// The member that sent it.
    pub from: Option<MemberName>,
    /// The member that received it.
    pub to: Option<MemberName>,
    /// The moment it was sent at, or later.
    pub since: Option<Timestamp>,
    /// How many to answer, the newest.
    pub limit: usize,
}

/// What `msg.find` answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoundMail {
    /// Whether the ask describes older ones too.
    pub more: bool,
    /// The newest of them, oldest first, no more than the ask's limit.
    pub newest: VecDeque<Received>,
}

/// `msg.show`: one message the caller sent or received; another member's id refuses like a missing one.
pub struct ShowRoute;

impl Route for ShowRoute {
    const NAME: &'static str = "msg.show";
    type Ask = MessageId;
    type Answer = Received;
    const WRITES: bool = false;
}

/// `msg.wait`: the caller's messages once some are due, or none once the ask's time passes. One ask is one poll, at
/// most [`WaitRoute::POLL`] long; a member waiting longer asks again.
pub struct WaitRoute;

impl WaitRoute {
    /// The longest one ask waits, so a caller that went away holds the daemon's thread no longer.
    pub const POLL: Duration = Duration::from_secs(60);
}

impl Route for WaitRoute {
    const NAME: &'static str = "msg.wait";
    type Ask = WaitAsk;
    type Answer = Option<Arrived>;
    const WRITES: bool = false;
}

/// One `msg.wait` poll.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WaitAsk {
    /// How long it may wait, at most [`WaitRoute::POLL`].
    pub poll: Duration,
    /// Whether the wait starts with it: its first look answers every unread message at once.
    pub first: bool,
}

/// `msg.prompt`: whether a mod that delivers prompts the caller's session now and with which messages, or what a harness
/// launcher hands its member. It writes nothing: the prompt's own hook posts the messages, [`PostRoute`].
pub struct PromptRoute;

impl Route for PromptRoute {
    const NAME: &'static str = "msg.prompt";
    type Ask = ();
    type Answer = Delivery;
    const WRITES: bool = false;
}

/// What `msg.prompt` delivers now.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Delivery {
    /// Nothing: none unread prompts, or the owner's hold or a person's stop keeps the member from its mail.
    Nothing,
    /// Ask again after this: the quiet window the first message that prompts opened, or a wake of the session, runs
    /// on.
    Wait(Duration),
    /// Every unread message the member hears, oldest first, notices included.
    Carries(Vec<Received>),
}

/// `msg.post`: the member's unread messages that the calling conversation holds no delivery of, oldest first, at once,
/// past the quiet window, as many as fit the caller's text whole, each recorded as posted to it. `co hook post` adds
/// them to a prompt or to the tool result a working session reads next, `co hook stop` to its block. None while the
/// owner's hold or a person's stop keeps the member from its mail, or while a watcher's wake of it runs: the wake
/// carries them. A message posted before counts as read once the conversation's transcript holds it, and is posted
/// again when the model answered without it.
pub struct PostRoute;

impl Route for PostRoute {
    const NAME: &'static str = "msg.post";
    type Ask = PostAsk;
    type Answer = Posted;
    const WRITES: bool = false;
}

/// What `msg.post` is asked.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PostAsk {
    /// The Claude conversation that takes the messages; none when its hook's input names none.
    pub conversation: Option<SessionId>,
    /// The room left for them in the hook's text.
    pub room: HookRoom,
    /// The numbers of the pull requests the tool call names, each of which begins the member's asks about it.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub requests: BTreeSet<u64>,
    /// The workflow runs the tool call started.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub runs: BTreeSet<RunRef>,
    /// The stamp of the settings its session runs with; none where they have none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<SettingsStamp>,
}

/// What `msg.post` answers: the messages it posted, and how far into its log and the decisions log the daemon read,
/// so a caller that finds neither longer knows nothing came since.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Posted {
    /// The messages posted; none when nothing is new.
    pub shown: Shown,
    /// Whether to ask again though the log stands: a delivery the transcript has not shown yet, a message that did not
    /// fit, or one a stop, a wake or a hold keeps back.
    pub pending: bool,
    /// The file the daemon appends to.
    pub log: PathBuf,
    /// How much of it the answer read.
    pub end: u64,
    /// The decisions log and how much of it the answer read; none while there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decisions: Option<LogEnd>,
    /// The staff log and how much of it there was: it says which chat runs which action. None where there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub staff: Option<LogEnd>,
}

/// How many records the daemon's mailroom has appended: it rises on every append, a read mark and a delivery too, so
/// it moves whenever the due set can change.
#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    Serialize,
    Deserialize,
)]
#[serde(transparent)]
pub struct Seq(pub u64);

/// A `msg.due` ask: the due set once the mailroom has appended past `after` or a normal turn end counted past
/// `served`, else at `until`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DueAsk {
    /// The append the asker's last answer was as of; a log past it answers at once.
    pub after: Seq,
    /// The count of normal turn ends the asker's last answer was as of; a count past it answers at once.
    #[serde(default)]
    pub served: u64,
    /// When to answer with no append; the daemon waits no longer than [`WaitRoute::POLL`].
    pub until: Timestamp,
}

/// Every member's messages a ring is due for, as of one append.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DueSet {
    /// The append this set is as of, the next ask's `after`.
    pub seq: Seq,
    /// How many normal turn ends members' Stop hooks counted (`msg.ended`): a rise says the plan
    /// answers again. The next ask's `served`.
    #[serde(default)]
    pub served: u64,
    /// Each member with messages due, all of them, not a change since `after`.
    pub due: Vec<Due>,
    /// Each member with overdue notices, which prompt nobody.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub overdue: Vec<Overdue>,
    /// When the next member's quiet window ends, or a notice gets overdue, with no append: the ringer asks
    /// again then. None while nothing waits for a time.
    #[serde(default)]
    pub opens: Option<Timestamp>,
}

/// `msg.due`: every member's messages a ring is due for, ids only, so the ringer reads no text or sender. The ask
/// waits for the mailroom's next append, as `msg.wait` does, so the ringer asks again only when something happened.
pub struct DueRoute;

impl Route for DueRoute {
    const NAME: &'static str = "msg.due";
    type Ask = DueAsk;
    type Answer = DueSet;
}

/// `msg.ended`: the caller's turn ended without an API error, which its Stop hook says at each normal turn end: the
/// plan answers again, so the ringer rings again each session a usage limit stopped, and the model read each message
/// the turn took.
pub struct EndedRoute;

impl Route for EndedRoute {
    const NAME: &'static str = "msg.ended";
    type Ask = ();
    type Answer = ();
}

/// The most messages one `msg.handover` names as its wake's, so one call stays bounded.
pub const WOKEN_LIMIT: usize = 200;

/// A `msg.handover` ask: `member`'s wake for `woken`, started at `since`, has ended while a session of the member ran
/// beside it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandoverAsk {
    /// The member whose wake ended.
    pub member: CompanySession,
    /// The messages the wake was woken for, as the ringer recorded them: one to [`WOKEN_LIMIT`] messages to `member`,
    /// each once.
    pub woken: Vec<MessageId>,
    /// When the wake's claude started: no later than now, and no earlier than the first message naming `member`.
    pub since: At,
}

/// What `msg.handover` told the member.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct HandedOver {
    /// The notice, and the member it reached.
    pub notice: SentTo,
    /// The messages the member sent at `since` or later, the wake's among them.
    pub sent: Vec<MessageId>,
}

/// `msg.handover`: tells a member that its wake has ended, which messages it was woken for and which it sent, in a
/// notice from `co-watch`, which prompts the member. Served to any peer, as `msg.due` is: the ringer runs as no member.
/// The daemon checks the woken messages against its mailroom, reads what the member sent from it, and writes the text
/// itself.
pub struct HandoverRoute;

impl Route for HandoverRoute {
    const NAME: &'static str = "msg.handover";
    type Ask = HandoverAsk;
    type Answer = HandedOver;
}

/// A `msg.unpublished` ask: the task store's publisher stopped as `stall` says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnpublishedAsk {
    /// Why nothing is published.
    pub stall: Stall,
}

/// `msg.unpublished`: tells the managers that the task store is not published, in a notice from `co-watch`. Served to
/// any peer, as `msg.due` is: the publisher runs as no member. The daemon reads what origin's branch lacks from the
/// store itself, refuses a failing publish younger than co-store's `LATE`, tells each stall of one backlog once, and
/// writes the text itself.
pub struct UnpublishedRoute;

impl Route for UnpublishedRoute {
    const NAME: &'static str = "msg.unpublished";
    type Ask = UnpublishedAsk;
    type Answer = SentTo;
}

/// A `msg.sized` ask: `member`'s wake read `tokens` of context in its last call, more than its `limit`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SizedAsk {
    /// The member whose wake read it.
    pub member: CompanySession,
    /// The context its last call read, in tokens.
    pub tokens: u64,
    /// The context its conversation is compacted at.
    pub limit: u64,
}

/// `msg.sized`: tells the managers that a member's wake read more context than a compacted wake does, in a notice from
/// `co-watch`. Served to any peer, as `msg.due` is; the ringer asks once per crossing.
pub struct SizedRoute;

impl Route for SizedRoute {
    const NAME: &'static str = "msg.sized";
    type Ask = SizedAsk;
    type Answer = SentTo;
}

/// A `msg.unwoken` ask: `member`'s wake failed, so its messages wait for the next one.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnwokenAsk {
    /// The member whose wake failed.
    pub member: CompanySession,
}

/// `msg.unwoken`: tells the team leads that a member's wake failed, in a notice from `co-watch`. Served to any peer, as
/// `msg.due` is; the ringer asks once for one reason while wakes go on failing for it.
pub struct UnwokenRoute;

impl Route for UnwokenRoute {
    const NAME: &'static str = "msg.unwoken";
    type Ask = UnwokenAsk;
    type Answer = SentTo;
}

/// A `msg.uncalled` ask: no call through another chat started the one of `member`, whose process ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UncalledAsk {
    /// The member whose chat did not start.
    pub member: CompanySession,
    /// Since when nothing calls it any more; none from a ringer that does not say.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub since: Option<At>,
    /// Why, as far as the ringer sees it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<Unstarted>,
}

/// Why a member's chat does not start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", tag = "kind")]
pub enum Unstarted {
    /// The chat opens `opens`, of which no history lies on this machine.
    Gone {
        /// The conversation that the chat opens.
        opens: SessionId,
    },
    /// The chat opens `opens`, and its member goes on in `runs`: a call would start it in the one that the member left.
    Elsewhere {
        /// The conversation that the chat opens.
        opens: SessionId,
        /// The one that its member goes on in.
        runs: SessionId,
    },
}

/// `msg.uncalled`: tells the managers that a member's chat did not start, in a notice from `co-watch`. Served to any
/// peer, as `msg.due` is; the ringer asks once for the calls of one chat.
pub struct UncalledRoute;

impl Route for UncalledRoute {
    const NAME: &'static str = "msg.uncalled";
    type Ask = UncalledAsk;
    type Answer = SentTo;
}

/// A `msg.limited` ask: `member`'s live session sits idle after a turn its plan's usage limit ended, and the plan
/// answers again.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LimitedAsk {
    /// The member whose turn the limit ended.
    pub member: CompanySession,
}

/// `msg.limited`: tells that member to go on, in a notice from `co-watch`, which rings its session. Served to any
/// peer, as `msg.due` is; the ringer asks once per stop.
pub struct LimitedRoute;

impl Route for LimitedRoute {
    const NAME: &'static str = "msg.limited";
    type Ask = LimitedAsk;
    type Answer = SentTo;
}

/// A `msg.unheard` ask: `member`'s live session was rung twice for `ids` and sits idle.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnheardAsk {
    /// The member that was rung.
    pub member: CompanySession,
    /// The messages it was rung for.
    pub ids: Vec<MessageId>,
}

/// `msg.unheard`: tells the sender of each message the member still has not read, one notice from `co-watch` a
/// sender, and answers those notices. Served to any peer, as `msg.due` is.
pub struct UnheardRoute;

impl Route for UnheardRoute {
    const NAME: &'static str = "msg.unheard";
    type Ask = UnheardAsk;
    type Answer = Vec<SentTo>;
}

/// `msg.held`: tells the members of the owner's hold, or of its lift, in a notice from `co-watch`. The ask carries
/// nothing: the daemon reads the roster for which word is due, posts each hold's and each lift's once, and answers what
/// it posted, none when it was posted already or reaches no one. A manager alone asks.
pub struct HeldRoute;

impl Route for HeldRoute {
    const NAME: &'static str = "msg.held";
    type Ask = ();
    type Answer = Option<Told>;
}

/// What `msg.held` answers: the notice it posted, as `co msg send` answers a message, and the address it went to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Told {
    /// The address, as the log keeps it: the one member's session, or which members it went to in words, such as `every
    /// live member`.
    pub address: String,
    /// The notice and who got it.
    pub sent: SentTo,
}

/// `msg.lent`: whether the caller's chat holds a conversation that is lent to it for a summary.
pub struct LentRoute;

impl Route for LentRoute {
    const NAME: &'static str = "msg.lent";
    type Ask = ();
    type Answer = bool;
    const WRITES: bool = false;
}

/// `msg.stands`: the line the caller reads first while something keeps it from its work, which `co msg inbox` and
/// `co msg wait` print before their own output: the owner's hold of the staff, else co-session's `Stopped::line` for a
/// person's stop of the caller, with the staff's names.
pub struct StandsRoute;

impl Route for StandsRoute {
    const NAME: &'static str = "msg.stands";
    type Ask = ();
    type Answer = Option<String>;
    const WRITES: bool = false;
}
