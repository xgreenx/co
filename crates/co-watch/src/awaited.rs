//! What the open plans wait for that no plan holds, read for the duties that look whether it came.

use std::collections::BTreeMap;

use co_core::{Body, Routing, WATCHER};
use co_github::NoCarry;
use co_store::roster::Session;
use co_store::store::{Store, Writer};
use co_store::task::{LoadError, TaskFile, Tasks as _};
use co_store::{Plan, What};

/// A store whose plans name what their rows wait for.
pub(crate) trait Awaited {
    /// Each thing of one kind, as `pick` takes it, that an unfinished row of an open plan waits or is held for, with the
    /// first task that names it.
    fn awaited<T: Ord>(&self, pick: impl Fn(What) -> Option<T>) -> Result<BTreeMap<T, String>, LoadError>;

    /// Writes into the log of `task` that it came.
    fn came(&self, task: &str, body: Body, routing: &Routing) -> Result<(), LoadError>;
}

impl Awaited for Store {
    fn awaited<T: Ord>(&self, pick: impl Fn(What) -> Option<T>) -> Result<BTreeMap<T, String>, LoadError> {
        let mut awaited = BTreeMap::new();
        for task in self.tasks()?.tasks.iter().filter(|task| task.open()) {
            let rows = Plan::from(self.text(&task.id, TaskFile::Plan)?.as_str()).rows();
            let open = rows.into_iter().filter(|row| !row.closed());
            let needs = open.flat_map(|row| row.held_for().into_iter().chain(row.needs));
            for one in needs.filter_map(|need| pick(need.what)) {
                awaited.entry(one).or_insert_with(|| task.id.clone());
            }
        }
        Ok(awaited)
    }

    fn came(&self, task: &str, body: Body, routing: &Routing) -> Result<(), LoadError> {
        let writer = Writer {
            session: &Session {
                id: WATCHER.to_owned(),
                claude: None,
            },
            routing,
            carry: &mut NoCarry,
        };
        self.append(task, |_| Ok::<_, LoadError>(body), writer, None)?;
        Ok(())
    }
}
