//! What the store says of a brief's or a release's member: the task's recorded pin, whom the member reports to, and
//! whether it still holds another open task.

use std::{
    collections::BTreeSet,
    iter,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    MANAGER,
    MemberName,
    RoleNames,
    Sha,
};
use co_store::{
    roster::{
        Directory,
        Roster,
    },
    store::ReadStore,
    task::{
        LoadError,
        Task,
        Tasks,
    },
};

use super::{
    catalog::{
        Catalog,
        Role,
    },
    personality::{
        Checkout,
        PersonalityError,
    },
    pins::{
        PinStates,
        TaskPin,
    },
    serve::{
        Pass,
        Roles,
        Served,
    },
    work::{
        Folders,
        WorkError,
    },
};

/// A checkout's task pins, each checked against the pin its task recorded and against origin's main.
#[derive(Clone, Copy)]
pub struct Pins<'p> {
    /// The checkout.
    pub root: &'p Path,
    /// Whether a pin is on origin's main.
    pub pin_state: PinStates<'p>,
}

impl Pins<'_> {
    /// The pin a brief or sync names, refused when the task it serves recorded another one.
    pub fn of(
        &self,
        commit: &Sha,
        task: Option<&Task>,
    ) -> Result<TaskPin, PersonalityError> {
        let pin = TaskPin::resolve(self.root, commit, self.pin_state)?;
        match task.and_then(|t| t.pin.as_ref().map(|recorded| (t, recorded))) {
            Some((task, recorded)) if *recorded != pin.commit => {
                Err(PersonalityError::Pin(format!(
                    "{} is pinned at {recorded}, not {}: brief with --pin {recorded}",
                    task.id, pin.commit
                )))
            }
            _ => Ok(pin),
        }
    }

    /// Keeps a task's pin in this checkout once it is the one the task recorded.
    pub fn keep(
        &self,
        commit: &Sha,
        task_id: &str,
        task: Option<&Task>,
    ) -> Result<TaskPin, PersonalityError> {
        let pin = self.of(commit, task)?;
        Checkout(self.root.to_path_buf()).keep(&pin.commit, task_id)?;
        Ok(pin)
    }
}

/// The company's members as the store records them, in the positions of the catalog.
#[derive(Clone)]
pub struct Members<'m> {
    /// The task store, with the roster.
    pub store: &'m ReadStore,
    /// The roles and the positions they hold.
    pub catalog: &'m Catalog,
    /// What the company calls its roles.
    pub called: RoleNames,
}

impl Members<'_> {
    /// The task a sync keeps its pin for; a review's session name names no task, so none.
    pub fn task(&self, id: &str) -> Result<Option<Task>, PersonalityError> {
        match self.store.load(id) {
            Ok(task) => Ok(Some(task)),
            Err(LoadError::NoTask { .. }) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    /// The role of whom a sync for `name` serves: the standing member of that name, else the member of `task` whose
    /// session is `session`; none for anybody else.
    pub fn synced(
        &self,
        name: &str,
        task: Option<&Task>,
        session: Option<&str>,
    ) -> Result<Option<String>, PersonalityError> {
        if let Some(member) = Roster::of(self.store)?.member(name) {
            return Ok(Some(member.role.clone()));
        }
        Ok(task
            .zip(session)
            .and_then(|(task, session)| task.members.get(session).cloned()))
    }

    /// The names a keep line may hold and still be served: each open task's id and its members' names, and each
    /// standing member's name. A pin only others name is dropped.
    pub fn alive(&self) -> Result<BTreeSet<String>, PersonalityError> {
        let listing = self.store.tasks()?;
        let roster = Roster::of(self.store)?;
        let open = listing.iter().filter(|t| t.open());
        let tasks =
            open.flat_map(|t| iter::once(t.id.clone()).chain(t.names.values().cloned()));
        let staff = roster.members().iter().map(|m| m.name.clone());
        Ok(tasks.chain(staff).filter(|name| !name.is_empty()).collect())
    }

    /// Whom `role`'s member `name` of `task` reports to: the member `reports` names, else the task's first member in
    /// the position its own position reports to; none for the manager.
    pub fn superior(
        &self,
        role: &Role,
        task: &Task,
        name: &str,
        reports: Option<&str>,
    ) -> Result<Option<String>, PersonalityError> {
        let directory = Directory::load(self.store)?;
        let directory = directory.calling(self.called.clone());
        if let Some(reports) = reports {
            let found = directory.resolve(reports)?;
            let [one] = found.as_slice() else {
                return Err(PersonalityError::Pin(format!(
                    "--reports {reports} names {} members who work here; name one",
                    found.len()
                )));
            };
            return Ok(Some(directory.label(one).to_owned()));
        }
        let above = role.position.reports_to.to_lowercase();
        let Some(key) = self
            .catalog
            .roles
            .values()
            .find(|r| r.position.name.to_lowercase() == above)
        else {
            return Ok(None);
        };
        let found = task.members.iter().find(|(member, held)| {
            **held == key.key
                && key.key != MANAGER
                && !directory.former.contains_key(*member)
                && directory.label(member) != name
        });
        Ok(found.map(|(member, _)| directory.label(member).to_owned()))
    }

    /// Keeps the pin `commit` for `name`, a task or a member, in the checkout of `roles` and lays what is missing. A
    /// new pin drops the keep lines that no open task or standing member names.
    pub fn keep(
        &self,
        roles: &Roles<'_>,
        commit: &Sha,
        name: &str,
    ) -> Result<Served, PersonalityError> {
        // The keep list has a line for each.
        if name.is_empty() || name.contains(char::is_whitespace) {
            return Err(PersonalityError::Pin(format!(
                "{name:?} names no task and no member"
            )));
        }
        let mut dropped = None;
        if !roles.keeps(commit, name)? {
            let pins = Pins {
                root: roles.root,
                pin_state: roles.pin_state,
            };
            pins.keep(commit, name, self.task(name)?.as_ref())?;
            dropped = self.drop_stale(roles.root, name)?;
        }
        let mut served = roles.serve(Pass::New)?;
        served.changed.splice(..0, dropped);
        Ok(served)
    }

    /// Drops the pins that `task` kept in the checkout of `roles`, and the cards that nobody else keeps; refuses, changing
    /// nothing, while `task` names a member that holds another open task.
    pub fn let_go(&self, roles: &Roles<'_>, task: &str) -> Result<Served, WorkError> {
        self.free(Some(task), None)?;
        Checkout(roles.root.to_path_buf()).release(task)?;
        let dropped = self.drop_stale(roles.root, task)?;
        let mut served = roles.serve(Pass::New)?;
        served.changed.splice(..0, dropped);
        Ok(served)
    }

    /// Drops the keep lines no open task or standing member names, `keeping` aside; says how many went.
    fn drop_stale(
        &self,
        root: &Path,
        keeping: &str,
    ) -> Result<Option<String>, PersonalityError> {
        let names = self.alive()?;
        let dropped = Checkout(root.to_path_buf())
            .retain(|task| task == keeping || names.contains(task))?
            .len();
        Ok((dropped > 0).then(|| {
            format!("dropped {dropped} keep lines no open task or standing member names")
        }))
    }

    /// Removes `name`'s work folder of `folders`; refuses, changing nothing, while it or `task` names a member that holds
    /// an open task other than `task`, or the folder keeps unsaved work. Returns the folder removed.
    pub fn release(
        &self,
        task: Option<&str>,
        name: Option<&MemberName>,
        folders: &Folders<'_>,
    ) -> Result<Option<PathBuf>, WorkError> {
        self.free(task, name)?;
        match name {
            Some(name) => folders.of(name)?.remove(),
            None => Ok(None),
        }
    }

    /// Refuses while `task` or `name` names a member that holds an open task other than `task`.
    fn free(
        &self,
        task: Option<&str>,
        name: Option<&MemberName>,
    ) -> Result<(), WorkError> {
        let roster = Roster::of(self.store)?;
        let listing = self.store.tasks()?;
        let who: BTreeSet<&str> = task
            .into_iter()
            .chain(name.map(MemberName::as_str))
            .collect();
        for who in who {
            let session = roster.member(who).map(|m| m.session.as_str());
            let others: Vec<&str> = listing
                .tasks
                .iter()
                .filter(|t| t.open())
                .filter(|t| {
                    t.names.values().any(|n| n == who)
                        || session.is_some_and(|s| t.members.contains_key(s))
                })
                .map(|t| t.id.as_str())
                .filter(|id| Some(*id) != task)
                .collect();
            let named = |text: &str| {
                text.contains(&format!("\"{who}\""))
                    || session.is_some_and(|s| text.contains(&format!("\"{s}\"")))
            };
            if let Some(error) = listing
                .broken
                .iter()
                .find(|(id, _)| {
                    let files = self.store.log(id).unwrap_or_default();
                    files
                        .iter()
                        .any(|file| named(&String::from_utf8_lossy(&file.data)))
                })
                .map(|(_, error)| error)
            {
                return Err(WorkError::Held(error.clone()));
            }
            if !others.is_empty() {
                return Err(WorkError::Held(format!(
                    "{who} holds open tasks: {}; release when the last one closes",
                    others.join(", ")
                )));
            }
        }
        Ok(())
    }
}
