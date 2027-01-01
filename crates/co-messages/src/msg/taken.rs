//! `msg.taken`: a member has a message and says no more to it. It is one line of the mailroom's log and no message, and
//! the sender finds it in `co next`.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
};

use co_core::{
    At,
    ChatTaskId,
    MANAGER,
    QuestionId,
    Refusal,
    WATCHER,
    company::{
        OWNER,
        OWNER_WORD,
    },
    daemon::Route,
};
use co_store::{
    action::Action,
    called::called,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    answer::{
        Answer,
        Asking,
    },
    envelope::MessageId,
    messages::{
        WatcherNotice,
        left_open::Owed,
        mailroom::Mailroom,
        record::{
            Read,
            Record,
            Sent,
            Wake,
        },
        taken::Taken,
    },
    msg::{
        acted::{
            Act,
            Missed,
        },
        notices::{
            NoticeError,
            WatcherSends,
        },
        reads::Reading,
    },
    send::Sending,
    word::NO_YES,
};

/// `msg.taken`: the caller has a message.
pub struct TakenRoute;

/// What a mark on a message answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Marked {
    /// The name of the message's sender.
    pub sender: String,
    /// The open question it carries. A mark ends no question, so it stays open.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub question: Option<QuestionId>,
}

impl Route for TakenRoute {
    const NAME: &'static str = "msg.taken";
    type Ask = MessageId;
    type Answer = Marked;
}

impl Answer<TakenRoute> for Sending {
    /// Marks the message, and ends it where it is an open ask of the caller's. Refused are a message that did not reach
    /// the caller, one at an action that somebody else works on now, the owner's word, whose sender reads answers alone, and a merge line, which its merge answers.
    fn answer(&self, asking: &Asking, id: MessageId) -> Result<Marked, Refusal> {
        let member = asking.member.as_str();
        let sent = self
            .room
            .message(id)?
            .filter(|sent| {
                sent.reaches(member)
                    || self.room.read(|mailroom| mailroom.has(member, id))
            })
            .ok_or_else(|| Refusal::new(format!("{id} is no message to you")))?;
        if sent.word().is_some() {
            return Err(Refusal::new(format!(
                "{id} is {OWNER}'s word, and a mark does not reach them: answer it, `co msg send {OWNER_WORD} --re {id} \
                 --body-file -`"
            )));
        }
        if self.room.read(|mailroom| mailroom.ends_merge_line(id)) {
            return Err(Refusal::new(format!(
                "{id} is a merge line: its pull request's merge answers it, and a mark would take it off the list"
            )));
        }
        let reach = self.staff.reach()?;
        let to = reach.directory.heir(&sent.sender);
        let taken = Taken {
            id,
            by: member.to_owned(),
            to: to.to_owned(),
            at: self.now(),
            acts: Vec::new(),
            missed: Vec::new(),
        };
        self.room
            .append(
                |_| Ok::<_, Refusal>((vec![Record::Taken(taken)], ())),
                |_, ()| (),
            )
            .map_err(|e| e.or(|e| Refusal::new(format!("the mark did not log: {e}"))))?;
        Ok(Marked {
            sender: reach.directory.label(to).to_owned(),
            question: self.room.read(|mailroom| mailroom.question_of(id)),
        })
    }
}

impl Mailroom {
    /// Each open ask that came from a chat, one that was handed on too: its number there, who owes the answer, and the
    /// message.
    fn chat_asks(&self) -> impl Iterator<Item = (ChatTaskId, &str, MessageId)> {
        self.open_asks().into_iter().filter_map(|(member, ask)| {
            Some((self.asker(ask).parse().ok()?, member, ask.sent.id))
        })
    }

    /// The numbers from a chat that a member owes an answer to.
    pub fn chats_owed(&self) -> BTreeSet<ChatTaskId> {
        self.chat_asks().map(|(chat, ..)| chat).collect()
    }

    /// Whether a member owes `chat` an answer.
    pub fn owes_chat(&self, chat: ChatTaskId) -> bool {
        self.chat_asks().any(|(owed, ..)| owed == chat)
    }

    /// What ends the asks that brought `chats`: a mark of each member who holds one; none where nobody does.
    pub fn marks_chats(&self, chats: &BTreeSet<ChatTaskId>, at: At) -> Vec<Record> {
        self.chat_asks()
            .filter(|(chat, ..)| chats.contains(chat))
            .map(|(chat, member, id)| {
                Record::Taken(Taken {
                    id,
                    by: member.to_owned(),
                    to: chat.to_string(),
                    at,
                    acts: Vec::new(),
                    missed: Vec::new(),
                })
            })
            .collect()
    }
}

impl Mailroom {
    /// What is told at `at` of `sent`, which lies at `action` that is over: its sender hears that nobody answered it, or read it.
    /// It opens to its sender alone, so a lead who hears it in their place reads its words here; all
    /// leads together read none.
    fn unread_there(&self, action: &Action, sent: &Sent, at: At) -> WatcherNotice {
        let (id, from) = (sent.id, called(sent.sender_name()));
        let what = match self.is_open(id) {
            true => format!(
                "nobody answered {id} from {from} there. Is it still needed? Then ask the team lead of its task."
            ),
            false => format!(
                "nobody read {id} from {from} there. Does it still count? Then send it to the team lead of its task."
            ),
        };
        let text = format!("{action} is over, and {what}");
        let notice = WatcherNotice::to_member(&sent.sender, text, at, Wake::Now);
        let mut notice = self.of_asked(notice, sent);
        if let [to] = notice.to.as_slice()
            && *to != sent.sender
            && !Action::is_named(to)
        {
            notice.text += &Owed::from(sent).to_string();
        }
        notice
    }
}

impl Sent {
    /// What is logged as this open ask of the owner's, which lay at `action`, goes on `to` an address and its members as `id`,
    /// who read below it `why` they are asked. Whoever takes the action next reads no comment that somebody else has, so the
    /// watcher marks it read there.
    pub(crate) fn goes_on(
        &self,
        action: &Action,
        (address, to): (String, Vec<String>),
        why: &str,
        (id, at): (MessageId, At),
    ) -> [Record; 2] {
        let read = Read {
            id: self.id,
            reader: WATCHER.to_owned(),
            at,
        };
        let asked = Sent {
            id,
            at,
            to,
            address,
            text: format!(
                "{}\nFrom co: {why}",
                self.text.strip_suffix(NO_YES).unwrap_or(&self.text)
            ),
            reply: Some(self.id),
            moved_from: Some(action.to_string()),
            ..self.clone()
        };
        [Record::Read(read), Record::Sent(asked)]
    }
}

impl WatcherSends {
    /// Ends what waits at each action of `over`, which nobody works on: its sender hears that nobody answered it, or read it. A
    /// lead who hears so in the place of a worker reads its words there. An open comment of the owner's goes on to the lead that
    /// `over` has for the action, or to the managers.
    pub fn end_at(
        &self,
        over: &BTreeMap<Action, Option<String>>,
    ) -> Result<(), NoticeError> {
        let at: At = self.clock.now().into();
        let waiting = |mailroom: &Mailroom| -> Vec<(Action, Sent)> {
            let unrun = mailroom.unrun().into_iter();
            let ended = unrun.filter(|(action, _)| over.contains_key(action));
            ended.map(|(action, sent)| (action, sent.clone())).collect()
        };
        let waits = self.room.read(waiting);
        if waits.is_empty() {
            return Ok(());
        }
        let directory = self.staff.reach()?.directory;
        let managers = match waits.iter().any(|(_, sent)| sent.word().is_some()) {
            true => directory.resolve(MANAGER)?,
            false => Vec::new(),
        };
        let asked = |action: &Action| match over.get(action).cloned().flatten() {
            Some(lead) => (directory.label(&lead).to_owned(), vec![lead]),
            None => (MANAGER.to_owned(), managers.clone()),
        };
        let records = |mailroom: &Mailroom| -> Vec<Record> {
            let (mut ended, mut told) = (Vec::new(), Vec::new());
            let mut moved = Vec::new();
            let unrun = mailroom.unrun().into_iter();
            let still: BTreeSet<MessageId> = unrun.map(|(_, sent)| sent.id).collect();
            for (action, sent) in
                waits.iter().filter(|(_, sent)| still.contains(&sent.id))
            {
                let id = sent.id;
                let is_ask = mailroom.is_open(id);
                if is_ask && sent.word().is_some() {
                    moved.push((action, sent));
                    continue;
                }
                if sent.sender != WATCHER {
                    told.push(mailroom.unread_there(action, sent, at));
                }
                ended.push(match is_ask {
                    true => Record::Taken(Taken {
                        id,
                        by: WATCHER.to_owned(),
                        to: sent.sender.clone(),
                        at,
                        acts: Vec::new(),
                        missed: Vec::new(),
                    }),
                    false => Record::Read(Read {
                        id,
                        reader: WATCHER.to_owned(),
                        at,
                    }),
                });
            }
            let many = told.len();
            ended.extend(mailroom.numbered(told.into_iter()));
            let ids = mailroom.next_ids().skip(many);
            ended.extend(moved.into_iter().zip(ids).flat_map(|((action, sent), id)| {
                let why = format!(
                    "{action} is over and nobody answered this there, so you are asked."
                );
                sent.goes_on(action, asked(action), &why, (id, at))
            }));
            ended
        };
        self.room
            .append(
                |mailroom| Ok::<_, NoticeError>((records(mailroom), ())),
                |_, ()| (),
            )
            .map_err(|e| e.or(NoticeError::from))
    }

    /// Takes back each open ask of the watcher's that says `text`: a [`Taken`] by the watcher itself, which no answer
    /// is owed to any more.
    pub fn take_back(&self, text: &str) -> Result<(), NoticeError> {
        let at: At = self.clock.now().into();
        let records = |mailroom: &Mailroom| -> Vec<Record> {
            let ids = mailroom.asks_saying(text);
            let taken = |id| Taken {
                id,
                by: WATCHER.to_owned(),
                to: WATCHER.to_owned(),
                at,
                acts: Vec::new(),
                missed: Vec::new(),
            };
            ids.into_iter().map(|id| Record::Taken(taken(id))).collect()
        };
        if self.room.read(|mailroom| records(mailroom).is_empty()) {
            return Ok(());
        }
        self.room
            .append(
                |mailroom| Ok::<_, NoticeError>((records(mailroom), ())),
                |_, ()| (),
            )
            .map_err(|e| e.or(NoticeError::from))
    }
}

/// A mark on a message of a member's, as its sender reads it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TakenBy {
    /// The message.
    pub id: MessageId,
    /// Who has it, by name.
    pub by: String,
    /// Since when.
    pub at: At,
    /// The writes that ended it; none for a mark the member gave itself.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub acts: Vec<Act>,
    /// What it waited for that can't come any more.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub missed: Vec<Missed>,
}

impl fmt::Display for TakenBy {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.id)?;
        for (n, act) in self.acts.iter().enumerate() {
            write!(f, " {} {act}", if n == 0 { "by" } else { "and" })?;
        }
        self.missed
            .iter()
            .try_for_each(|missed| write!(f, " {missed}"))
    }
}

/// The marks on one line, by who has the messages: `dev-9 M-0001, M-0002; dev-4 M-0003 by the verdict on …`.
pub struct ByMember<'a>(pub &'a [TakenBy]);

impl fmt::Display for ByMember<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut members: Vec<(&str, Vec<String>)> = Vec::new();
        for mark in self.0 {
            let by = mark.by.as_str();
            match members.iter_mut().find(|(member, _)| *member == by) {
                Some((_, marks)) => marks.push(mark.to_string()),
                None => members.push((by, vec![mark.to_string()])),
            }
        }
        let members: Vec<String> = members
            .into_iter()
            .map(|(member, marks)| format!("{} {}", called(member), marks.join(", ")))
            .collect();
        f.write_str(&members.join("; "))
    }
}

/// Where the daemon reads who has a member's messages.
pub trait Takers: Send + Sync {
    /// The marks of the last while on the messages of the member with session `member`, in the order logged.
    fn taken(&self, member: &str) -> Result<Vec<TakenBy>, Refusal>;
}

impl Takers for Reading {
    fn taken(&self, member: &str) -> Result<Vec<TakenBy>, Refusal> {
        let now = self.now();
        let marks = self.room.read(|mailroom| mailroom.taken(member, now));
        if marks.is_empty() {
            return Ok(Vec::new());
        }
        let directory = self.staff.reach()?.directory;
        let named = |mark: Taken| TakenBy {
            id: mark.id,
            by: directory.label(&mark.by).to_owned(),
            at: mark.at,
            acts: mark.acts,
            missed: mark.missed,
        };
        Ok(marks.into_iter().map(named).collect())
    }
}
