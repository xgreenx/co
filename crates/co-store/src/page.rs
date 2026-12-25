//! `co task show`: one task on one screen.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::{Plan, Row};
use co_core::EveryLine as _;
use co_github::github::GitHub;

use crate::board::Links;
use crate::called::{self, called};
use crate::raised::TaskQuestions;
use crate::roster::{Directory, DirectoryError};
use crate::store::{ReadStore, StoreError};
use crate::task::Task;

/// A task's step and title, its members by role, how many of its PRs are open and whose move each of those waits on, its
/// open blockers, and the open rows of the plan `co plan` last wrote, each with its owner and its points.
pub struct Page(String);

/// Why a task has no page.
#[derive(Debug, thiserror::Error)]
pub enum PageError {
    /// Its members have no names.
    #[error(transparent)]
    Directory(#[from] DirectoryError),
    /// Its plan does not read.
    #[error(transparent)]
    Store(#[from] StoreError),
}

impl Page {
    /// The page of `task` in `store`, its PRs' states read from `github`; without one, each PR shows by
    /// its turn. Without `questions` it says that they are not known.
    pub fn of(
        store: &ReadStore,
        task: &Task,
        github: Option<&dyn GitHub>,
        questions: Option<&TaskQuestions>,
    ) -> Result<Page, PageError> {
        let directory = Directory::load(store)?;
        let plan = Plan::from(store.snapshot()?.planned(&task.id)?.as_str());
        let mut page = format!("{}  {}  {}\n", task.id, task.step(), task.title);
        if let Some(telling) = task.telling {
            page += &format!("in a chat: {telling}\n");
        }
        let mut roles: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
        for (member, role) in &task.members {
            roles.entry(role).or_default().insert(directory.label(member));
        }
        page += "members\n";
        for (role, names) in roles {
            // The member that opened the task has its role's key for a name.
            let names: Vec<String> = names.into_iter().map(|name| called(name).to_string()).collect();
            page += &format!("  {}: {}\n", called(role), names.join(", "));
        }
        let links = github.map_or_else(Links::default, |github| Links::of(github, [task]));
        let open = links.open(task);
        page += &format!("pull requests, {} open of {}\n", open.len(), task.prs.len());
        page.extend(open);
        if questions.is_none() {
            page += "whether a question holds it is not known: the daemon did not tell\n";
        }
        let none = TaskQuestions::default();
        let blockers = questions.unwrap_or(&none).holding(task);
        if !blockers.is_empty() {
            page += "open blockers\n";
        }
        for blocker in blockers {
            page += &format!(
                "  {} to {}: {}\n",
                blocker.id,
                called(&blocker.to),
                blocker.what().unwrap_or_default().every_line().join(" ")
            );
        }
        let rows = plan.open_rows();
        page += &format!("open rows, {}\n", rows.len());
        for row in rows {
            let points = row
                .points
                .map(|points| format!("  points {points}"))
                .unwrap_or_default();
            page += &format!("  {}  {}{points}\n", Row::cut(&row.label), called::row(&row.owner));
        }
        Ok(Page(page))
    }
}

impl fmt::Display for Page {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
