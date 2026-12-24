//! The open tasks released for the chat, as the application may tell of them to somebody who gives tasks.

use std::collections::BTreeSet;
use std::fmt;

use co_core::daemon::Serves as _;
use co_core::{Refusal, SlackLevel, TaskId};
use co_page::tasks::{OpenTask, OpenTasks};
use co_reader::Page;
use co_store::task::{Tasks as _, Telling};

use super::shelf::Pages;

/// Writes a page for each open task that is released, of what the owner's page shows of it.
pub struct ReleasedTasks(pub OpenTasks);

impl Pages for ReleasedTasks {
    /// A task whose title the owner's page holds back has none.
    fn pages(&self) -> Result<Vec<Page>, Refusal> {
        let standing = self.0.serve(())?;
        // Read after the rest, so that a task kept back meanwhile is gone.
        let released: BTreeSet<TaskId> = self.0.staff.read(|index, _| {
            let released = index.tasks().filter(|task| task.telling == Some(Telling::Released));
            released.filter_map(|task| task.id.parse().ok()).collect()
        })?;
        let told = standing
            .tasks
            .iter()
            .filter(|task| released.contains(&task.id) && task.title.is_some());
        Ok(told
            .map(|task| Page {
                name: format!("tasks/{}", task.id),
                text: Told(task).to_string(),
                level: SlackLevel::Work,
            })
            .collect())
    }
}

/// What is told of a task, a line for each thing.
struct Told<'t>(&'t OpenTask);

impl fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Told(task) = self;
        if let Some(title) = &task.title {
            writeln!(f, "{}: {title}", task.id)?;
        }
        if let Some(goal) = &task.goal {
            writeln!(f, "goal: {goal}")?;
        }
        writeln!(f, "step: {}", task.step)?;
        if let Some(since) = task.paused {
            writeln!(f, "paused since {since}")?;
        }
        if let Some(filled) = task.filled {
            writeln!(f, "parts done: {} of {}", filled.done, filled.all)?;
        }
        for pr in &task.prs {
            let (owner, repo, number) = (&pr.owner, &pr.repo, pr.number);
            writeln!(f, "open change: https://github.com/{owner}/{repo}/pull/{number}")?;
        }
        Ok(())
    }
}
