//! A task store with the roster's hires and fires.

use std::{
    fs::{
        self,
        OpenOptions,
    },
    io::Write,
};

use co_core::{
    Assigned,
    At,
};
use co_fixtures::tasks::{
    AT,
    TaskFolder,
    session,
};
use co_store::{
    log::LogRow as _,
    roster::{
        CLAUDE,
        Change,
        FOLDER,
    },
    store::CURRENT,
};

use super::fixture::Outcome;

/// The manager's session, which opens and staffs every task here.
pub(crate) const MANAGER: &str = "local_m";

/// A task folder whose tasks the manager opens and staffs.
pub(crate) struct Staffed {
    /// The folder.
    pub(crate) folder: TaskFolder,
}

impl Staffed {
    pub(crate) fn open() -> Staffed {
        Staffed {
            folder: TaskFolder::open(),
        }
    }

    /// A new open task; its id.
    pub(crate) fn task(&self) -> String {
        self.folder.create("A task", &session(MANAGER)).id
    }

    /// `member`, named `name`, holds `role` in `task`.
    pub(crate) fn assign(
        &self,
        task: &str,
        role: &str,
        member: &str,
        name: &str,
    ) -> Outcome {
        let assigned = Assigned {
            role: role.into(),
            member: member.into(),
            name: name.into(),
            repo: None,
            reviews: String::new(),
        };
        self.folder
            .append(task, &session(MANAGER), assigned.into(), None)?;
        Ok(())
    }

    /// `name` hired in `role` under `member`'s session.
    pub(crate) fn hire(&self, role: &str, member: &str, name: &str) -> Outcome {
        self.staff(Change::Hired {
            at: AT.parse::<At>()?,
            session: member.into(),
            name: name.into(),
            role: role.into(),
            harness: CLAUDE.into(),
        })
    }

    /// `name` fired.
    pub(crate) fn fire(&self, name: &str) -> Outcome {
        self.staff(Change::Fired {
            at: AT.parse::<At>()?,
            name: name.into(),
        })
    }

    /// `change` appended to the roster's log.
    fn staff(&self, change: Change) -> Outcome {
        let folder = self.folder.root().join(FOLDER);
        fs::create_dir_all(&folder)?;
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(folder.join(CURRENT))?;
        Ok(writeln!(log, "{}", change.line()?)?)
    }
}
