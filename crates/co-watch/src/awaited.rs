//! What the open plans wait for that no plan holds, read for the duties that look whether it came.

use std::collections::BTreeMap;

use co_core::{
    Body,
    Routing,
};
use co_github::NoCarry;
use co_store::{
    What,
    roster::Session,
    store::{
        Store,
        Writer,
    },
    task::{
        LoadError,
        Task,
        Tasks as _,
    },
};

/// A store whose plans name what their rows wait for.
pub(crate) trait Awaited {
    /// Each thing of one kind, as `pick` takes it, that an unfinished row of an open plan waits or is held for and no
    /// task satisfies `already` for, with the first task that names it.
    fn awaited<T: Ord>(
        &self,
        pick: impl Fn(What) -> Option<T>,
        already: impl Fn(&Task, &T) -> bool,
    ) -> Result<BTreeMap<T, String>, LoadError>;

    /// Writes into the log of `task` that it came.
    fn came(&self, task: &str, body: Body, routing: &Routing) -> Result<(), LoadError>;
}

impl Awaited for Store {
    fn awaited<T: Ord>(
        &self,
        pick: impl Fn(What) -> Option<T>,
        already: impl Fn(&Task, &T) -> bool,
    ) -> Result<BTreeMap<T, String>, LoadError> {
        let tasks = self.tasks()?.tasks;
        let mut awaited = BTreeMap::new();
        for task in tasks.iter().filter(|task| task.open()) {
            let rows = self.plan(&task.id)?.rows();
            let open = rows.into_iter().filter(|row| !row.closed());
            let needs = open.flat_map(|row| row.held_for().into_iter().chain(row.needs));
            for one in needs.filter_map(|need| pick(need.what)) {
                awaited.entry(one).or_insert_with(|| task.id.clone());
            }
        }
        awaited.retain(|one, _| tasks.iter().all(|task| !already(task, one)));
        Ok(awaited)
    }

    fn came(&self, task: &str, body: Body, routing: &Routing) -> Result<(), LoadError> {
        let writer = Writer {
            session: &Session::watcher(),
            routing,
            carry: &mut NoCarry,
        };
        self.append(task, |_| Ok::<_, LoadError>(body.clone()), writer, None)?;
        Ok(())
    }
}
