//! What became of the tasks from the chat, as the store tells it, for the threads they were given in.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_core::{
    At,
    Body,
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

/// The rows that do the work of the message that a task took from a chat: the one named for it, and what a merged design
/// split it into.
#[derive(Clone, Debug)]
pub struct ThreadRows<'t> {
    task: &'t Task,
    rows: Vec<&'t str>,
}

impl<'t> ThreadRows<'t> {
    /// Those of `task`; none where nobody named a row.
    pub fn of(task: &'t Task) -> Option<ThreadRows<'t>> {
        let named = task.chatted.as_ref()?.row.as_deref()?;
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
        Some(ThreadRows { task, rows })
    }

    /// Those that no design split: once each is over, the message's work is.
    pub fn whole(&self) -> impl Iterator<Item = &'t str> {
        let designs = || self.task.designed.values();
        self.rows
            .iter()
            .copied()
            .filter(move |row| designs().all(|design| Row::id_of(&design.of) != *row))
    }

    /// Whether `request` is for one of them.
    fn hold(&self, request: &PullRequestRef) -> bool {
        let rows = self.task.rows_of(request, Of::Any);
        rows.iter().any(|row| self.rows.contains(&Row::id_of(row)))
    }

    /// Those of [`ThreadRows::whole`] that did not end since the message was filed.
    pub fn waiting(&self) -> impl Iterator<Item = &'t str> {
        let since = self
            .task
            .events
            .iter()
            .skip_while(|event| !matches!(event.body, Body::Chatted(_)));
        let ended: BTreeSet<&str> = since
            .filter_map(|event| self.ended(&event.body))
            .map(|(row, _)| row)
            .collect();
        self.whole().filter(move |row| !ended.contains(row))
    }

    /// The one of [`ThreadRows::whole`] that `body` ends, and how.
    fn ended(&self, body: &'t Body) -> Option<(&'t str, RowEnd)> {
        let (row, end) = match body {
            Body::Finished(finished) if finished.dropped.is_none() => {
                (&finished.row, RowEnd::Done)
            }
            Body::Finished(finished) => (&finished.row, RowEnd::GivenUp),
            Body::RowCancelled(cancelled) if cancelled.state.is_some() => {
                (&cancelled.row, RowEnd::GivenUp)
            }
            _ => return None,
        };
        let row = Row::id_of(row);
        self.whole().any(|whole| whole == row).then_some((row, end))
    }

    /// What the thread hears once `body` ends the last of them; `ended` keeps the ends so far.
    fn end(
        &self,
        body: &'t Body,
        ended: &mut BTreeMap<&'t str, RowEnd>,
    ) -> Option<TaskNewsKind> {
        let (row, end) = self.ended(body)?;
        ended.insert(row, end);
        if !self.whole().all(|whole| ended.contains_key(whole)) {
            return None;
        }
        Some(match ended.values().all(|end| *end == RowEnd::GivenUp) {
            true => TaskNewsKind::Dropped,
            false => TaskNewsKind::Done,
        })
    }
}

/// How a row ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RowEnd {
    Done,
    GivenUp,
}

/// Whose requests a thread hears of.
enum Hears<'t> {
    /// Those of the whole task, which was opened for its message.
    Task,
    /// Those of these rows, whose end is the thread's.
    Rows(ThreadRows<'t>),
    /// Nobody's: the task was there before the message, and nobody said which row does its work.
    Nothing,
}

impl<'t> Hears<'t> {
    /// What the thread of `task` hears, whose message came with its event `filed`.
    fn of(task: &'t Task, filed: usize) -> Hears<'t> {
        if let Some(rows) = ThreadRows::of(task) {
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
            true => Hears::Task,
            false => Hears::Nothing,
        }
    }

    fn holds(&self, request: &PullRequestRef) -> bool {
        match self {
            Hears::Task => true,
            Hears::Rows(rows) => rows.hold(request),
            Hears::Nothing => false,
        }
    }
}

impl Happened {
    /// All that `task`'s thread may hear, the oldest first; nothing of a task that no chat gave. It begins with the
    /// message and ends with its work: a request that was there before is no news. Of a task kept back it hears no pull
    /// request.
    pub fn all(task: &Task) -> Vec<Happened> {
        let filed = task
            .events
            .iter()
            .position(|event| matches!(event.body, Body::Chatted(_)));
        let (Some(chatted), Some(filed), Ok(id)) =
            (&task.chatted, filed, task.id.parse::<TaskId>())
        else {
            return Vec::new();
        };
        let hears = Hears::of(task, filed);
        let mut known: Vec<TaskNewsKind> = Vec::new();
        let mut ended = BTreeMap::new();
        let mut all = Vec::new();
        for (place, written) in task.events.iter().enumerate() {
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
                body => match (task.links(body), &hears) {
                    (Some(request), _) => {
                        hears.holds(request).then(|| TaskNewsKind::RequestOpened {
                            request: request.clone(),
                        })
                    }
                    (None, Hears::Rows(rows)) if place > filed => {
                        rows.end(body, &mut ended)
                    }
                    (None, _) => None,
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
            let ends = matches!(kind, TaskNewsKind::Done | TaskNewsKind::Dropped);
            all.push(Happened {
                at: written.at,
                news: TaskNews {
                    thread: chatted.thread.clone(),
                    from: chatted.from.clone(),
                    kind,
                },
            });
            if ends && matches!(hears, Hears::Rows(_)) {
                break;
            }
        }
        all
    }
}
