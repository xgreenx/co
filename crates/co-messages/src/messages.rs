//! Posts and deliveries between members, and what wakes a member's session.

pub mod ended;
pub mod inbox;
mod lately;
pub mod lists;
pub mod mailroom;
pub mod presses;
pub mod questions;
pub(crate) mod recent;
pub mod record;
pub mod room;
pub mod shown;
pub mod taken;
pub mod traffic;

use std::collections::HashSet;
use std::sync::LazyLock;
use std::time::Duration;

use co_core::company::OWNER;
use co_core::{At, CompanySession, MANAGER, MemberName, PullRequestRef, StoreJson, WordId};
use co_store::roster::Directory;
use jiff::Timestamp;
use serde::Serialize;

use record::{Awaited, AwaitedLater, Ending, Merge, MergeLine, MessageId, Sent, Wake};

use crate::envelope::Received;
use crate::msg::moved::MovedFrom;

pub use co_core::{PANEL, WATCHER};
/// The watcher's word to every live session when the owner's hold starts.
pub static HELD: LazyLock<String> =
    LazyLock::new(|| format!("{OWNER} stops all work: end your turn and start nothing until the lift."));
/// The watcher's word when the owner lifts the hold.
pub static LIFTED: LazyLock<String> =
    LazyLock::new(|| format!("{OWNER} lifts the hold: go on with your work. What came meanwhile is in your inbox."));
/// How long the same text to the same address, unanswered, is the earlier message rather than a new one.
pub const RESENT: Duration = Duration::from_secs(120);

/// A notice of the watcher's before the mailroom numbers it, as Python's `notice` and `from_watcher` log one.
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
            moved_from: None,
            follows: None,
            offer: false,
            wake: Some(self.wake),
        }
    }
}

impl MergeLine {
    /// The watcher's notice to this line's author that its pull request merged as `merge`, at `at`. It rides when the
    /// head merged is the one the line named; another head was merged without its author's word, so that one prompts
    /// and names both.
    pub fn merged(&self, merge: &Merge, at: At) -> WatcherNotice {
        let (text, wake) = if merge.head == self.sha {
            (format!("{} merged at {}.", self.pr, merge.commit), Wake::Ride)
        } else {
            (
                format!(
                    "{} merged at {} from head {}, not {} as your merge line named: check what merged.",
                    self.pr, merge.commit, merge.head, self.sha
                ),
                Wake::Now,
            )
        };
        WatcherNotice {
            address: self.by.clone(),
            to: vec![self.by.clone()],
            text,
            at,
            wake,
        }
    }
}

impl Awaited {
    /// The watcher's message to `by`, who added `items`, that `ending` of `pr` at `at` took them off the owner's list.
    /// It prompts: what waited on the owner goes on now.
    pub(crate) fn ended(by: &str, items: &[&Awaited], pr: &PullRequestRef, ending: &Ending, at: At) -> WatcherNotice {
        Awaited::off(by, items, format!("{pr} {ending} at {at}"), at, Wake::Now)
    }

    /// The watcher's message to `by`, who added `items`, that `what` took them off the owner's list at `at`.
    pub(crate) fn off(by: &str, items: &[&Awaited], what: String, at: At, wake: Wake) -> WatcherNotice {
        let mut text = format!("{what}. Off the owner's list:");
        for item in items {
            text.push_str(&format!("\n- {}: {}", item.n, item.what));
        }
        WatcherNotice {
            address: by.to_owned(),
            to: vec![by.to_owned()],
            text,
            at,
            wake,
        }
    }
}

impl Awaited {
    /// The watcher's message to who added it that the owner put it off, or took it back, as `later` says.
    pub(crate) fn moved(&self, later: &AwaitedLater) -> WatcherNotice {
        let (n, word) = (self.n, later.word);
        let text = match later.until {
            Some(until) => {
                let until = Timestamp::from(until).strftime("%Y-%m-%d %H:%M");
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
        WatcherNotice {
            address: self.by.clone(),
            to: vec![self.by.clone()],
            text,
            at: later.at,
            wake: Wake::Ride,
        }
    }
}

impl Sent {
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

    /// Whether `member` may open it: its sender, or a member it went to.
    pub fn opens_to(&self, member: &str) -> bool {
        self.sender == member || self.to.iter().any(|to| to == member)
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
            || self.sender == WATCHER && (self.text == *HELD || self.text == *LIFTED)
            || directory.holds(MANAGER, &self.sender)
    }

    /// Whether it starts a harness member's turn: an answer that asks none back never does, so two launchers never
    /// forward to each other with no person between.
    pub fn summons(&self) -> bool {
        self.prompts() && !self.closes()
    }

    /// Whether it answers a message of its recipient's and asks nothing back: it closes as it is read.
    pub fn closes(&self) -> bool {
        self.follows.is_some() || self.answer && !self.asks_back
    }

    /// Whether the turn it summons owes its sender a private answer: a notice, an answer that closes, a meeting's
    /// message, the watcher's and the panel's ask none.
    pub fn asks_answer(&self) -> bool {
        !self.notice && !self.closes() && self.meeting.is_none() && self.sender != WATCHER && self.sender != PANEL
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
        (self.notice || self.offer) && !(self.sender == WATCHER && self.text == *HELD)
    }

    /// The message as `co msg inbox` and `co msg show` print it: its head line, its text, and for a meeting's message
    /// the command that answers its sender, run as `co`. `label` names each recipient.
    pub fn show(&self, label: impl Fn(&str) -> String, co: &str) -> String {
        let to: Vec<String> = self.to.iter().map(|member| label(member)).collect();
        let from = self.sender_name();
        let kind = if self.notice {
            " (notice: no answer needed)"
        } else if self.offer {
            " (offer: take it or leave it, no answer needed)"
        } else {
            ""
        };
        let moved = self
            .moved_from
            .as_deref()
            .map(|from| format!(" ({})", MovedFrom(&label(from))))
            .unwrap_or_default();
        let reply = self
            .meeting
            .map(|_| format!("reply to its sender: {co} msg send {from} --body-file -\n"))
            .unwrap_or_default();
        format!(
            "{} from {from} to {} ({}) at {}{kind}{moved}\n{}\n{reply}",
            self.id,
            self.address,
            to.join(", "),
            self.at,
            self.text.trim_end()
        )
    }

    /// Its sender's name on the staff when it was logged, or its sender's session for a line that names none.
    pub fn sender_name(&self) -> &str {
        if self.name.is_empty() { &self.sender } else { &self.name }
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
    fn reaches(&self, member: &str) -> bool {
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
    /// address within [`RESENT`] before it, with the same text and flags, that none of its recipients has written to
    /// the sender since.
    pub fn repeats<'a>(&self, logged: &'a [Sent]) -> Option<&'a Sent> {
        let since = self.at - RESENT;
        let mut answering = HashSet::new();
        for m in logged.iter().rev().take_while(|m| m.at >= since) {
            // A meeting's messages are addressed to the meeting, which no `send` addresses.
            if m.sender == self.sender && m.address == self.address {
                // `reply` too, unlike Python's: an answer resolves the ask it names, so the same text answering
                // another ask is no repeat.
                let flags = |m: &Sent| (m.notice, m.no_deadline, m.answer, m.asks_back, m.offer);
                let same = m.text == self.text
                    && flags(m) == flags(self)
                    && (m.reply, m.follows) == (self.reply, self.follows);
                return (same && m.to.iter().all(|to| !answering.contains(to.as_str()))).then_some(m);
            }
            if m.reaches(&self.sender) {
                answering.insert(m.sender.as_str());
            }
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
}

/// The prompt as the mod reads it, in Python's field order.
#[derive(Serialize)]
struct PromptLine<'a> {
    ids: &'a [MessageId],
    wait_s: u64,
    reminder: &'a str,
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
            reminder: format!(
                "{} company messages for you: {}. Their text is beside this prompt, or comes with your next tool call.",
                named.len(),
                named.join(", ")
            ),
        }
    }

    /// No delivery yet: ask again after `wait`.
    pub fn after(wait: Duration) -> Self {
        Self {
            wait,
            ..Self::default()
        }
    }

    /// The JSON line `co msg prompt` prints for the mod, as the Python co prints it: whole seconds of wait, rounded up.
    pub fn line(&self) -> Result<String, serde_json::Error> {
        let wait_s = self.wait.as_secs() + u64::from(self.wait.subsec_nanos() > 0);
        StoreJson { ascii: true }.write(&PromptLine {
            ids: &self.ids,
            wait_s,
            reminder: &self.reminder,
        })
    }
}

/// Wakes a member's session for its unread messages: the doorbell co-watch and co-staff ring once a message that
/// prompts is logged.
pub trait Ring {
    /// Rings `session`; whether the session took the ring.
    fn ring(&self, session: &CompanySession) -> bool;
}
