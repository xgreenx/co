//! An ask for a review or to a role that moves, unbegun, from the member that holds it to a free one: its asker stays its
//! sender and its words stay as they are.

use std::fmt;

use co_core::{
    At,
    PullRequestRef,
    WATCHER,
    daemon::Route,
};
use co_store::{
    called::called,
    roster::Directory,
};

use crate::{
    messages::{
        WatcherNotice,
        mailroom::Mailroom,
        record::{
            MessageId,
            Record,
            Sent,
            Wake,
        },
    },
    msg::{
        begun::Begun,
        notices::{
            NoticeError,
            WatcherSends,
        },
    },
};

/// `msg.move`: an ask of the caller's that its reader has not begun goes to a free member of the same role, whose name it
/// answers.
pub struct MoveRoute;

impl Route for MoveRoute {
    const NAME: &'static str = "msg.move";
    type Ask = MessageId;
    type Answer = String;
}

/// Where a message's header says that its ask moved: from the member it names.
pub(crate) struct MovedFrom<'a>(pub(crate) &'a str);

impl fmt::Display for MovedFrom<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "moved from {}, who had not begun it", called(self.0))
    }
}

/// An ask for a review of one pull request or to a role, the member that holds it, and who may take it in its place.
#[derive(Debug, Clone, Copy)]
pub struct Move<'a> {
    /// The ask.
    pub ask: MessageId,
    /// The pull request it asks a review of; none for another ask.
    pub pr: Option<&'a PullRequestRef>,
    /// The member that holds it.
    pub from: &'a str,
    /// The members it may go to.
    pub able: &'a [&'a str],
    /// The names of all three.
    pub directory: &'a Directory,
}

impl Move<'_> {
    /// What the move logs at `at`: the ask in the queue of a free member of `able`, and the watcher's word to the
    /// member it leaves and to its asker; with the member it goes to. None once the ask left its member's queue or
    /// was begun, and while no such member is free. A member is free with nothing unread that prompts, nothing in its
    /// queue and no other ask about that pull request.
    fn records(
        &self,
        mailroom: &Mailroom,
        begun: &Begun,
        at: At,
    ) -> Option<(Vec<Record>, String)> {
        let directory = self.directory;
        let ask = mailroom
            .inbox(self.from)
            .queue()
            .find(|ask| ask.id == self.ask)?;
        if begun.holds(self.from, ask.id) {
            return None;
        }
        let free = |member: &&str| {
            let inbox = mailroom.inbox(member);
            inbox.load() == 0
                && inbox.queue().next().is_none()
                && !self.pr.is_some_and(|pr| inbox.asked_about(pr))
        };
        let able: Vec<&str> = self.able.iter().copied().filter(free).collect();
        let to = mailroom.dispatch(&able, &[])?;
        let moved = Sent {
            id: mailroom.next_id(),
            at,
            to: vec![to.to_owned()],
            address: directory.label(to).to_owned(),
            answer: false,
            asks_back: ask.sender == WATCHER,
            follows: None,
            reply: Some(ask.id),
            moved_from: Some(self.from.to_owned()),
            wake: Some(Wake::Now),
            ..ask.clone()
        };
        let (first, second) = (
            called(directory.label(self.from)),
            called(directory.label(to)),
        );
        let word = |member: &str, text: String, id: MessageId| {
            let notice = WatcherNotice::to_member(member, text, at, Wake::Ride);
            Record::Sent(notice.sent(id))
        };
        let (left, reads) = match self.pr {
            Some(pr) => (
                format!("{pr} moved to {second}, who reads it now: don't read it."),
                format!("{second} reads {pr} now: {first} had not begun it."),
            ),
            None => (
                format!("{} moved to {second}: don't answer it.", ask.id),
                format!("{second} has {} now: {first} had not begun it.", ask.id),
            ),
        };
        let id = moved.id.next();
        let mut records = vec![word(self.from, left, id)];
        // The watcher reads nothing.
        if ask.sender != WATCHER {
            records.push(word(&ask.sender, reads, id.next()));
        }
        Some(([vec![Record::Sent(moved)], records].concat(), to.to_owned()))
    }
}

impl WatcherSends {
    /// Who would get `moving` now; none where it stays.
    pub fn next_for(&self, moving: &Move<'_>, begun: &Begun) -> Option<String> {
        let at: At = self.clock.now().into();
        let moved = self
            .room
            .read(|mailroom| moving.records(mailroom, begun, at));
        moved.map(|(_, to)| to)
    }

    /// Moves an ask to a free member, told to the member it leaves and to its asker in the same write, and answers who
    /// holds it now; none where it stays. The ask and who is free are looked at inside the write, so neither an answer
    /// nor a first call just before it leaves two readers, and two moves never pick one member. A look before keeps an
    /// ask that stays from the write.
    pub fn move_on(
        &self,
        moving: &Move<'_>,
        begun: &Begun,
    ) -> Result<Option<String>, NoticeError> {
        let at: At = self.clock.now().into();
        if self.next_for(moving, begun).is_none() {
            return Ok(None);
        }
        let staged = |mailroom: &Mailroom| {
            let (records, to) = moving.records(mailroom, begun, at).unzip();
            Ok::<_, NoticeError>((records.unwrap_or_default(), to))
        };
        self.room
            .append(staged, |_, to| to)
            .map_err(|e| e.or(NoticeError::from))
    }
}
