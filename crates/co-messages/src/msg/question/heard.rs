//! Who hears the owner's answer to an item that asks no question: the members whom its details name as waiting.

use std::{
    collections::HashSet,
    fmt,
};

use co_core::{
    MemberName,
    OneLine as _,
    Refusal,
    details::Hold,
};
use thiserror::Error;

use super::{
    Questioning,
    Scene,
};
use crate::{
    awaited::NotListed,
    members::Reach,
    question::Whom,
};

/// Who waits for the answer to an item, beside its managers.
#[derive(Default)]
pub(crate) struct Heard {
    /// The members, each once.
    pub(crate) members: Vec<Named>,
    missed: Vec<Unheard>,
    /// The item, where it had left the list by then: nobody can tell whom it named.
    pub(crate) gone: Option<NotListed>,
}

/// A member who waits for an answer.
pub(crate) struct Named {
    /// The session.
    pub(crate) member: String,
    pub(crate) name: String,
}

/// Whom or what an item names, and why the answer did not go there.
pub(crate) struct Unheard {
    whom: String,
    why: Missed,
}

impl Unheard {
    /// The member of this name, who is off.
    pub(crate) fn off(name: String) -> Unheard {
        Unheard {
            whom: name,
            why: Missed::Off,
        }
    }
}

impl fmt::Display for Unheard {
    /// The line a manager reads of it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Unheard { whom, why } = self;
        write!(
            f,
            "\nFrom co: this answer did not go to {}: {why}.",
            whom.one_line()
        )
    }
}

/// Why the answer reaches nobody for what an item names.
#[derive(Debug, Error)]
enum Missed {
    #[error("nobody has that name now")]
    Gone,
    #[error("no message goes to a member who is off")]
    Off,
    #[error("its task is closed")]
    Closed,
    #[error("the row has no owner now")]
    Unowned,
    #[error("its task did not read")]
    Unread,
}

impl fmt::Display for Heard {
    /// What the managers read of it; nothing where the item names nobody but them.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if !self.members.is_empty() {
            let names: Vec<&str> = self
                .members
                .iter()
                .map(|named| named.name.as_str())
                .collect();
            write!(
                f,
                "\nFrom co: this answer went to {} too.",
                names.join(", ")
            )?;
        }
        if let Some(NotListed(n)) = self.gone {
            write!(
                f,
                "\nFrom co: item {n} left the list before this answer went, so it went to nobody who waited for it."
            )?;
        }
        self.missed.iter().try_for_each(|unheard| unheard.fmt(f))
    }
}

impl Questioning {
    /// Who waits for the answer to item `n`, as its details stand now or since they joined it, `managers` left out, who read every answer.
    pub(crate) fn heard(&self, n: u32, managers: &[String]) -> Result<Heard, Refusal> {
        let named = self.sending.room.read(|mailroom| {
            let item = mailroom.awaited_item(n).ok_or(NotListed(n))?;
            let holds = item
                .details
                .iter()
                .flat_map(|details| details.holds.clone());
            let joined = mailroom.joined(n).map(str::to_owned);
            Ok::<(Vec<Hold>, Vec<String>), NotListed>((holds.collect(), joined.collect()))
        });
        let reach = self.sending.staff.reach()?;
        let mut heard = Heard::default();
        let mut met = HashSet::new();
        let (holds, joined) = named.unwrap_or_else(|gone| {
            heard.gone = Some(gone);
            Default::default()
        });
        let limits = &self.sending.settings.now().limits;
        let mut hears = |heard: &mut Heard, members: Vec<String>| {
            for member in members {
                if managers.contains(&member) || !met.insert(member.clone()) {
                    continue;
                }
                let name = reach.directory.label(&member).to_owned();
                match limits.off(&name) {
                    Some(_) => heard.missed.push(Unheard::off(name)),
                    None => heard.members.push(Named { member, name }),
                }
            }
        };
        for hold in holds {
            let found = match &hold {
                Hold::Wait(_) => continue,
                Hold::Member(name) => reach.named(name),
                Hold::Row { task, .. } => match self.scene(task) {
                    Ok(scene) => scene.waiting(&hold),
                    Err(error) => {
                        tracing::warn!(%task, %error, "an answer of the owner's goes to no owner of a row of a task");
                        Err(Missed::Unread)
                    }
                },
            };
            match found {
                Ok(members) => hears(&mut heard, members),
                Err(why) => heard.missed.push(Unheard {
                    whom: hold.to_string(),
                    why,
                }),
            }
        }
        let joined = joined
            .iter()
            .map(|member| reach.directory.heir(member).to_owned());
        hears(&mut heard, joined.collect());
        Ok(heard)
    }
}

impl Reach {
    fn named(&self, name: &MemberName) -> Result<Vec<String>, Missed> {
        self.directory
            .resolve(name.as_str())
            .map_err(|_refusal| Missed::Gone)
    }
}

impl Scene {
    /// Who owns the row `hold` of this task.
    fn waiting(&self, hold: &Hold) -> Result<Vec<String>, Missed> {
        if !self.task.open() {
            return Err(Missed::Closed);
        }
        let row = self
            .task
            .id
            .parse()
            .ok()
            .and_then(|task| Whom::held(hold, &task)?.ok());
        let owners = row.map(|row| self.members(&row)).unwrap_or_default();
        match owners.is_empty() {
            true => Err(Missed::Unowned),
            false => Ok(owners),
        }
    }
}
