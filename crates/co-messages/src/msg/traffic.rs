//! `msg.traffic`'s answer: each message judged by the page's judge, once for as long as the judge stays the same.

use std::{
    collections::{
        BTreeMap,
        HashMap,
        HashSet,
    },
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    ChatTaskId,
    Clock,
    CompanySession,
    MemberName,
    Refusal,
    Repo,
    TaskId,
    Whole as _,
    WordId,
    daemon::Serves,
};
use co_shown::{
    PageScreen,
    Screens,
};
use co_store::roster::Directory;

use crate::{
    envelope::{
        Kind,
        MessageId,
    },
    members::Staff,
    messages::{
        mailroom::{
            Mailroom,
            MailroomError,
        },
        record::Sent,
        room::Room,
    },
    traffic::{
        Moved,
        Moves,
        OpenAsk,
        Start,
        TrafficRoute,
        Waits,
    },
};

/// Where the daemon reads which repositories each task works in.
pub trait Works: Send + Sync {
    /// The repositories of each task of the store.
    fn repos(&self) -> Result<BTreeMap<TaskId, Vec<Repo>>, Refusal>;
}

/// The daemon's [`TrafficRoute`] answer.
pub struct Carried {
    /// The messages.
    pub room: Arc<Room>,
    /// Each member's name.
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

/// The messages judged by one judge, with the tasks' repositories and the recipients' names as they stood: a bare number
/// names a pull request of one of the repositories, and a name may itself be what the page never shows.
#[derive(Default)]
pub struct Judged {
    by: Option<Arc<PageScreen>>,
    repos: BTreeMap<TaskId, Vec<Repo>>,
    /// Each recipient's name, by its id.
    called: BTreeMap<String, String>,
    /// Those of the last answer's window and its open asks, and what they come after that was judged since.
    messages: HashMap<MessageId, Seen>,
}

/// What a judge said of a message.
#[derive(Clone)]
enum Seen {
    /// It names what the page never shows, or comes after one that does.
    Hidden,
    /// It moves nobody: a notice, or a message whose sender or recipients have no name.
    Quiet,
    /// It shows.
    Shown(Moved),
}

/// What one answer judges messages with.
struct Judge<'j> {
    room: &'j Room,
    directory: &'j Directory,
    repos: &'j BTreeMap<TaskId, Vec<Repo>>,
    screen: &'j PageScreen,
    called: &'j mut BTreeMap<String, String>,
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
            for to in &sent.to {
                self.called
                    .insert(to.clone(), self.directory.label(to).to_owned());
            }
            hidden = hidden || self.names(&sent);
            let seen = match hidden {
                true => Seen::Hidden,
                false => self.moved(&sent).map_or(Seen::Quiet, Seen::Shown),
            };
            self.messages.insert(sent.id, seen);
        }
        Ok(self.messages.get(&id))
    }

    /// Whether `sent` names what the page never shows in any of its fields or a recipient's name.
    fn names(&self, sent: &Sent) -> bool {
        let repos: Vec<Repo> = TaskId::named_in(&sent.text)
            .filter_map(|task| self.repos.get(&task))
            .flatten()
            .cloned()
            .collect();
        let meeting = sent.meeting.as_ref().map(ToString::to_string);
        let fields = [&sent.text, &sent.address, &sent.name, &sent.sender];
        let texts = fields.into_iter().chain(&sent.to).chain(&meeting);
        let called = sent.to.iter().map(|to| self.directory.label(to));
        self.screen
            .names(texts.map(String::as_str).chain(called), &repos)
    }

    /// The name `text` is; none for a session's id, which a member without a name goes by in the log.
    fn name(text: &str) -> Option<MemberName> {
        text.parse()
            .ok()
            .filter(|_| text.parse::<CompanySession>().is_err())
    }

    /// The name of `member`, by its id; none where the staff knows none.
    fn member(&self, member: &str) -> Option<MemberName> {
        Self::name(self.directory.label(member))
    }

    /// `sent` as the page shows it; none for one that moves nobody.
    fn moved(&self, sent: &Sent) -> Option<Moved> {
        if sent.notice
            || sent.word().is_some()
            || sent.sender.parse::<ChatTaskId>().is_ok()
        {
            return None;
        }
        let kind = match sent {
            Sent { offer: true, .. } => Kind::Offer,
            _ if sent.asks_answer() => Kind::Ask,
            _ => Kind::Answer,
        };
        let to: Vec<MemberName> = sent
            .to
            .iter()
            .filter(|to| to.parse::<WordId>().is_err())
            .filter_map(|to| self.member(to))
            .collect();
        if to.is_empty() {
            return None;
        }
        Some(Moved {
            id: sent.id,
            at: sent.at,
            from: Self::name(sent.sender_name())?,
            to,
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
    /// Every open ask of `mailroom`.
    fn all(mailroom: &Mailroom) -> Vec<Open> {
        let gated = mailroom.gated().is_some();
        let asks = mailroom.open_asks().into_iter();
        asks.map(|(to, ask)| Open {
            id: ask.sent.id,
            to: to.to_owned(),
            read: ask.read,
            review: mailroom.review_ask(&ask.sent).is_some(),
            state: match ask.queued() {
                false => Waits::Parked,
                true if gated && !mailroom.gates(ask.sent.id) => Waits::Old,
                true => Waits::Waiting,
            },
        })
        .collect()
    }
}

impl Serves for Carried {
    type Route = TrafficRoute;
    type Error = Refusal;

    /// Any caller of the socket gets the same: what must not show, the judge leaves out for each of them. Refused while
    /// the judge is not known.
    fn serve(&self, start: Start) -> Result<Moves, Refusal> {
        let screen = self.screens.screen()?;
        let directory = self.staff.reach()?.directory;
        let repos = self.works.repos()?;
        let window = At::from(self.clock.now()) - TrafficRoute::WINDOW;
        let (open, all, mut ids) = self.room.read(|mailroom| {
            let since = match start {
                Start::Since(at) | Start::MessagesSince(at) => at.max(window),
                Start::After(_) | Start::MessagesAfter(_) => window,
            };
            (
                Open::all(mailroom),
                mailroom.lately(window),
                mailroom.lately(since),
            )
        });
        if let Some(last) = start.last()
            && let Some(at) = ids.iter().position(|id| *id == last)
        {
            ids.drain(..=at);
        }

        let mut judged = self.judged.lock().whole();
        let same = judged
            .by
            .as_ref()
            .is_some_and(|by| Arc::ptr_eq(by, &screen));
        let renamed = judged
            .called
            .iter()
            .any(|(id, name)| directory.label(id) != name);
        if !same || renamed || judged.repos != repos {
            *judged = Judged {
                by: Some(Arc::clone(&screen)),
                repos,
                called: BTreeMap::new(),
                messages: HashMap::new(),
            };
        }
        let Judged {
            repos,
            called,
            messages,
            ..
        } = &mut *judged;
        let asked: HashSet<MessageId> =
            open.iter().map(|ask| ask.id).chain(all).collect();
        messages.retain(|id, _| asked.contains(id));
        let mut judge = Judge {
            room: &self.room,
            directory: &directory,
            repos,
            screen: &screen,
            called,
            messages,
        };
        let unread = |error: MailroomError| {
            Refusal::new(format!("a message does not read: {error}"))
        };
        let (mut asks, mut old) = (Vec::new(), 0);
        for ask in open.into_iter().filter(|_| start.asks()) {
            let Some(to) = judge.member(&ask.to) else {
                continue;
            };
            let Some(Seen::Shown(moved)) = judge.seen(ask.id).map_err(unread)? else {
                continue;
            };
            if matches!((start, ask.state), (Start::After(_), Waits::Old)) {
                old += 1;
                continue;
            }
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
        Ok(Moves {
            asks,
            older: matches!(start, Start::After(_)).then_some(old),
            messages,
            more,
        })
    }
}
