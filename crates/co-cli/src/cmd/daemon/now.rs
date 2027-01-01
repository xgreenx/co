//! What a word of the owner's may name, as the company stands now.

use std::{
    collections::BTreeSet,
    sync::Arc,
};

use co_core::{
    Build,
    MANAGER,
    MemberName,
    Refusal,
    TaskId,
};
use co_ledger::decisions::RowName;
use co_messages::{
    awaited::Item,
    files::Sum,
    members::KeptStaff,
    messages::room::Room,
    word::{
        CommentReader,
        Company,
    },
};
use co_roles::roles::Catalog;
use co_store::{
    settings::Settings,
    task::Task,
};

use crate::cmd::slack::handed::HandedFile;

/// The owner's list, the members, the tasks and the roles, each read as it is asked for.
pub struct Now {
    /// The room that holds the owner's list.
    pub room: Arc<Room>,
    /// The members and the tasks.
    pub staff: Arc<KeptStaff>,
    /// Which members are off.
    pub settings: Settings,
    /// The settings that name the roles.
    pub build: Build,
    /// What came from the chat.
    pub chat: Arc<HandedFile>,
}

impl Now {
    /// The session of the team lead at work on the task; none without one, and none for a closed task.
    pub fn lead(&self, task: &TaskId) -> Result<Option<String>, Refusal> {
        let (is_open, lead) = self.staff.led(task, &self.settings.now())?;
        Ok(lead.filter(|_| is_open))
    }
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
        let role =
            name != MANAGER && directory.roles.contains_key(directory.address(&name));
        Ok(!role
            && directory
                .resolve(&name)
                .is_ok_and(|members| members.len() == 1))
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

    fn goes_to(
        &self,
        task: &TaskId,
        row: Option<&RowName>,
    ) -> Result<CommentReader, Refusal> {
        self.staff.goes_to(task, row, &self.settings.now())
    }

    fn files(&self) -> Result<BTreeSet<Sum>, Refusal> {
        let notes = self.staff.read(|index, _| {
            if let Some((task, why)) = index.broken().iter().next() {
                return Err(Refusal::new(format!(
                    "the log of {task} does not load: {why}"
                )));
            }
            let files = index
                .tasks()
                .flat_map(Task::notes)
                .flat_map(|note| &note.told.files);
            Ok(files.map(|file| file.sum.clone()).collect::<BTreeSet<_>>())
        })??;
        let mut files = self.chat.read()?.files();
        files.extend(notes);
        self.room
            .read(|mailroom| files.extend(mailroom.files().iter().cloned()));
        Ok(files)
    }
}
