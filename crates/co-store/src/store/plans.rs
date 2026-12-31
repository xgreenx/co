//! Each task's plan as `co` last committed it, by its creation or by `co plan`, kept from one read of the branch to the
//! next.

use std::{
    collections::BTreeMap,
    sync::Arc,
};

use co_core::{
    Ancestry as _,
    Holds,
    Whole as _,
};
use co_github::GitObjects;

use super::{
    ReadStore,
    StoreError,
    git::Git,
    snapshot::OWN,
};
use crate::task::{
    Task,
    TaskFile,
};

/// The step of a commit's subject that opens a task, with its files from the templates.
const CREATED: &str = "created";

/// The plans at one commit of the branch.
#[derive(Clone, Debug, Default)]
pub(crate) struct Plans {
    /// The commit; none before the first read.
    sha: Option<String>,
    /// Each task's text, by its id: the one of the last commit whose subject names `<task>: plan.md`, or its creation,
    /// which writes the template.
    texts: BTreeMap<String, String>,
}

impl ReadStore {
    /// The plans at the commit `sha`. The history is searched once for all tasks, and from then on only the commits
    /// since the last read, where `sha` goes on from it.
    pub(crate) fn plans(&self, sha: &str) -> Result<Arc<Plans>, StoreError> {
        let mut kept = self.plans.lock().whole();
        if kept.sha.as_deref() != Some(sha) {
            let main = self.record_folder()?;
            *kept = Arc::new(kept.at(sha, &self.git_in(&main))?);
        }
        Ok(kept.clone())
    }
}

impl Plans {
    /// The text of `task_id`'s plan; empty where `co` wrote none.
    pub(crate) fn text(&self, task_id: &str) -> String {
        self.texts.get(task_id).cloned().unwrap_or_default()
    }

    /// These brought to the commit `sha`; read anew where `sha` does not go on from theirs.
    fn at(&self, sha: &str, git: &Git<'_>) -> Result<Plans, StoreError> {
        let from = match &self.sha {
            Some(old) if git.holds(sha, old)? == Holds::Yes => Some(old),
            _ => None,
        };
        let mut texts = from.map(|_| self.texts.clone()).unwrap_or_default();
        let since = from.map_or_else(|| sha.to_owned(), |old| format!("{old}..{sha}"));
        let named = format!(
            "--grep=(^|; )T-[0-9]+: ({}|{CREATED})(;|$)",
            TaskFile::Plan.to_string().replace('.', "\\.")
        );
        let log = git.run(
            &[OWN, "log", "--format=%H %s", "-E", &named, &since, "--"],
            None,
        )?;
        let mut made = BTreeMap::new();
        for (commit, subject) in log.lines().filter_map(|line| line.split_once(' ')) {
            for task in subject.split("; ").filter_map(Plans::named) {
                made.entry(task).or_insert(commit);
            }
        }
        if !made.is_empty() {
            let asked: String = made
                .iter()
                .map(|(task, commit)| format!("{commit}:{task}/{}\n", TaskFile::Plan))
                .collect();
            let out = git.bytes(&[OWN, "cat-file", "--batch"], asked.into_bytes())?;
            let mut answers = GitObjects::of(&out);
            for (task, commit) in made {
                let blob = answers.read().map_err(|e| StoreError::NoBlob {
                    place: commit.to_owned(),
                    path: format!("{task}/{}", TaskFile::Plan),
                    said: e.to_string(),
                })?;
                let text =
                    blob.map(|blob| String::from_utf8_lossy(&blob.data).into_owned());
                texts.insert(task.to_owned(), text.unwrap_or_default());
            }
        }
        Ok(Plans {
            sha: Some(sha.to_owned()),
            texts,
        })
    }

    /// The task whose plan the step `step` of a commit's subject says it wrote.
    fn named(step: &str) -> Option<&str> {
        let (task, file) = step.split_once(": ")?;
        let writes = file == TaskFile::Plan.name() || file == CREATED;
        (writes && Task::is_id(task)).then_some(task)
    }
}
