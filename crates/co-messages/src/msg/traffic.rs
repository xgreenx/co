//! `msg.traffic`'s answer: each message judged by the page's judge, once for as long as the judge stays the same.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, PoisonError};

use co_core::{At, Clock, PageScreen, Refusal, Repo, Screens, TaskId};
use co_store::roster::Directory;

use crate::answer::{Answer, Asking};
use crate::envelope::{Kind, MessageId};
use crate::members::Staff;
use crate::messages::mailroom::{Mailroom, MailroomError};
use crate::messages::record::Sent;
use crate::messages::room::Room;
use crate::traffic::{Moved, Moves, OpenAsk, Start, TrafficRoute, Waits};

/// How many judged messages are kept: some days of them. Past it they are let go and judged again as asked.
const KEPT: usize = 50_000;

/// Where the daemon reads which repositories each task works in.
pub trait Works: Send + Sync {
    /// The repositories of each task of the store.
    fn repos(&self) -> Result<BTreeMap<TaskId, Vec<Repo>>, Refusal>;
}

/// The daemon's [`TrafficRoute`] answer.
pub struct Carried {
    /// The messages.
    pub room: Arc<Room>,
    /// Who manages, and each member's name.
    pub staff: Arc<dyn Staff>,
    /// The tasks' repositories.
    pub works: Arc<dyn Works>,
    /// The judge of what the page shows.
    pub screens: Arc<dyn Screens>,
    /// The time.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// What the judge said of each message so far.
    pub judged: Mutex<Judged>,
}

/// The messages one judge has judged.
#[derive(Default)]
pub struct Judged {
    by: Option<Arc<PageScreen>>,
    messages: HashMap<MessageId, Seen>,
}

/// What a judge said of a message.
#[derive(Clone)]
enum Seen {
    /// It names what the page never shows, or comes after one that does.
    Hidden,
    /// It moves nobody: a notice, or a message whose sender has no name.
    Quiet,
    /// It shows.
    Shown(Moved),
}

/// What one answer judges messages with.
struct Judge<'j> {
    room: &'j Room,
    directory: &'j Directory,
    repos: BTreeMap<TaskId, Vec<Repo>>,
    screen: &'j PageScreen,
    messages: &'j mut HashMap<MessageId, Seen>,
}

impl Judge<'_> {
    /// What the judge says of message `id`: read from the log and kept, with each it answers, follows or hands on.
    fn seen(&mut self, id: MessageId) -> Result<Option<&Seen>, MailroomError> {
        let mut chain: Vec<Sent> = Vec::new();
        let mut next = Some(id);
        let mut hidden = false;
        while let Some(id) = next.filter(|id| chain.iter().all(|sent| sent.id != *id)) {
            if let Some(seen) = self.messages.get(&id) {
                hidden = matches!(seen, Seen::Hidden);
                break;
            }
            let Some(line) = self.room.read(|mailroom| mailroom.line(id)) else {
                break;
            };
            let sent = line.message()?;
            next = sent.reply.or(sent.follows);
            chain.push(sent);
        }
        for sent in chain.into_iter().rev() {
            hidden = hidden || self.names(&sent);
            let seen = match hidden {
                true => Seen::Hidden,
                false => self.moved(&sent).map_or(Seen::Quiet, Seen::Shown),
            };
            self.messages.insert(sent.id, seen);
        }
        Ok(self.messages.get(&id))
    }

    /// Whether `sent` names what the page never shows in any of its fields.
    fn names(&self, sent: &Sent) -> bool {
        let repos: Vec<Repo> = TaskId::named_in(&sent.text)
            .filter_map(|task| self.repos.get(&task))
            .flatten()
            .cloned()
            .collect();
        let meeting = sent.meeting.as_ref().map(ToString::to_string);
        let fields = [&sent.text, &sent.address, &sent.name, &sent.sender];
        let texts = fields.into_iter().chain(&sent.to).chain(&meeting);
        self.screen.names(texts.map(String::as_str), &repos)
    }

    /// `sent` as the page shows it; none for one that moves nobody.
    fn moved(&self, sent: &Sent) -> Option<Moved> {
        if sent.notice {
            return None;
        }
        let kind = match sent {
            Sent { offer: true, .. } => Kind::Offer,
            _ if sent.asks_answer() => Kind::Ask,
            _ => Kind::Answer,
        };
        let to = sent.to.iter().filter_map(|to| self.directory.label(to).parse().ok());
        Some(Moved {
            id: sent.id,
            at: sent.at,
            from: sent.member()?,
            to: to.collect(),
            kind,
            re: sent.reply.or(sent.follows),
            task: TaskId::named_in(&sent.text).next(),
        })
    }
}

/// An open ask as the mailroom holds it.
struct Open {
    id: MessageId,
    to: String,
    read: Option<At>,
    review: bool,
    state: Waits,
}

impl Open {
    /// Every open ask of `mailroom` at `now`.
    fn all(mailroom: &Mailroom, now: At) -> Vec<Open> {
        let gated = mailroom.gated().is_some();
        let asks = mailroom.open_asks().into_iter();
        asks.map(|(to, ask)| Open {
            id: ask.sent.id,
            to: to.to_owned(),
            read: ask.read,
            review: mailroom.review_ask(&ask.sent).is_some(),
            state: match ask.queued(now) {
                false => Waits::Parked,
                true if gated && !mailroom.gates(ask.sent.id) => Waits::Old,
                true => Waits::Waiting,
            },
        })
        .collect()
    }
}

impl Answer<TrafficRoute> for Carried {
    /// Refused for anyone but a manager, and while the judge is not known.
    fn answer(&self, asking: &Asking, start: Start) -> Result<Moves, Refusal> {
        let directory = self.staff.reach()?.directory;
        if !directory.is_manager(asking.member.as_str()) {
            return Err(Refusal::new("the owner's page is a manager's to read"));
        }
        let screen = self.screens.screen()?;
        let now: At = self.clock.now().into();
        let window = now - TrafficRoute::WINDOW;
        let (open, mut ids) = self.room.read(|mailroom| {
            let since = match start {
                Start::Since(at) => at.max(window),
                Start::After(_) => window,
            };
            (Open::all(mailroom, now), mailroom.lately(since))
        });
        if let Start::After(last) = start
            && let Some(at) = ids.iter().position(|id| *id == last)
        {
            ids.drain(..=at);
        }

        let mut judged = self.judged.lock().unwrap_or_else(PoisonError::into_inner);
        let same = judged.by.as_ref().is_some_and(|by| Arc::ptr_eq(by, &screen));
        if !same || judged.messages.len() > KEPT {
            *judged = Judged {
                by: Some(Arc::clone(&screen)),
                messages: HashMap::new(),
            };
        }
        let mut judge = Judge {
            room: &self.room,
            directory: &directory,
            repos: self.works.repos()?,
            screen: &screen,
            messages: &mut judged.messages,
        };
        let unread = |error: MailroomError| Refusal::new(format!("a message does not read: {error}"));
        let mut asks = Vec::new();
        for ask in open {
            let Some(Seen::Shown(moved)) = judge.seen(ask.id).map_err(unread)? else {
                continue;
            };
            let Ok(to) = directory.label(&ask.to).parse() else {
                continue;
            };
            asks.push(OpenAsk {
                id: ask.id,
                since: moved.at,
                from: moved.from.clone(),
                to,
                read: ask.read,
                review: ask.review,
                state: ask.state,
                task: moved.task.clone(),
            });
        }
        let mut messages = Vec::new();
        let mut more = false;
        for id in ids {
            let Some(Seen::Shown(moved)) = judge.seen(id).map_err(unread)? else {
                continue;
            };
            if messages.len() == TrafficRoute::MOST {
                more = true;
                break;
            }
            messages.push(moved.clone());
        }
        Ok(Moves { asks, messages, more })
    }
}
