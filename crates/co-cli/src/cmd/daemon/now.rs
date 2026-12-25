//! What a word of the owner's may name, as the company stands now.

use std::collections::BTreeSet;
use std::sync::Arc;

use co_core::{Build, MANAGER, MemberName, Refusal, StaffLimits, TEAM_LEAD, TaskId};
use co_ledger::decisions::RowName;
use co_messages::awaited::Item;
use co_messages::files::Sum;
use co_messages::members::KeptStaff;
use co_messages::messages::room::Room;
use co_messages::word::{Company, RowNow};
use co_roles::roles::Catalog;
use co_store::Plan;
use co_store::store::ReadStore;
use co_store::task::{Task, TaskFile, Tasks as _};

/// The owner's list, the members, the tasks and the roles, each read as it is asked for.
pub struct Now {
    /// The room that holds the owner's list.
    pub room: Arc<Room>,
    /// The members and the tasks.
    pub staff: Arc<KeptStaff>,
    /// The store, for the plans.
    pub store: Arc<ReadStore>,
    /// Which members are off.
    pub limits: Arc<StaffLimits>,
    /// The settings that name the roles.
    pub build: Build,
}

impl Company for Now {
    fn item(&self, n: u32) -> Option<Item> {
        self.room
            .read(|mailroom| mailroom.awaited_item(n).map(|item| mailroom.item(item)))
    }

    /// A role's name names no member, though one alone may hold it; the manager's is an address of its own.
    fn member(&self, name: &MemberName) -> Result<bool, Refusal> {
        let name = name.to_string();
        let directory = self.staff.members()?.directory;
        let role = name != MANAGER && directory.roles.contains_key(directory.address(&name));
        Ok(!role && directory.resolve(&name).is_ok_and(|members| members.len() == 1))
    }

    fn role(&self, name: &MemberName) -> Result<bool, Refusal> {
        let catalog = Catalog::load(&self.build)?;
        let directory = self.staff.members()?.directory;
        Ok(catalog.roles.contains_key(directory.address(name.as_str())))
    }

    fn open(&self, task: &TaskId) -> Result<bool, Refusal> {
        self.staff
            .read(|index, _| index.task(task).is_some_and(|found| found.open()))
    }

    fn known(&self, task: &TaskId) -> Result<bool, Refusal> {
        self.staff.read(|index, _| index.task(task).is_some())
    }

    fn lead(&self, task: &TaskId) -> Result<Option<String>, Refusal> {
        self.staff.read(|index, roster| {
            let gone = roster.gone(&self.limits);
            let found = index.task(task).filter(|found| found.open())?;
            let lead = found.lead(&gone)?;
            // Without a team lead, the manager runs the task.
            (found.members.get(lead)? == TEAM_LEAD).then(|| lead.to_owned())
        })
    }

    /// Of two rows of one name the open one, as when a member takes it. Nobody holds one that is over.
    fn row(&self, task: &TaskId, row: &RowName) -> Result<Option<RowNow>, Refusal> {
        let plan = Plan::from(self.store.text(task.as_str(), TaskFile::Plan)?.as_str());
        let rows = plan.unfinished().into_iter().chain(plan.rows());
        let named = rows.into_iter().find(|written| row.names(written));
        Ok(named.map(|named| RowNow {
            taker: named.taker().filter(|_| named.open()).map(str::to_owned),
        }))
    }

    fn files(&self) -> Result<BTreeSet<Sum>, Refusal> {
        let notes = self.staff.read(|index, _| {
            if let Some((task, why)) = index.broken().iter().next() {
                return Err(Refusal::new(format!("the log of {task} does not load: {why}")));
            }
            let files = index.tasks().flat_map(Task::notes).flat_map(|note| &note.told.files);
            Ok(files.map(|file| file.sum.clone()).collect::<BTreeSet<_>>())
        })??;
        Ok(self
            .room
            .read(|mailroom| mailroom.files().union(&notes).cloned().collect()))
    }
}
