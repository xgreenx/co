//! What a word of the owner's may name, as the company stands now.

use std::sync::Arc;

use co_core::{Build, MANAGER, MemberName, Refusal, StaffLimits, TEAM_LEAD, TaskId};
use co_messages::awaited::Item;
use co_messages::members::KeptStaff;
use co_messages::messages::room::Room;
use co_messages::word::Company;
use co_roles::roles::Catalog;

/// The owner's list, the members, the tasks and the roles, each read as it is asked for.
pub struct Now {
    /// The room that holds the owner's list.
    pub room: Arc<Room>,
    /// The members and the tasks.
    pub staff: Arc<KeptStaff>,
    /// Which members are off.
    pub limits: Arc<StaffLimits>,
    /// The settings that name the roles.
    pub build: Build,
}

impl Company for Now {
    fn item(&self, n: u32) -> Option<Item> {
        self.room.read(|mailroom| mailroom.items().find(|item| item.n == n))
    }

    /// A role's name names no member, though one alone may hold it; the manager's is an address of its own.
    fn member(&self, name: &MemberName) -> Result<bool, Refusal> {
        let name = name.to_string();
        let directory = self.staff.members()?.directory;
        let role = name != MANAGER && directory.roles.contains_key(directory.address(&name));
        Ok(!role && directory.resolve(&name).is_ok_and(|members| members.len() == 1))
    }

    fn role(&self, name: &MemberName) -> Result<bool, Refusal> {
        let catalog = Catalog::load(&self.build).map_err(|e| Refusal::new(e.to_string()))?;
        let called = self.build.role_names().map_err(|e| Refusal::new(e.to_string()))?;
        Ok(called
            .key(name.as_str())
            .is_some_and(|key| catalog.roles.contains_key(key)))
    }

    fn open(&self, task: &TaskId) -> Result<bool, Refusal> {
        let task = task.to_string();
        self.staff
            .read(|index, _| index.tasks().any(|found| found.id == task && found.open()))
    }

    fn known(&self, task: &TaskId) -> Result<bool, Refusal> {
        let task = task.to_string();
        self.staff.read(|index, _| index.tasks().any(|found| found.id == task))
    }

    fn lead(&self, task: &TaskId) -> Result<Option<String>, Refusal> {
        let task = task.to_string();
        self.staff.read(|index, roster| {
            let gone = roster.gone(&self.limits);
            let found = index.tasks().find(|found| found.id == task && found.open())?;
            let lead = found.lead(&gone)?;
            // Without a team lead, the manager runs the task.
            (found.members.get(lead)? == TEAM_LEAD).then(|| lead.to_owned())
        })
    }
}
