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

impl WatcherSends {
    /// Who asked what each of `answers` answers, by the answer's id, as they stand on the staff now.
    pub fn askers<'a>(
        &self,
        answers: impl IntoIterator<Item = &'a Sent>,
    ) -> Result<BTreeMap<MessageId, String>, NoticeError> {
        let directory = self.staff.reach()?.directory;
        let mut askers = BTreeMap::new();
        for answer in answers {
            let asked = answer.reply.filter(|_| answer.answer);
            let asked = asked.map(|id| self.room.message(id)).transpose()?;
            if let Some(asked) = asked.flatten() {
                let asker = directory.heir(&asked.sender).to_owned();
                askers.insert(answer.id, asker);
            }
        }
        Ok(askers)
    }

    /// Ends what waits at each action of `over`, which nobody works on: of an ask its sender hears that nobody answered it, of
    /// an answer the one who asked where to read it, and of any other message its sender that nobody read it.
    pub fn end_at(&self, over: &BTreeSet<Action>) -> Result<(), NoticeError> {
        let at: At = self.clock.now().into();
        let waiting = |mailroom: &Mailroom| -> Vec<(Action, Sent)> {
            let unrun = mailroom.unrun().into_iter();
            let ended = unrun.filter(|(action, _)| over.contains(action));
            ended.map(|(action, sent)| (action, sent.clone())).collect()
        };
        let waits = self.room.read(waiting);
        if waits.is_empty() {
            return Ok(());
        }
        let askers = self.askers(waits.iter().map(|(_, sent)| sent))?;
        let records = |mailroom: &Mailroom| -> Vec<Record> {
            let (mut ended, mut told) = (Vec::new(), Vec::new());
            let unrun = mailroom.unrun().into_iter();
            let still: BTreeSet<MessageId> = unrun.map(|(_, sent)| sent.id).collect();
            for (action, sent) in
                waits.iter().filter(|(_, sent)| still.contains(&sent.id))
            {
                let id = sent.id;
                let is_ask = mailroom.is_open(id);
                let (to, what) = match (askers.get(&id), is_ask) {
                    (_, true) => (
                        &sent.sender,
                        format!(
                            "nobody answered {id} there. Do you still need it? Then ask the team lead of its task."
                        ),
                    ),
                    (Some(asker), false) => (
                        asker,
                        format!(
                            "nobody read {id} there, which answers what was asked from there: `co msg show {id}`."
                        ),
                    ),
                    (None, false) => (
                        &sent.sender,
                        format!(
                            "nobody read {id} there. Does it still count? Then send it to the team lead of its task."
                        ),
                    ),
                };
                if to != WATCHER {
                    let text = format!("{action} is over, and {what}");
                    let notice = WatcherNotice::to_member(to, text, at, Wake::Now);
                    told.push(match to == &sent.sender {
                        true => mailroom.of_asked(notice, sent),
                        false => mailroom.beside(notice, action),
                    });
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
            ended.extend(mailroom.numbered(told.into_iter()));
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
