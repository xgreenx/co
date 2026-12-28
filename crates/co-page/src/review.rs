//! `page.review`: the chat of a reviewer's session since they took a seat: what they were asked, what they write and
//! what they do. Each answer is the whole chat, judged anew, and nothing of it is stored or logged.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    At,
    Body,
    Build,
    ChangeName,
    MemberName,
    PullRequestRef,
    Refusal,
    Repo,
    TaskId,
    WATCHER,
    daemon::{
        Route,
        Serves,
    },
};
use co_ledger::Projects;
use co_messages::{
    members::KeptStaff,
    messages::{
        record::{
            MessageId,
            Sent,
        },
        room::Room,
    },
};
use co_session::{
    session::SessionId,
    steps::{
        Did,
        Step,
        Steps,
        Tool,
    },
    transcript::Transcript,
};
use co_shown::{
    Passage,
    Screens,
};
use co_store::{
    Plan,
    task::Task,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    decisions::Places,
    reader::Reader,
};

/// How long before a seat was taken an ask for hidden work still counts as held then, where nothing says that it ended: a
/// seat that one member alone can fill stays theirs for hours.
const HELD: SignedDuration = SignedDuration::from_hours(24);

/// `page.review`: the chat of one reviewer for one request.
pub struct ReviewRoute;

impl ReviewRoute {
    /// How many lines one answer holds, the newest ones.
    pub const MOST: usize = 500;
}

impl Route for ReviewRoute {
    const NAME: &'static str = "page.review";
    type Ask = Ask;
    type Answer = Review;
    const WRITES: bool = false;
}

/// Which seat's chat is asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ask {
    /// The request or change under review.
    pub change: ChangeName,
    /// Who reads it.
    pub reader: MemberName,
}

/// What the page shows of a review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Review {
    /// The chat.
    Chat(Chat),
    /// Nobody of that name has the seat: the verdict is in, or the seat went on.
    Over,
    /// The reader has work beside it that the page never shows, or a session that cannot be read.
    NotShown,
}

/// A reviewer's chat, the oldest line first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chat {
    /// Since when they have the seat.
    pub since: At,
    /// Its newest lines, at most [`ReviewRoute::MOST`].
    pub lines: Vec<ChatLine>,
    /// Whether there are earlier ones: more than an answer holds, or some before the session last began with nothing said.
    pub more: bool,
    /// How many lines of the session could not be read.
    pub broken: usize,
}

/// One line of the chat.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatLine {
    /// When.
    pub at: At,
    /// What.
    #[serde(flatten)]
    pub what: Doing,
}

/// What a line of the chat tells.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Doing {
    /// The reader was asked something.
    Asked {
        /// By whom.
        by: Shown,
        /// The words, where they are about this review; none for any other message.
        text: Option<Shown>,
    },
    /// The reader wrote this.
    Said {
        /// The text.
        text: Shown,
    },
    /// The reader ran a command.
    Ran {
        /// What for, in the reader's words; none where they gave none.
        text: Option<Shown>,
    },
    /// The reader opened a file.
    Read {
        /// Its name.
        file: Shown,
    },
    /// The reader changed a file.
    Changed {
        /// Its name.
        file: Shown,
    },
    /// The reader searched files or tools.
    Searched,
    /// The reader looked at the web.
    Browsed,
    /// The reader had a subagent do something.
    Delegated,
    /// The reader used another tool.
    Used,
}

/// A text as the page may show it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shown {
    /// The text.
    Text(Passage),
    /// It is held back.
    Held,
}

/// Where the route reads who has which seat.
pub trait Seats: Send + Sync {
    /// Every seat that a member has now. Refused until the seats were first looked at since the daemon started.
    fn taken(&self) -> Result<Vec<TakenSeat>, Refusal>;
}

/// A seat that a member has.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TakenSeat {
    /// The request or change.
    pub change: ChangeName,
    /// Its task.
    pub task: String,
    /// The member's session, or the role that was asked.
    pub to: String,
    /// The member's name.
    pub name: Option<String>,
    /// Since when.
    pub since: At,
    /// What the member was asked with.
    pub text: String,
}

/// The `page.review` route's handler.
pub struct Reviews {
    /// Who has which seat.
    pub seats: Arc<dyn Seats>,
    /// The tasks and the members.
    pub staff: Arc<KeptStaff>,
    /// The messages.
    pub room: Arc<Room>,
    /// Where each answer gets the judge of what it shows.
    pub screens: Arc<dyn Screens>,
    /// The build, which names each project's repositories.
    pub build: Build,
    /// Claude Code's folder of transcripts.
    pub projects: PathBuf,
}

/// A line before it is judged.
struct Raw {
    at: Timestamp,
    what: RawWhat,
}

enum RawWhat {
    Asked { by: String, text: Option<String> },
    Did(Did),
}

impl RawWhat {
    fn into_text(self) -> Option<String> {
        match self {
            RawWhat::Asked { text, .. } | RawWhat::Did(Did::Ran(text)) => text,
            RawWhat::Did(Did::Said(text) | Did::Read(text) | Did::Changed(text)) => {
                Some(text)
            }
            RawWhat::Did(Did::Used(_)) => None,
        }
    }
}

/// What a member did since it has the seat.
struct Session {
    steps: Steps,
    /// Whether the session began an empty conversation since then, so that `steps` lacks what came before.
    is_emptied: bool,
}

/// What a member was asked.
struct Mail {
    /// The messages to it, the oldest first.
    sent: Vec<Sent>,
    /// The asks that it answered before it had the seat.
    answered: BTreeSet<MessageId>,
}

impl Ask {
    fn seat(&self, seats: &dyn Seats) -> Result<Option<TakenSeat>, Refusal> {
        Ok(seats.taken()?.into_iter().find(|seat| self.names(seat)))
    }

    fn names(&self, seat: &TakenSeat) -> bool {
        seat.change == self.change && seat.name.as_deref() == Some(self.reader.as_str())
    }
}

impl TakenSeat {
    /// Whether the message `text` is about this review: its call, or one that names its request or its task.
    fn is_named(&self, text: &str) -> bool {
        text == self.text
            || self.change.pull_request().is_some_and(|pr| {
                PullRequestRef::linked(text).any(|linked| linked == *pr)
            })
            || TaskId::named_in(text).any(|task| task.as_str() == self.task)
    }

    /// The lines of its chat, the oldest first: its call, the messages of `mail` since then, and `steps`.
    fn lines(&self, mail: &Mail, steps: Vec<Step>) -> Vec<Raw> {
        let since = Timestamp::from(self.since);
        let asked = mail
            .sent
            .iter()
            .filter(|sent| Timestamp::from(sent.at) >= since);
        let mut lines: Vec<Raw> = asked
            .map(|sent| Raw {
                at: sent.at.into(),
                what: RawWhat::Asked {
                    by: sent.name.clone(),
                    text: self.is_named(&sent.text).then(|| sent.text.clone()),
                },
            })
            .collect();
        let called = |line: &Raw| matches!(&line.what, RawWhat::Asked { text: Some(text), .. } if *text == self.text);
        if !self.text.is_empty() && !lines.iter().any(called) {
            let what = RawWhat::Asked {
                by: WATCHER.to_owned(),
                text: Some(self.text.clone()),
            };
            lines.insert(0, Raw { at: since, what });
        }
        lines.extend(steps.into_iter().map(|step| Raw {
            at: step.at,
            what: RawWhat::Did(step.did),
        }));
        lines.sort_by_key(|line| line.at);
        lines
    }
}

impl Reviews {
    /// The member behind `to`, the address of a seat: the first who holds it where it is a role. None once they left.
    fn member(&self, to: &str) -> Result<Option<String>, Refusal> {
        let directory = self.staff.members()?.directory;
        let members = directory.resolve(to).unwrap_or_default();
        Ok(members.into_iter().next())
    }

    /// The steps of `member` since `since`, those that an answer shows and what they stand under; none where its session
    /// cannot be read.
    fn session(&self, member: &str, since: At) -> Result<Option<Session>, Refusal> {
        let running = self.staff.read(|_, roster| {
            let running = roster.running.get(member)?;
            let conversation = running.conversation.parse::<SessionId>().ok()?;
            Some((conversation, running.since > since))
        })?;
        let Some((conversation, is_emptied)) = running else {
            return Ok(None);
        };
        let steps = Transcript::of_session(&self.projects, &conversation)
            .and_then(|found| match found {
                Some(transcript) => transcript.steps(since.into(), ReviewRoute::MOST),
                None => Ok(None),
            })
            .map_err(|error| {
                let kind = error.kind();
                Refusal::new(format!("the reviewer's session does not read: {kind}"))
            })?;
        Ok(steps.map(|steps| Session { steps, is_emptied }))
    }

    /// The messages to `member` since `since` and for [`HELD`] before.
    fn mail(&self, member: &str, since: Timestamp) -> Result<Mail, Refusal> {
        let mut mail = Mail {
            sent: Vec::new(),
            answered: BTreeSet::new(),
        };
        let written = self.room.read(|mailroom| mailroom.written());
        written
            .newest_of(member, |sent| {
                let at = Timestamp::from(sent.at);
                if at < since - HELD {
                    return false;
                }
                if sent.sender == member && at < since {
                    mail.answered.extend(sent.reply);
                }
                if sent.to.iter().any(|to| to == member) {
                    mail.sent.push(sent);
                }
                true
            })
            .map_err(|_| Refusal::new("the messages do not read"))?;
        mail.sent.reverse();
        Ok(mail)
    }
}

/// Whether a reader had a row with the seat.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Had {
    /// It did: nothing tells its end, or one that came later.
    Since,
    /// Its requests merged before the seat, so it did only where the plan has the row open.
    WhileOpen,
}

/// What tells whether a reader had work that the page never shows.
struct Beside<'b> {
    reader: &'b Reader,
    places: &'b Places,
    tasks: &'b [Arc<Task>],
    staff: &'b KeptStaff,
    member: &'b str,
    name: &'b str,
}

impl Beside<'_> {
    /// Whether the member had such work since `since`: a seat it has now, an ask, something it wrote in a task, or a row.
    fn is_hidden(
        &self,
        seats: &[TakenSeat],
        mail: &Mail,
        since: Timestamp,
    ) -> Result<bool, Refusal> {
        let seat = |seat: &&TakenSeat| {
            seat.to == self.member || seat.name.as_deref() == Some(self.name)
        };
        let asked = |sent: &Sent| {
            self.reader.screen.names([sent.text.as_str()], &[])
                && self.held_ask(sent, mail, since)
        };
        Ok(seats.iter().filter(seat).any(|seat| self.hides_seat(seat))
            || mail.sent.iter().any(asked)
            || self.tasks.iter().any(|task| self.wrote_hidden(task, since))
            || self.had_hidden_row(since)?)
    }

    /// Whether `sent` was in the member's hands since `since`: it came later, or no answer and no verdict on a request that
    /// it names ended it before. A notice asks for nothing, an offer of the watcher's too, nor does an answer.
    fn held_ask(&self, sent: &Sent, mail: &Mail, since: Timestamp) -> bool {
        let is_ask = !sent.notice && (!sent.answer || sent.asks_back);
        let at = Timestamp::from(sent.at);
        if at >= since {
            return is_ask;
        }
        is_ask
            && !mail.answered.contains(&sent.id)
            && !PullRequestRef::linked(&sent.text)
                .any(|pr| self.judged_between(&pr, at, since))
    }

    /// Whether the member gave a verdict on `pr` after `from` and before `until`.
    fn judged_between(
        &self,
        pr: &PullRequestRef,
        from: Timestamp,
        until: Timestamp,
    ) -> bool {
        self.tasks.iter().any(|task| {
            let given = task
                .verdicts()
                .rev()
                .skip_while(|given| Timestamp::from(given.at) >= until);
            given
                .take_while(|given| Timestamp::from(given.at) >= from)
                .any(|given| {
                    task.member_id(given.session) == self.member
                        && given.body.subject.of(task).link() == Some(pr)
                })
        })
    }

    fn names(&self, task: &Task, text: &str) -> bool {
        let repos = self.places.of_task(&task.id).unwrap_or_default();
        let texts = [task.id.as_str(), task.title.as_str(), text];
        self.reader.screen.names(texts, repos)
    }

    /// A seat in a task that does not read is hidden too: nothing tells what it is.
    fn hides_seat(&self, seat: &TakenSeat) -> bool {
        let task = self.tasks.iter().find(|task| task.id == seat.task);
        task.is_none_or(|task| self.names(task, &seat.change.to_string()))
    }

    /// One that cannot be written out is hidden too.
    fn wrote_hidden(&self, task: &Task, since: Timestamp) -> bool {
        let own = task.events.iter().rev().filter(|event| {
            Timestamp::from(event.at) >= since
                && task.member_id(&event.session) == self.member
        });
        own.map(|event| event.to_json())
            .any(|line| line.map_or(true, |line| self.names(task, &line)))
    }

    /// Whether the member had a hidden row at any time since `since`. One that the plan has no more is told by its id.
    fn had_hidden_row(&self, since: Timestamp) -> Result<bool, Refusal> {
        let had = self.tasks.iter().filter_map(|task| {
            let rows = task.row_holders.keys().map(String::as_str);
            let rows: BTreeMap<&str, Had> = rows
                .filter_map(|row| Some((row, self.had_row(task, row, since)?)))
                .collect();
            (!rows.is_empty()).then_some((task, rows))
        });
        let mut had = had.peekable();
        if had.peek().is_none() {
            return Ok(false);
        }
        let snapshot = self.staff.store().snapshot()?;
        for (task, mut rows) in had {
            let plan = Plan::from(snapshot.planned(&task.id)?.as_str());
            rows.retain(|row, had| *had == Had::Since || plan.open_row(row).is_some());
            let mut lines = plan
                .every()
                .iter()
                .filter(|row| rows.contains_key(row.id()));
            if rows.keys().any(|row| self.names(task, row))
                || lines.any(|row| self.names(task, &row.line))
            {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// How the log tells that the member had the row of id `row` since `since`; none where it says that it did not.
    fn had_row(&self, task: &Task, row: &str, since: Timestamp) -> Option<Had> {
        if !task.took(row, self.member, Some(self.name)) {
            return None;
        }
        let ends = task.events_of(row).map(|(_, event)| event);
        let mut has = false;
        for event in ends {
            let takes = matches!(&event.body, Body::Taken(taken)
                if taken.member == self.member || taken.name == self.name);
            if has && !takes && Timestamp::from(event.at) >= since {
                return Some(Had::Since);
            }
            has = takes;
        }
        if !has {
            return None;
        }
        let merged = task.merged_rows(None);
        let last = merged
            .get(row)
            .and_then(|merged| merged.iter().map(|(_, at)| *at).max());
        Some(match last {
            Some(at) if Timestamp::from(at) < since => Had::WhileOpen,
            _ => Had::Since,
        })
    }
}

/// Judges the lines of a chat, each whole and with the last text before it, so that a name split over the two shows in
/// neither the second nor any later one.
struct Judge<'j> {
    reader: &'j Reader,
    /// The request, its task and that task's title.
    about: [&'j str; 3],
    repos: &'j [Repo],
    before: String,
}

impl Judge<'_> {
    fn judged(&self, text: &str) -> Shown {
        let [change, task, title] = self.about;
        let above = [change, task, title, self.before.as_str()];
        Passage::of(text, &above, &self.reader.screen, self.repos)
            .map_or(Shown::Held, Shown::Text)
    }

    fn text(&mut self, text: String) -> Shown {
        let shown = self.judged(&text);
        self.before = text;
        shown
    }

    fn line(&mut self, Raw { at, what }: Raw) -> ChatLine {
        let what = match what {
            RawWhat::Asked { by, text } => Doing::Asked {
                by: self.judged(&by),
                text: text.map(|text| self.text(text)),
            },
            RawWhat::Did(Did::Said(text)) => Doing::Said {
                text: self.text(text),
            },
            RawWhat::Did(Did::Ran(text)) => Doing::Ran {
                text: text.map(|text| self.text(text)),
            },
            RawWhat::Did(Did::Read(file)) => Doing::Read {
                file: self.text(file),
            },
            RawWhat::Did(Did::Changed(file)) => Doing::Changed {
                file: self.text(file),
            },
            RawWhat::Did(Did::Used(Tool::Search)) => Doing::Searched,
            RawWhat::Did(Did::Used(Tool::Web)) => Doing::Browsed,
            RawWhat::Did(Did::Used(Tool::Helper)) => Doing::Delegated,
            RawWhat::Did(Did::Used(Tool::Other)) => Doing::Used,
        };
        ChatLine {
            at: at.into(),
            what,
        }
    }
}

impl Serves for Reviews {
    type Route = ReviewRoute;
    type Error = Refusal;

    /// The chat of the seat asked for. The seat, the list of what is hidden and the reader's other work are read after
    /// the session, so a change during a long read is in the answer.
    fn serve(&self, ask: Ask) -> Result<Review, Refusal> {
        let Some(seat) = ask.seat(&*self.seats)? else {
            return Ok(Review::Over);
        };
        let Some(member) = self.member(&seat.to)? else {
            return Ok(Review::Over);
        };
        let since = Timestamp::from(seat.since);
        let session = self.session(&member, seat.since)?;
        let mail = self.mail(&member, since)?;

        let reader = Reader::of(&self.staff, &*self.screens)?;
        let projects = Projects::of(&self.build)?;
        let (places, tasks) = self
            .staff
            .read(|index, _| (Places::of(index, projects), index.shared()))?;
        let seats = self.seats.taken()?;
        let still = seats.iter().find(|now| ask.names(now) && now.to == seat.to);
        let Some(still) = still else {
            return Ok(Review::Over);
        };
        if self.member(&seat.to)?.as_ref() != Some(&member) {
            return Ok(Review::Over);
        }
        if still.since != seat.since {
            return Err(Refusal::new(
                "the reviewer took the seat anew meanwhile; ask again",
            ));
        }
        let beside = Beside {
            reader: &reader,
            places: &places,
            tasks: &tasks,
            staff: &self.staff,
            member: &member,
            name: ask.reader.as_str(),
        };
        if beside.is_hidden(&seats, &mail, since)? {
            return Ok(Review::NotShown);
        }
        let task = tasks.iter().find(|task| task.id == seat.task);
        let (Some(session), Some(task)) = (session, task) else {
            return Ok(Review::NotShown);
        };

        let Session {
            steps: Steps { steps, broken },
            is_emptied,
        } = session;
        let mut lines = seat.lines(&mail, steps);
        let over = lines.len().saturating_sub(ReviewRoute::MOST);
        let shown = lines.split_off(over);
        let change = seat.change.to_string();
        let mut judge = Judge {
            reader: &reader,
            about: [&change, &task.id, &task.title],
            repos: places.of_task(&task.id).unwrap_or_default(),
            // The last text left out is what the first line shown stands under.
            before: lines
                .into_iter()
                .rev()
                .find_map(|line| line.what.into_text())
                .unwrap_or_default(),
        };
        Ok(Review::Chat(Chat {
            since: seat.since,
            lines: shown.into_iter().map(|line| judge.line(line)).collect(),
            more: over > 0 || is_emptied,
            broken,
        }))
    }
}
