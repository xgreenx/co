//! An ask for a review or to a role that moves, unbegun, from the member that holds it to a free one: its asker stays its
//! sender and its words stay as they are.

use std::{
    collections::BTreeSet,
    fmt,
};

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
            Read,
            Record,
            Sent,
            Wake,
        },
    },
    msg::{
        acted::Named,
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
        let word = |member: &str, text: String| {
            WatcherNotice::to_member(member, text, at, Wake::Ride)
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
        let named = match self.pr {
            Some(pr) => BTreeSet::from([pr.clone().into()]),
            None => Named::in_text(&ask.text),
        };
        let left = mailroom.placed(word(self.from, left), &named, None);
        let mut records = vec![Record::Sent(left.sent(id))];
        // The watcher reads nothing.
        if ask.sender != WATCHER {
            let reads = mailroom.of_asked(word(&ask.sender, reads), ask);
            records.push(Record::Sent(reads.sent(id.next())));
        }
        Some(([vec![Record::Sent(moved)], records].concat(), to.to_owned()))
    }
}

impl Mailroom {
    /// What moves each open ask that a member has of one piece of theirs there, at `at`: its words and its sender stay, and
    /// one that was read counts as read there too. One that is parked, that the owner or a chat sent, or that carries a
    /// question stays with its member.
    fn to_pieces(&self, at: At) -> Vec<Record> {
        let mut records = Vec::new();
        let mut id = self.next_id();
        for (member, ask) in self.open_asks() {
            let sent = &ask.sent;
            let stays = sent.action().is_some()
                || sent.to.len() != 1
                || !ask.queued()
                || sent.word().is_some()
                || sent.is_from_chat()
                || sent.meeting.is_some()
                || self.question_of(sent.id).is_some();
            let piece = (!stays).then(|| self.piece_of(member, sent)).flatten();
            let Some(piece) = piece else {
                continue;
            };
            let read = |id: MessageId, at: At| {
                Record::Read(Read {
                    id,
                    reader: member.to_owned(),
                    at,
                })
            };
            let moved = Sent {
                id,
                at,
                answer: false,
                follows: None,
                reply: Some(sent.id),
                moved_from: Some(member.to_owned()),
                ..sent.clone()
            };
            records.push(Record::Sent(moved.at_piece(&piece)));
            records.push(match ask.read {
                Some(since) => read(id, since),
                None => read(sent.id, at),
            });
            id = id.next();
        }
        records
    }
}

impl WatcherSends {
    /// Moves each open ask that lies with a member and is about one piece of theirs there, for whoever works on it.
    pub fn move_to_pieces(&self) -> Result<(), NoticeError> {
        let at: At = self.clock.now().into();
        if self.room.read(|mailroom| mailroom.to_pieces(at).is_empty()) {
            return Ok(());
        }
        let staged =
            |mailroom: &Mailroom| Ok::<_, NoticeError>((mailroom.to_pieces(at), ()));
        self.room
            .append(staged, |_, ()| ())
            .map_err(|e| e.or(NoticeError::from))
    }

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
