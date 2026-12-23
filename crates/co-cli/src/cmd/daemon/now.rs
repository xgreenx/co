//! What a word of the owner's may name, as the company stands now.

use std::sync::Arc;

use co_core::{Build, MANAGER, MemberName, Refusal, TaskId};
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
    /// The settings that name the roles.
    pub build: Build,
}

impl Company for Now {
    fn item(&self, n: u32) -> Option<Item> {
        self.room
            .read(|mailroom| mailroom.awaited_items().find(|item| item.n == n).map(Item::from))
    }

    /// A role's name names no member, though one alone may hold it; the manager's is an address of its own.
    fn member(&self, name: &MemberName) -> Result<bool, Refusal> {
        let name = name.to_string();
        let directory = self.staff.members()?.directory;
        let role = name != MANAGER && directory.roles.contains_key(&name);
        Ok(!role && directory.resolve(&name).is_ok_and(|members| members.len() == 1))
    }

    fn role(&self, name: &MemberName) -> Result<bool, Refusal> {
        let catalog = Catalog::load(&self.build).map_err(|e| Refusal::new(e.to_string()))?;
        Ok(catalog.roles.contains_key(&name.to_string()))
    }

    fn open(&self, task: &TaskId) -> Result<bool, Refusal> {
        let task = task.to_string();
        self.staff
            .read(|index, _| index.tasks().any(|found| found.id == task && found.open()))
    }
}
