//! Posts and deliveries between members, and what wakes a member's session.

pub mod ended;
pub mod inbox;
mod lately;
pub mod left_open;
pub mod lists;
pub mod mailroom;
mod orders;
pub mod presses;
pub mod questions;
pub(crate) mod recent;
pub mod record;
pub mod room;
pub mod self_merges;
pub mod shown;
pub mod stops;
pub mod taken;
pub mod traffic;

use std::{
    collections::HashSet,
    fmt,
    sync::LazyLock,
    time::Duration,
};

use co_core::{
    At,
    ChatTaskId,
    CompanySession,
    MANAGER,
    MemberName,
    Minute,
    PullRequestRef,
    Refusal,
    StoreJson,
    TEAM_LEAD,
    WordId,
    company::OWNER,
};
use co_store::{
    Need,
    Needed,
    Stands,
    action::Action,
    order::Subtask,
    roster::{
        Directory,
        Except,
    },
};
use serde::Serialize;

use record::{
    Awaited,
    AwaitedLater,
    CALLS,
    EXCHANGE,
    Ending,
    Merge,
    MergeLine,
    MessageId,
    Sent,
    Until,
    Wake,
};

use crate::{
    envelope::Received,
    msg::acted::AskedAct,
};

pub use co_core::{
    PANEL,
    WATCHER,
};
/// The watcher's word to every live session when the owner's hold starts.
pub static HELD: LazyLock<String> = LazyLock::new(|| {
    format!("{OWNER} stops all work: end your turn and start nothing until the lift.")
});
/// The watcher's word when the owner lifts the hold.
pub static LIFTED: LazyLock<String> = LazyLock::new(|| {
    format!(
        "{OWNER} lifts the hold: go on with your work. What came meanwhile is in your inbox."
    )
});
/// How the watcher's word of a hold that lets rows or tasks go on begins.
static HELD_BUT: LazyLock<String> =
    LazyLock::new(|| format!("{OWNER} stops all work but "));

/// How the watcher's word of rows that go on beside the others begins, and how it ends.
static LET_GO: LazyLock<String> = LazyLock::new(|| format!("{OWNER} lets go on too: "));
const ALL_ELSE: &str = ". What was stopped beside stays stopped until the lift.";

/// The watcher's words of the rows and tasks that a hold lets go on.
pub trait HoldWords {
    /// Its word when the owner holds all work but these.
    fn held_but(&self) -> String;

    /// Its word when the owner lets these go on beside what a hold told before excepts.
    fn let_go(&self) -> String;

    /// Its word of a hold that lets these go on, which may be none.
    fn held(&self) -> String;
}

impl HoldWords for Except {
    fn held_but(&self) -> String {
        let named: Vec<&str> = self.names().collect();
        format!(
            "{}{}: go on with those alone and start nothing else until the lift.",
            *HELD_BUT,
            named.join(", ")
        )
    }

    fn let_go(&self) -> String {
        let named: Vec<&str> = self.names().collect();
        format!("{}{}{ALL_ELSE}", *LET_GO, named.join(", "))
    }

    fn held(&self) -> String {
        match self.is_empty() {
            true => HELD.clone(),
            false => self.held_but(),
        }
    }
}

/// The rows that the watcher's word `text` lets go on; none for any other text.
pub fn lets_go(text: &str) -> Option<Except> {
    let named = text.strip_prefix(LET_GO.as_str())?.strip_suffix(ALL_ELSE)?;
    Some(named.split(", ").map(str::to_owned).collect())
}

/// Whether `text` is the watcher's word of a hold: of either kind, or of rows that go on under it.
pub fn tells_hold(text: &str) -> bool {
    text == *HELD || text.starts_with(HELD_BUT.as_str()) || lets_go(text).is_some()
}

/// How long the same text to the same address, unanswered, is the earlier message rather than a new one.
pub const RESENT: Duration = Duration::from_secs(120);

/// A notice of the watcher's before the mailroom numbers it.
#[derive(Clone, Debug)]
pub struct WatcherNotice {
    /// The address it was sent to, as the log keeps it: a member's session, or a role such as `manager`.
    pub address: String,
    /// Its recipients' sessions.
    pub to: Vec<String>,
    /// What it says.
    pub text: String,
    /// When it is logged.
    pub at: At,
    /// When it reaches its recipients: at once for a line that changes what a member may do now, a line to a manager
    /// or one about the recipient's own pull request; with the next wake for one that can wait.
    pub wake: Wake,
}

impl WatcherNotice {
    /// One to the session `member` alone.
    pub(crate) fn to_member(
        member: &str,
        text: String,
        at: At,
        wake: Wake,
    ) -> WatcherNotice {
        WatcherNotice {
            address: member.to_owned(),
            to: vec![member.to_owned()],
            text,
            at,
            wake,
        }
    }

    /// This one, lying at `action` for whoever works on that.
    pub(crate) fn at_piece(self, action: &Action) -> WatcherNotice {
        WatcherNotice {
            address: action.to_string(),
            to: vec![action.to_string()],
            ..self
        }
    }

    /// One to every manager in `directory`.
    pub(crate) fn to_managers(
        directory: &Directory,
        text: String,
        at: At,
        wake: Wake,
    ) -> Result<WatcherNotice, Refusal> {
        Ok(WatcherNotice {
            address: MANAGER.to_owned(),
            to: directory.resolve(MANAGER)?,
            text,
            at,
            wake,
        })
    }

    /// One to each team lead, or to the managers where the company has none.
    pub(crate) fn to_leads(
        directory: &Directory,
        text: String,
        at: At,
        wake: Wake,
    ) -> Result<WatcherNotice, Refusal> {
        let Ok(to) = directory.resolve(TEAM_LEAD) else {
            return WatcherNotice::to_managers(directory, text, at, wake);
        };
        Ok(WatcherNotice {
            address: TEAM_LEAD.to_owned(),
            to,
            text,
            at,
            wake,
        })
    }

    /// The message it logs as `id`: a notice from [`WATCHER`].
    pub fn sent(self, id: MessageId) -> Sent {
        Sent {
            id,
            at: self.at,
            sender: WATCHER.to_owned(),
            name: WATCHER.to_owned(),
            to: self.to,
            address: self.address,
            text: self.text,
            meeting: None,
            notice: true,
            no_deadline: false,
            answer: false,
            reply: None,
            asks_back: false,
            files: Vec::new(),
            moved_from: None,
            follows: None,
            offer: false,
            wake: Some(self.wake),
            about: None,
            from: None,
            teller: None,
            acts: Vec::new(),
        }
    }
}

impl MergeLine {
    /// The watcher's notice to this line's author that its pull request merged as `merge`, at `at`. Where their row
    /// `goes_on`, as the merge doesn't end it, it prompts them. Else it rides when the head merged is the one the line named; another head was merged without its author's word, so that one prompts
    /// and names both.
    pub fn merged(
        &self,
        merge: &Merge,
        at: At,
        goes_on: Option<&Subtask>,
    ) -> WatcherNotice {
        let (text, wake) = if merge.head == self.sha {
            let merged = format!("{} merged at {}.", self.pr, merge.commit);
            match goes_on {
                Some(row) => (
                    format!("{merged} {row} is open yet: go on with what is left of it."),
                    Wake::Now,
                ),
                None => (merged, Wake::Ride),
            }
        } else {
            (
                format!(
                    "{} merged at {} from head {}, not {} as the merge line {} named: check what merged.",
                    self.pr, merge.commit, merge.head, self.sha, self.id
                ),
                Wake::Now,
            )
        };
        WatcherNotice::to_member(&self.by, text, at, wake)
    }

    /// The watcher's notice to this line's author that its pull request closed unmerged at `at`. It prompts: nobody
    /// merges it any more.
    pub(crate) fn closed(&self, at: At) -> WatcherNotice {
        let text = format!(
            "{} was closed unmerged, which ends the merge line {}.",
            self.pr, self.id
        );
        WatcherNotice::to_member(&self.by, text, at, Wake::Now)
    }
}

/// What came that a member had parked asks until.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Came {
    /// A pull request merged or closed unmerged.
    Settled {
        /// The pull request.
        pr: PullRequestRef,
        /// Whether it closed unmerged.
        closed: bool,
    },
    /// A message needs no answer any more.
    Answered(MessageId),
    /// Another thing that a plan's row can wait for too came, or never does.
    Met {
        /// The need, as its park names it.
        until: String,
        /// How it stands.
        stands: Stands,
    },
}

impl Came {
    /// The event a park names for it.
    pub(crate) fn until(&self) -> Until {
        match self {
            Came::Settled { pr, .. } => Until::Settled(pr.clone()),
            Came::Answered(id) => Until::Answer(*id),
            Came::Met { until, .. } => Until::Need(Need::of(until)),
        }
    }

    /// The watcher's notice to `member` that this came at `at` and returned `asks` to its queue. It prompts: the member
    /// waited for it.
    pub(crate) fn returned(
        &self,
        member: &str,
        asks: &[MessageId],
        at: At,
    ) -> WatcherNotice {
        let asks: Vec<String> = asks.iter().map(MessageId::to_string).collect();
        let text = format!(
            "{self}. Back in your queue, parked until then: {}.",
            asks.join(", ")
        );
        WatcherNotice::to_member(member, text, at, Wake::Now)
    }
}

impl fmt::Display for Came {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Came::Settled { pr, closed: false } => write!(f, "{pr} merged"),
            Came::Settled { pr, closed: true } => write!(f, "{pr} was closed unmerged"),
            Came::Answered(id) => write!(f, "{id} is settled"),
            Came::Met { until, stands } => {
                let needed = Needed {
                    need: Need::of(until),
                    stands: *stands,
                };
                match stands.never() {
                    true => write!(f, "{needed} never comes"),
                    false => write!(f, "{needed} {}", needed.need.what.come()),
                }
            }
        }
    }
}

/// Items that left the owner's list together, all heard of by one member.
#[derive(Clone, Copy)]
pub(crate) struct TakenOff<'a> {
    /// Who added them, or joined them.
    pub(crate) by: &'a str,
    /// The items.
    pub(crate) items: &'a [&'a Awaited],
}

impl TakenOff<'_> {
    /// The watcher's message to who added them that `ending` of `pr` at `at` took them off the owner's list.
    /// It prompts: what waited on the owner goes on now.
    pub(crate) fn ended(
        self,
        pr: &PullRequestRef,
        ending: &Ending,
        at: At,
    ) -> WatcherNotice {
        self.off(format!("{pr} {ending} at {at}"), at, Wake::Now)
    }

    /// The watcher's message to who added them that `what` took them off the owner's list at `at`.
    pub(crate) fn off(self, what: String, at: At, wake: Wake) -> WatcherNotice {
        let mut text = format!("{what}. Off the owner's list:");
        for item in self.items {
            text.push_str(&format!("\n- {}: {}", item.n, item.what));
        }
        WatcherNotice::to_member(self.by, text, at, wake)
    }
}

impl Awaited {
    /// The watcher's message to who added it that the owner put it off, or took it back, as `later` says.
    pub(crate) fn moved(&self, later: &AwaitedLater) -> WatcherNotice {
        let (n, word) = (self.n, later.word);
        let text = match later.until {
            Some(until) => {
                let until = Minute::from(until);
                format!(
                    "{OWNER} put item {n} off ({word}): it comes back at {until} UTC. {}",
                    self.what
                )
            }
            None => format!(
                "{OWNER} took item {n} back ({word}): it waits on {OWNER} again. {}",
                self.what
            ),
        };
        WatcherNotice::to_member(&self.by, text, later.at, Wake::Ride)
    }
}

impl Sent {
    /// Whether the watcher's `duty` told it at `since` or later.
    pub fn is_told(&self, duty: &str, since: At) -> bool {
        let told = self.teller.as_ref().map(|teller| &*teller.duty);
        self.at >= since && told == Some(duty)
    }

    /// Whether it calls its reader to a seat of a change: the ask of the duty that does so, or of the take of the seat, which no
    /// duty tells.
    pub(crate) fn is_call(&self) -> bool {
        let told = self.teller.as_ref().map(|teller| &*teller.duty);
        self.sender == WATCHER && !self.notice && told.is_none_or(|duty| duty == CALLS)
    }

    /// Whether a chat hears it that holds a conversation lent at `since`: what that is asked, the owner's word and the
    /// watcher's of a hold. All else is its member's own and waits.
    pub fn reaches_lent(&self, since: At) -> bool {
        let is_hold = self.sender == WATCHER && tells_hold(&self.text);
        self.is_told(EXCHANGE, since) || self.word().is_some() || is_hold
    }

    /// When it reaches its recipient: as logged, or for an older line as it did then, at once for a
    /// message, an answer and any notice of the watcher's.
    pub fn wakes(&self) -> Wake {
        self.wake
            .unwrap_or(if !self.notice || self.answer || self.sender == WATCHER {
                Wake::Now
            } else {
                Wake::Ride
            })
    }

    /// The owner's word it carries; none for any other sender's.
    pub fn word(&self) -> Option<WordId> {
        self.sender.parse().ok()
    }

    /// Whether somebody in a chat sent it.
    pub fn is_from_chat(&self) -> bool {
        self.sender.parse::<ChatTaskId>().is_ok()
    }

    /// Whether its sender, a member, waits for words back (`--ask`), which no other write of its reader's stands for.
    pub fn wants_words(&self) -> bool {
        self.asks_back && self.sender != WATCHER
    }

    /// The pull request whose verdict alone answers it, by its acts. A member's ask from before an ask said its acts names
    /// none, so the only link of its text tells it.
    pub fn sole_verdict(&self) -> Option<PullRequestRef> {
        match self.acts.is_empty() {
            true if self.asks_back || self.sender == WATCHER => None,
            true => PullRequestRef::sole_link(&self.text),
            false => AskedAct::sole_verdict(&self.acts).cloned(),
        }
    }

    /// The action it went to; none for one to members.
    pub fn action(&self) -> Option<Action> {
        let address = self.to.first().filter(|to| Action::is_named(to))?;
        address.parse().ok()
    }

    /// The draft, lying at `action` for whoever works on that.
    pub fn at_piece(self, action: &Action) -> Sent {
        Sent {
            to: vec![action.to_string()],
            address: action.to_string(),
            ..self
        }
    }

    /// Whether `to` is an action, which its recipients are then.
    pub(crate) fn waits_at(to: &[String]) -> bool {
        to.iter().any(|to| Action::is_named(to))
    }

    /// Whether `member` may open it: its sender, or a member it went to.
    pub fn opens_to(&self, member: &str) -> bool {
        self.sender == member || self.reaches(member)
    }

    /// Whether it prompts its recipient's session now; any other rides with the session's next wake.
    pub fn prompts(&self) -> bool {
        self.wakes() == Wake::Now
    }

    /// Whether it ends its recipient's quiet window at once: a line from the owner or a manager, an
    /// answer to the recipient's own ask, which unblocks it, or the watcher's word of the owner's hold or lift.
    pub fn rushes(&self, directory: &Directory) -> bool {
        self.sender == PANEL
            || self.word().is_some()
            || self.answer
            || self.sender == WATCHER && (tells_hold(&self.text) || self.text == *LIFTED)
            || directory.held_by(&self.sender).any(|role| role == MANAGER)
    }

    /// Whether it starts a harness member's turn: an answer that asks none back never does, so two launchers never
    /// forward to each other with no person between.
    pub fn summons(&self) -> bool {
        self.prompts() && !self.closes()
    }

    /// Whether it answers a message of its recipient's and asks nothing back: it closes as it is read.
    pub fn closes(&self) -> bool {
        self.follows.is_some() || self.answer && !self.asks_back && self.acts.is_empty()
    }

    /// Whether the turn it summons owes its sender a private answer: a notice, an answer that closes, a meeting's
    /// message, the panel's and the watcher's ask none, but for a watcher's that says it does.
    pub fn asks_answer(&self) -> bool {
        let owed = self.sender != WATCHER || self.asks_back;
        !self.notice
            && !self.closes()
            && self.meeting.is_none()
            && owed
            && self.sender != PANEL
    }

    /// Whether it is an ask of `member`'s: a message to it from another member that owes a private answer,
    /// and no offer. It stays in the member's queue until the member answers it, hands it on or
    /// parks it.
    pub fn asks(&self, member: &str) -> bool {
        self.reaches(member) && self.sender != member && self.asks_answer() && !self.offer
    }

    /// Whether it asks its recipient for nothing: a notice or an offer, but for the watcher's word of the owner's hold,
    /// which no step may run over unread.
    pub fn quiet(&self) -> bool {
        (self.notice || self.offer) && !(self.sender == WATCHER && tells_hold(&self.text))
    }

    /// Its sender's name on the staff when it was logged, or its sender's session for a line that names none.
    pub fn sender_name(&self) -> &str {
        if self.name.is_empty() {
            &self.sender
        } else {
            &self.name
        }
    }

    /// Its sender as a member: [`Self::sender_name`], or its sender's session where that text is no name. None, with a
    /// warning, where neither is one: no session reads such a message, so it holds nobody up.
    pub(crate) fn member(&self) -> Option<MemberName> {
        [self.sender_name(), &self.sender]
            .into_iter()
            .find_map(|text| text.parse().ok())
            .or_else(|| {
                tracing::warn!(id = %self.id, sender = ?self.sender, "co_messages::messages::Sent::member: no name");
                None
            })
    }

    /// Whether it went to `member`.
    pub(crate) fn reaches(&self, member: &str) -> bool {
        self.to.iter().any(|to| to == member)
    }

    /// The draft with no ask to resolve: an answer to `follows`, or with none a message of its own.
    pub(crate) fn unlinked(self, follows: Option<MessageId>) -> Sent {
        Sent {
            answer: false,
            reply: None,
            asks_back: false,
            follows,
            ..self
        }
    }

    /// The message of `logged`, in the order logged, that this draft repeats: its sender's latest one to the same
    /// address within [`RESENT`] before it, with the same text, flags and row, that nobody answered and none of its
    /// recipients has written to the sender since.
    pub fn repeats<'a>(&self, logged: &'a [Sent]) -> Option<&'a Sent> {
        let since = self.at - RESENT;
        let (mut answering, mut answered) = (HashSet::new(), HashSet::new());
        for m in logged.iter().rev().take_while(|m| m.at >= since) {
            // A meeting's messages are addressed to the meeting, which no `send` addresses.
            if m.sender == self.sender && m.address == self.address {
                // `reply` too: an answer resolves the ask it names, so the same text answering
                // another ask is no repeat.
                let flags =
                    |m: &Sent| (m.notice, m.no_deadline, m.answer, m.asks_back, m.offer);
                let same = m.text == self.text
                    && m.files == self.files
                    && flags(m) == flags(self)
                    && (m.reply, m.follows) == (self.reply, self.follows)
                    && m.about == self.about
                    && m.acts == self.acts;
                let open = !answered.contains(&m.id)
                    && m.to.iter().all(|to| !answering.contains(to.as_str()));
                return (same && open).then_some(m);
            }
            if m.reaches(&self.sender) {
                answering.insert(m.sender.as_str());
            }
            answered.extend(m.reply.filter(|_| m.answer).into_iter().chain(m.follows));
        }
        None
    }
}

/// What a mod that delivers prompts a session with: the unread messages it names, by id, and the prompt that names them
/// and their senders; or, with none, how long the recipient's quiet window still runs. No message's text is in it: a
/// plugin's prompt stands in the user's place, and a body there would read as the user's words.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Prompt {
    /// The messages it names.
    pub ids: Vec<MessageId>,
    /// How long the quiet window still runs before a delivery.
    pub wait: Duration,
    /// The visible prompt.
    pub reminder: String,
    /// Whether its conversation is shortened before the messages come.
    pub compact: bool,
}

/// What stands between the number of a prompt's messages and their names.
const NAMES: &str = " company messages for you: ";
/// What stands behind their names.
const BESIDE: &str =
    ". Their text is beside this prompt, or comes with your next tool call.";

/// The prompt as the mod reads it, its fields in the order the mod was written for.
#[derive(Serialize)]
struct PromptLine<'a> {
    ids: &'a [MessageId],
    wait_s: u64,
    reminder: &'a str,
    /// The arguments of the mod's `/compact`: none, so that the summary is Claude Code's own.
    #[serde(skip_serializing_if = "Option::is_none")]
    compact: Option<&'a str>,
}

impl Prompt {
    /// The prompt that names `messages`.
    pub fn naming(messages: &[Received]) -> Self {
        let envelopes = || messages.iter().map(|received| &received.message.envelope);
        let named: Vec<String> = envelopes()
            .map(|envelope| format!("{} from {}", envelope.id, envelope.name))
            .collect();
        Self {
            ids: envelopes().map(|envelope| envelope.id).collect(),
            wait: Duration::ZERO,
            reminder: format!("{}{NAMES}{}{BESIDE}", named.len(), named.join(", ")),
            compact: false,
        }
    }

    /// The messages that `prompt` names, where it is one that [`Prompt::naming`] made; none for any other.
    pub fn named_in(prompt: &str) -> Vec<MessageId> {
        let named = prompt.split_once(NAMES).and_then(|(count, rest)| {
            Some((count.parse::<usize>().ok()?, rest.strip_suffix(BESIDE)?))
        });
        let Some((count, named)) = named else {
            return Vec::new();
        };
        let ids: Vec<MessageId> = named
            .split(", ")
            .filter_map(|one| one.split_once(" from ")?.0.parse().ok())
            .collect();
        match ids.len() == count {
            true => ids,
            false => Vec::new(),
        }
    }

    /// No delivery yet: ask again after `wait`.
    pub fn after(wait: Duration) -> Self {
        Self {
            wait,
            ..Self::default()
        }
    }

    /// The JSON line `co msg prompt` prints for the mod: whole seconds of wait, rounded up.
    pub fn line(&self) -> Result<String, serde_json::Error> {
        let wait_s = self.wait.as_secs() + u64::from(self.wait.subsec_nanos() > 0);
        StoreJson { ascii: true }.write(&PromptLine {
            ids: &self.ids,
            wait_s,
            reminder: &self.reminder,
            compact: self.compact.then_some(""),
        })
    }
}

/// Wakes a member's session for its unread messages: the doorbell co-watch and co-staff ring once a message that
/// prompts is logged.
pub trait Ring {
    /// Rings `session`; whether the session took the ring.
    fn ring(&self, session: &CompanySession) -> bool;

    /// Whether the mod of the chat `by` says that it passes a ring on; none where nothing listens there, or no word came in time.
    fn passes(&self, by: &CompanySession) -> Option<bool>;

    /// Has the chat `by` pass a ring on to `chat`, whose process ended; whether `by` took it.
    fn pass(&self, by: &CompanySession, chat: &CompanySession) -> bool;
}
