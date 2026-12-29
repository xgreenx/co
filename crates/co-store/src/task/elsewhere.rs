//! Who wrote a part of a change by the rows of other tasks than the one that asks.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    sync::Arc,
};

use co_core::{
    ChangeName,
    NamesChange,
};

use super::Task;

impl Task {
    /// Tells each of `tasks` who wrote a part of a change of its own by a row of another one. A task whose answer stays as
    /// it was stays shared.
    pub(crate) fn tell_writers<'t>(tasks: impl IntoIterator<Item = &'t mut Arc<Task>>) {
        let mut tasks: Vec<&mut Arc<Task>> = tasks.into_iter().collect();
        let mut holders: HashMap<ChangeName, Vec<usize>> = HashMap::new();
        for (at, task) in tasks.iter().enumerate() {
            for change in task.requests.keys() {
                let name = task.name_for_all(change);
                holders.entry(name).or_default().push(at);
            }
        }
        holders.retain(|_, held| held.len() > 1);
        let mut told: Vec<BTreeMap<ChangeName, BTreeSet<String>>> =
            vec![BTreeMap::new(); tasks.len()];
        for (change, held) in &holders {
            for (at, task) in held.iter().filter_map(|at| Some((at, tasks.get(*at)?))) {
                let writers: BTreeSet<String> =
                    task.writers(change).map(str::to_owned).collect();
                for other in held.iter().filter(|other| *other != at) {
                    if let Some(told) = told.get_mut(*other)
                        && !writers.is_empty()
                    {
                        let own = told.entry(change.clone()).or_default();
                        own.extend(writers.iter().cloned());
                    }
                }
            }
        }
        for (task, told) in tasks.iter_mut().zip(told) {
            if task.written_elsewhere != told {
                Arc::make_mut(task).written_elsewhere = told;
            }
        }
    }

    /// Whether `member` wrote a part of `change`, by a row of this task or of another one that was read with it.
    pub(crate) fn knows_writer(&self, change: &ChangeName, member: &str) -> bool {
        self.has_written(change, member)
            || self
                .written_elsewhere
                .get(&self.name_for_all(change))
                .is_some_and(|writers| writers.contains(member))
    }

    /// The name of `change` in every task: the pull request that shows it, else its own.
    fn name_for_all(&self, change: &ChangeName) -> ChangeName {
        self.shown_by(change)
            .map_or_else(|| change.clone(), NamesChange::name)
    }
}
