//! What a member did for rows in the conversation that it runs, by the logs of the tasks.

use std::{
    collections::BTreeMap,
    iter,
    sync::Arc,
};

use co_core::{
    At,
    Body,
    Event,
    PullRequestRef,
    TaskId,
};

use crate::{
    order::Subtask,
    roster::Running,
    task::{
        Of,
        Task,
    },
};

/// What a member did for rows in its conversation.
#[derive(Debug, Default)]
pub struct WorkedOn {
    /// Each row that it wrote something for, with when it last did; none that it let go, whose account went with it.
    pub rows: BTreeMap<Subtask, At>,
}

impl WorkedOn {
    /// What `session` did, as `tasks` tell, since it began the conversation that is `running`.
    pub fn since(tasks: &[Arc<Task>], session: &str, running: &Running) -> WorkedOn {
        let mut events: Vec<(&Task, &Event)> = Vec::new();
        for task in tasks {
            let newest = task.events.iter().rev();
            let since = newest.take_while(|event| event.at > running.since);
            let own = since.filter(|event| event.session == session);
            events.extend(own.map(|event| (&**task, &**event)));
        }
        // The newest first within a task: turned round, those of one moment stand as the log has them.
        events.reverse();
        events.sort_by_key(|(_, event)| event.at);
        let began = WorkedOn::began_with(tasks, session, running.since);
        WorkedOn::of(began, &events, &running.conversation)
    }

    /// What `events` tell, a member's own with their tasks, the oldest first, after its `conversation` began with the rows
    /// `began`. A row that it took to begin it in another conversation is none of these.
    fn of(
        began: BTreeMap<Subtask, At>,
        events: &[(&Task, &Event)],
        conversation: &str,
    ) -> WorkedOn {
        let mut worked = WorkedOn { rows: began };
        for (task, event) in events {
            let Ok(id) = task.id.parse() else {
                continue;
            };
            let named = |row: &String| Subtask {
                task: TaskId::clone(&id),
                row: row.clone(),
            };
            let rows: Vec<String> = match &event.body {
                Body::Taken(taken) if taken.leaves.as_deref() == Some(conversation) => {
                    continue;
                }
                Body::Taken(taken) => vec![taken.row.clone()],
                Body::WentBack(_) => continue,
                Body::Left(left) => {
                    worked.rows.remove(&named(&left.row));
                    continue;
                }
                _ => WorkedOn::rows_of(task, event),
            };
            for row in &rows {
                worked.rows.insert(named(row), event.at);
            }
        }
        worked
    }

    /// The rows of `task` that a member worked on where the log has `event` of it, a take and a let-go aside. Its verdict on
    /// its own request is the last that it writes of a round of mending.
    fn rows_of(task: &Task, event: &Event) -> Vec<String> {
        match &event.body {
            Body::Finished(finished) => vec![finished.row.clone()],
            Body::LookLater(later) => vec![later.row.clone()],
            Body::PrRow(row) => {
                iter::once(&row.row).chain(&row.beside).cloned().collect()
            }
            Body::PrLinked(linked) => {
                let pr = linked.url.of(task).first();
                task.rows_of(&*pr, Of::Any).to_vec()
            }
            Body::Verdict(verdict) => match verdict.subject.of(task).link() {
                Some(pr) if WorkedOn::is_own(task, event, pr) => {
                    task.rows_of(pr, Of::Any).to_vec()
                }
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
    }

    /// Whether whoever wrote `event` of `task` is the author of `pr`.
    fn is_own(task: &Task, event: &Event, pr: &PullRequestRef) -> bool {
        task.self_reviewer(pr) == Some(task.member_id(&event.session))
    }

    /// The piece that `session` took last before its conversation began, where nothing in the log of `tasks` says that it went
    /// on with it before: the conversation began with it.
    fn began_with(
        tasks: &[Arc<Task>],
        session: &str,
        since: At,
    ) -> BTreeMap<Subtask, At> {
        let last = tasks.iter().filter_map(|task| {
            let own = task.names.get(task.member_id(session))?;
            let takes = task.row_takes.values();
            let own = takes.filter(|take| take.name == *own && take.at <= since);
            Some((own.map(|take| take.at).max()?, task))
        });
        let Some((_, task)) = last.max_by_key(|(at, _)| *at) else {
            return BTreeMap::new();
        };
        let Ok(id) = task.id.parse::<TaskId>() else {
            return BTreeMap::new();
        };
        let own = task
            .events
            .iter()
            .rev()
            .filter(|event| event.at <= since && event.session == session);
        let mut after: Vec<&Event> = Vec::new();
        for event in own {
            after.push(event);
            if matches!(&event.body, Body::Taken(taken) if taken.said.joins.is_none()) {
                break;
            }
        }
        let mut piece: Vec<&String> = Vec::new();
        for event in after.into_iter().rev() {
            match &event.body {
                Body::Taken(taken) => match &taken.said.joins {
                    Some(row) if !piece.contains(&row) => {}
                    _ => piece.push(&taken.row),
                },
                Body::Left(left) => piece.retain(|row| **row != left.row),
                Body::Summed(summed) if piece.contains(&&summed.row) => piece.clear(),
                _ => {
                    let rows = WorkedOn::rows_of(task, event);
                    if rows.iter().any(|row| piece.contains(&row)) {
                        piece.clear();
                    }
                }
            }
        }
        let rows = piece.into_iter().map(|row| {
            let row = Subtask {
                task: id.clone(),
                row: row.clone(),
            };
            (row, since)
        });
        rows.collect()
    }
}
