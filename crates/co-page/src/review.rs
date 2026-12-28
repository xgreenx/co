//! `page.review`: the chat of a reviewer's session since they took a seat: what they were asked, what they write and
//! what they do. Each answer is the whole chat, judged anew, and nothing of it is stored or logged.

use std::{
    path::PathBuf,
    sync::Arc,
};

use co_core::{
    At,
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
        record::Sent,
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

/// How long before a seat was taken a call for hidden work still counts as held then: a reader has a seat for a quarter
/// of an hour, and once as long again.
const HELD: SignedDuration = SignedDuration::from_mins(30);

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
    /// Since when they have the seat.
    pub since: At,
}

/// What the page shows of a review.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Review {
    /// The chat.
    Chat(Chat),
    /// Nobody of that name has the seat since then: the verdict is in, or the seat went on.
    Over,
    /// The reader has work beside it that the page never shows, or a session that cannot be read.
    NotShown,
}

/// A reviewer's chat, the oldest line first.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Chat {
    /// Its newest lines, at most [`ReviewRoute::MOST`].
    pub lines: Vec<ChatLine>,
    /// Whether there are earlier ones.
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

/// What a member was asked: the messages to it, the oldest first.
struct Mail(Vec<Sent>);

impl Ask {
    fn seat(&self, seats: &dyn Seats) -> Result<Option<TakenSeat>, Refusal> {
        Ok(seats.taken()?.into_iter().find(|seat| self.names(seat)))
    }

    fn names(&self, seat: &TakenSeat) -> bool {
        seat.change == self.change
            && seat.since == self.since
            && seat.name.as_deref() == Some(self.reader.as_str())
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
            .0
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

    /// The steps of `member` since `since`, one more than an answer shows; none where its session cannot be read.
    fn steps(&self, member: &str, since: At) -> Result<Option<Steps>, Refusal> {
        let conversation = self.staff.read(|_, roster| {
            let running = roster.running.get(member)?;
            running.conversation.parse::<SessionId>().ok()
        })?;
        let Some(conversation) = conversation else {
            return Ok(None);
        };
        Transcript::of_session(&self.projects, &conversation)
            .and_then(|found| match found {
                Some(transcript) => transcript.steps(since.into(), ReviewRoute::MOST + 1),
                None => Ok(None),
            })
            .map_err(|error| {
                let kind = error.kind();
                Refusal::new(format!("the reviewer's session does not read: {kind}"))
            })
    }

    /// The messages to `member` from `from` on.
    fn mail(&self, member: &str, from: Timestamp) -> Result<Mail, Refusal> {
        let mut mail = Vec::new();
        let written = self.room.read(|mailroom| mailroom.written());
        written
            .newest_of(member, |sent| {
                let late = Timestamp::from(sent.at) >= from;
                if late && sent.to.iter().any(|to| to == member) {
                    mail.push(sent);
                }
                late
            })
            .map_err(|_| Refusal::new("the messages do not read"))?;
        mail.reverse();
        Ok(Mail(mail))
    }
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
    /// Whether the member had such work since `since`: a seat it has now, a call of the watcher's, something it wrote in
    /// a task, or a row it has.
    fn is_hidden(
        &self,
        seats: &[TakenSeat],
        mail: &Mail,
        since: Timestamp,
    ) -> Result<bool, Refusal> {
        let seat = |seat: &&TakenSeat| {
            seat.to == self.member || seat.name.as_deref() == Some(self.name)
        };
        let call = |sent: &Sent| {
            sent.sender == WATCHER && self.reader.screen.names([sent.text.as_str()], &[])
        };
        Ok(seats.iter().filter(seat).any(|seat| self.hides_seat(seat))
            || mail.0.iter().any(call)
            || self.tasks.iter().any(|task| self.wrote_hidden(task, since))
            || self.has_hidden_row()?)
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

    fn has_hidden_row(&self) -> Result<bool, Refusal> {
        let taken = |task: &&Arc<Task>| {
            task.open() && task.row_takes.values().any(|take| take.name == self.name)
        };
        let mut tasks = self.tasks.iter().filter(taken).peekable();
        if tasks.peek().is_none() {
            return Ok(false);
        }
        let snapshot = self.staff.store().snapshot()?;
        for task in tasks {
            let plan = Plan::from(snapshot.planned(&task.id)?.as_str());
            let has = |id: &str| {
                task.row_takes
                    .get(id)
                    .is_some_and(|take| take.name == self.name)
            };
            let open = plan.open_rows();
            let mut own = open.iter().filter(|row| has(row.id()));
            if own.any(|row| self.names(task, &row.line)) {
                return Ok(true);
            }
        }
        Ok(false)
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
        let steps = self.steps(&member, seat.since)?;
        let mail = self.mail(&member, since - HELD)?;

        let reader = Reader::of(&self.staff, &*self.screens)?;
        let projects = Projects::of(&self.build)?;
        let (places, tasks) = self
            .staff
            .read(|index, _| (Places::of(index, projects), index.shared()))?;
        let seats = self.seats.taken()?;
        let still = seats.iter().any(|now| ask.names(now) && now.to == seat.to);
        if !still || self.member(&seat.to)?.as_ref() != Some(&member) {
            return Ok(Review::Over);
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
        let (Some(steps), Some(task)) = (steps, task) else {
            return Ok(Review::NotShown);
        };

        let Steps { steps, broken } = steps;
        let mut lines = seat.lines(&mail, steps);
        let over = lines.len().saturating_sub(ReviewRoute::MOST);
        // The last line left out is judged for what the first one shown stands under.
        let mut lines = lines.split_off(over.saturating_sub(1)).into_iter();
        let change = seat.change.to_string();
        let mut judge = Judge {
            reader: &reader,
            about: [&change, &task.id, &task.title],
            repos: places.of_task(&task.id).unwrap_or_default(),
            before: String::new(),
        };
        if over > 0 {
            for line in lines.by_ref().take(1) {
                judge.line(line);
            }
        }
        Ok(Review::Chat(Chat {
            lines: lines.map(|line| judge.line(line)).collect(),
            more: over > 0,
            broken,
        }))
    }
}
