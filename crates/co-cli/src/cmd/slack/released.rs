//! The open tasks released for the chat, as the application may tell of them to somebody who gives tasks.

use std::{
    collections::BTreeSet,
    fmt,
};

use co_core::{
    Refusal,
    TaskId,
    daemon::Serves as _,
};
use co_messages::members::KeptStaff;
use co_page::tasks::{
    OpenTask,
    OpenTasks,
};
use co_reader::{
    Page,
    SlackLevel,
};
use co_shown::Line;
use co_store::task::Telling;

use super::shelf::Pages;

/// Writes a page for each open task that is released, of what the owner's page shows of it.
pub struct ReleasedTasks(pub OpenTasks);

impl ReleasedTasks {
    /// Each task that `staff`'s store has as released.
    pub fn ids(staff: &KeptStaff) -> Result<BTreeSet<TaskId>, Refusal> {
        staff.read(|index, _| {
            let released = index
                .tasks()
                .filter(|task| task.telling == Some(Telling::Released));
            released.filter_map(|task| task.id.parse().ok()).collect()
        })
    }
}

impl Pages for ReleasedTasks {
    /// A task whose title the owner's page holds back has none, nor one whose title names a task that is not released. A
    /// goal that names such a task stays out of its page.
    fn pages(&self) -> Result<Vec<Page>, Refusal> {
        let standing = self.0.serve(())?;
        // Read after the rest, so that a task kept back meanwhile is gone.
        let released = ReleasedTasks::ids(&self.0.staff)?;
        // Whoever reads `t-0007` knows which task is meant.
        let tells = |text: &&Line| {
            TaskId::named_in(&text.as_str().to_ascii_uppercase())
                .all(|id| released.contains(&id))
        };
        let told = standing
            .tasks
            .iter()
            .filter(|task| released.contains(&task.id));
        Ok(told
            .filter_map(|task| {
                let told = Told {
                    task,
                    title: task.title.as_ref().filter(tells)?,
                    goal: task.more.goal.as_ref().filter(tells),
                };
                Some(Page {
                    name: format!("tasks/{}", task.id),
                    text: told.to_string(),
                    level: SlackLevel::Work,
                })
            })
            .collect())
    }
}

/// What is told of a task, a line for each thing.
struct Told<'t> {
    task: &'t OpenTask,
    title: &'t Line,
    goal: Option<&'t Line>,
}

impl fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Told { task, title, goal } = self;
        writeln!(f, "{}: {title}", task.id)?;
        if let Some(goal) = goal {
            writeln!(f, "goal: {goal}")?;
        }
        writeln!(f, "step: {}", task.step)?;
        if let Some(since) = task.paused {
            writeln!(f, "paused since {since}")?;
        }
        if let Some(filled) = task.more.filled {
            writeln!(f, "parts done: {} of {}", filled.done, filled.all)?;
        }
        for pr in &task.lists.prs {
            let (owner, repo, number) = (&pr.owner, &pr.repo, pr.number);
            writeln!(
                f,
                "open change: https://github.com/{owner}/{repo}/pull/{number}"
            )?;
        }
        Ok(())
    }
}
