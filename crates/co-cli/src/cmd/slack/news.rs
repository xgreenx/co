//! What became of the tasks from the chat, as the store tells it, for the threads they were given in.

use co_core::{
    At,
    Body,
    ChatMessage,
    Chatted,
    PrState,
    PullRequestRef,
    TaskId,
};
use co_review::step::STOPPED;
use co_slack::{
    TaskNews,
    TaskNewsKind,
};
use co_store::{
    Row,
    task::{
        Of,
        RowEnd,
        RowEnds,
        Step,
        Task,
        Telling,
    },
};

/// Something the store tells of a task from the chat. Its time and what it is tell it from any other: an event's place
/// in the log moves once a co reads a kind that the one before it left out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Happened {
    /// When it happened.
    pub at: At,
    /// What it is.
    pub news: TaskNews,
}

/// The rows that do the work of a message that a task took from a chat: the one named for it, and what a merged design
/// split it into.
#[derive(Clone, Debug)]
pub struct ThreadRows<'t> {
    task: &'t Task,
    message: &'t ChatMessage,
    rows: Vec<&'t str>,
}

impl<'t> ThreadRows<'t> {
    /// Those of each message of `task` for which somebody named a row.
    pub fn all(task: &'t Task) -> impl Iterator<Item = ThreadRows<'t>> {
        let messages = task.chatted.iter();
        messages.filter_map(|chatted| ThreadRows::of(task, chatted))
    }

    /// Those of `chatted`, a message of `task`; none where nobody named a row.
    fn of(task: &'t Task, chatted: &'t Chatted) -> Option<ThreadRows<'t>> {
        let named = chatted.row.as_deref()?;
        let mut rows = vec![Row::id_of(named)];
        let mut next = 0;
        while let Some(&large) = rows.get(next) {
            let parts = task
                .designed
                .iter()
                .filter(|(_, design)| Row::id_of(&design.of) == large)
                .map(|(row, _)| row.as_str());
            let new: Vec<&str> = parts.filter(|row| !rows.contains(row)).collect();
            rows.extend(new);
            next += 1;
        }
        Some(ThreadRows {
            task,
            message: &chatted.message,
            rows,
        })
    }

    /// Those that no design split: once each is over, the message's work is.
    pub fn whole(&self) -> impl Iterator<Item = &'t str> {
        let designs = || self.task.designed.values();
        self.rows
            .iter()
            .copied()
            .filter(move |row| designs().all(|design| Row::id_of(&design.of) != *row))
    }

    /// Whether the row `named` is one of them.
    fn have(&self, named: &str) -> bool {
        self.rows.contains(&Row::id_of(named))
    }

    /// Whether `request` is for one of them.
    fn hold(&self, request: &PullRequestRef) -> bool {
        let rows = self.task.rows_of(request, Of::Any);
        rows.iter().any(|row| self.have(row))
    }

    /// Those of [`ThreadRows::whole`] that did not end since the message was filed, or are open again.
    pub fn waiting(&self) -> impl Iterator<Item = &'t str> {
        let ends = self.task.ended_since(self.message);
        self.whole().filter(move |row| ends.of(row).is_none())
    }

    /// When the rows' work, over by then, opened again last.
    fn reopened(&self) -> Option<At> {
        let mut ends = RowEnds::default();
        let mut last = None;
        for event in self
            .task
            .events
            .iter()
            .skip(Hears::filed(self.task, self.message)?)
        {
            let was_over = self.end(&ends).is_some();
            ends.hear(&event.body);
            if was_over && self.end(&ends).is_none() {
                last = Some(event.at);
            }
        }
        last
    }

    /// What the thread hears of the rows' work where `ends` are all ends so far; none while one of them is open.
    fn end(&self, ends: &RowEnds<'_>) -> Option<TaskNewsKind> {
        let ends: Option<Vec<RowEnd>> = self.whole().map(|row| ends.of(row)).collect();
        Some(match ends?.iter().all(|end| *end == RowEnd::GivenUp) {
            true => TaskNewsKind::Dropped,
            false => TaskNewsKind::Done,
        })
    }
}

/// The work that a message from a chat gave, as far as it is still to be done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Work {
    /// The whole task, which was opened for the message.
    Task,
    /// These rows of a task, which did not end; none once the work is over.
    Rows(Vec<String>),
    /// Nobody named the row that does it, in a task that was there before the message.
    Unnamed,
}

impl Work {
    /// That of `chatted`, a message that `task` took.
    pub fn of(task: &Task, chatted: &Chatted) -> Option<Work> {
        let filed = Hears::filed(task, &chatted.message)?;
        Some(match Hears::of(task, chatted, filed) {
            Hears::Task { .. } => Work::Task,
            Hears::Rows(rows) => Work::Rows(rows.waiting().map(str::to_owned).collect()),
            Hears::Nothing => Work::Unnamed,
        })
    }

    /// When the work that `task` does for its message `chatted` opened again last, after it was over.
    pub fn reopened(task: &Task, chatted: &Chatted) -> Option<At> {
        ThreadRows::of(task, chatted)?.reopened()
    }

    /// Whether nothing of it is left to do, though its task may be open.
    pub fn is_over(&self) -> bool {
        matches!(self, Work::Rows(rows) if rows.is_empty())
    }
}

/// Whose requests a thread hears of.
enum Hears<'t> {
    /// Those of the whole task, which was opened for its message, but for what does the work of its `others` alone.
    Task { others: Vec<ThreadRows<'t>> },
    /// Those of these rows, whose end is the thread's.
    Rows(ThreadRows<'t>),
    /// Nobody's: the task was there before the message, and nobody said which row does its work.
    Nothing,
}

impl<'t> Hears<'t> {
    /// The place among the events of `task` of the one that took `message`; none where it did not take it.
    fn filed(task: &Task, message: &ChatMessage) -> Option<usize> {
        let is_taken = |body: &Body| matches!(body, Body::Chatted(chatted) if chatted.message == *message);
        task.events.iter().position(|event| is_taken(&event.body))
    }

    /// What the thread of `chatted` hears, a message that `task` took with its event `filed`.
    fn of(task: &'t Task, chatted: &'t Chatted, filed: usize) -> Hears<'t> {
        if let Some(rows) = ThreadRows::of(task, chatted) {
            return Hears::Rows(rows);
        }
        let opens = |body: &Body| {
            matches!(body, Body::Created(_) | Body::Joined(_) | Body::Assigned(_))
        };
        match task
            .events
            .iter()
            .take(filed)
            .all(|event| opens(&event.body))
        {
            true => Hears::Task {
                others: ThreadRows::all(task).collect(),
            },
            false => Hears::Nothing,
        }
    }

    fn holds(&self, request: &PullRequestRef) -> bool {
        match self {
            Hears::Task { others } => {
                let Some(first) = others.first() else {
                    return true;
                };
                let rows = first.task.rows_of(request, Of::Any);
                let is_others = |row: &str| others.iter().any(|rows| rows.have(row));
                rows.is_empty() || rows.iter().any(|row| !is_others(row))
            }
            Hears::Rows(rows) => rows.hold(request),
            Hears::Nothing => false,
        }
    }
}

impl Happened {
    /// All that the threads of `task`'s messages may hear, each the oldest first; nothing of a task that no chat gave.
    pub fn all(task: &Task) -> Vec<Happened> {
        let messages = task.chatted.iter();
        messages
            .flat_map(|chatted| Happened::of(task, chatted))
            .collect()
    }

    /// All that the thread of `chatted`, a message of `task`, may hear, the oldest first. It begins with the message: a
    /// request that was there before is no news. While the rows it hears of are all over, or their task is, it hears nothing.
    /// Of a task kept back it hears no pull request.
    fn of(task: &Task, chatted: &Chatted) -> Vec<Happened> {
        let (Some(filed), Ok(id)) = (
            Hears::filed(task, &chatted.message),
            task.id.parse::<TaskId>(),
        ) else {
            return Vec::new();
        };
        let hears = Hears::of(task, chatted, filed);
        let mut known: Vec<TaskNewsKind> = Vec::new();
        let mut ends = RowEnds::default();
        let mut is_closed = false;
        let mut all = Vec::new();
        for (place, written) in task.events.iter().enumerate() {
            let mut rows_end = None;
            if let Hears::Rows(rows) = &hears
                && place > filed
            {
                let was_over = is_closed || rows.end(&ends).is_some();
                ends.hear(&written.body);
                if let Body::StepTaken(taken) = &written.body {
                    is_closed = taken.step == Step::Done.to_string();
                }
                if was_over {
                    continue;
                }
                rows_end = rows.end(&ends);
            }
            let kind = match &written.body {
                Body::Chatted(_) if place == filed => {
                    Some(TaskNewsKind::Opened { id: id.clone() })
                }
                Body::StepTaken(taken) if taken.step == Step::Done.to_string() => {
                    Some(match taken.note.starts_with(STOPPED) {
                        true => TaskNewsKind::Dropped,
                        false => TaskNewsKind::Done,
                    })
                }
                Body::PrSettled(settled) if settled.state == PrState::Merged => {
                    let request = settled.url.of(task).link().cloned();
                    request
                        .filter(|request| hears.holds(request))
                        .map(|request| TaskNewsKind::RequestMerged { request })
                }
                body => match task.links(body) {
                    Some(request) => {
                        hears.holds(request).then(|| TaskNewsKind::RequestOpened {
                            request: request.clone(),
                        })
                    }
                    None => rows_end,
                },
            };
            let Some(kind) = kind else {
                continue;
            };
            // A request linked anew is no news, nor one that GitHub tells of twice.
            if kind.waits_for_release()
                && (task.telling == Some(Telling::KeptBack) || known.contains(&kind))
            {
                continue;
            }
            known.push(kind.clone());
            if place < filed {
                continue;
            }
            all.push(Happened {
                at: written.at,
                news: TaskNews {
                    thread: chatted.thread.clone(),
                    from: chatted.from.clone(),
                    kind,
                },
            });
        }
        all
    }
}
