//! The machine that Docker runs in, as the page shows it beside the disk.

use co_core::{
    At,
    MemberName,
    TaskId,
};
use co_docker::{
    Given,
    Hold,
    Holder,
    Power,
    Stands,
};
use co_shown::PageScreen;
use serde::{
    Deserialize,
    Serialize,
};

/// How the machine stands.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownMachine {
    /// Whether it runs.
    pub power: Power,
    /// Since when it is on; none while it is off.
    pub on_since: Option<At>,
    /// Who holds it.
    pub holds: Vec<ShownHold>,
    /// When it goes off unless somebody holds it before; none while it is held or off.
    pub off_at: Option<At>,
    /// Why the owner's last wish came to nothing.
    pub refused: Option<String>,
    /// Its processor cores.
    pub cores: u32,
    /// Its memory, in GiB.
    pub memory_gib: u32,
    /// How long one hold lasts, in whole minutes.
    pub minutes: i64,
}

/// Who holds the machine, and until when.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownHold {
    /// The member; none for the owner.
    pub by: Option<ShownHolder>,
    /// What for.
    pub because: Option<String>,
    /// When it ends.
    pub until: At,
}

/// The member that holds the machine, each part of it none where the page never shows what it names.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownHolder {
    /// The member.
    pub name: Option<MemberName>,
    /// The task it holds the machine for.
    pub task: Option<TaskId>,
}

impl From<Hold> for ShownHold {
    fn from(hold: Hold) -> ShownHold {
        ShownHold {
            by: match hold.holder {
                Holder::Member { name, task } => Some(ShownHolder {
                    name: Some(name),
                    task: Some(task),
                }),
                Holder::Owner => None,
            },
            because: hold.because.map(String::from),
            until: hold.until.into(),
        }
    }
}

impl From<Stands> for ShownMachine {
    fn from(stands: Stands) -> ShownMachine {
        let Given {
            cores,
            memory_gib,
            longest,
            ..
        } = stands.given;
        ShownMachine {
            power: stands.power,
            on_since: stands.on_since.map(At::from),
            holds: stands.holds.into_iter().map(ShownHold::from).collect(),
            off_at: stands.off_at.map(At::from),
            refused: stands.refused,
            cores,
            memory_gib,
            minutes: longest.as_mins(),
        }
    }
}

impl ShownMachine {
    /// Itself without each holder's name and task that `screen` keeps from the page.
    pub(crate) fn screened(mut self, screen: &PageScreen) -> ShownMachine {
        for holder in self.holds.iter_mut().filter_map(|hold| hold.by.as_mut()) {
            holder
                .name
                .take_if(|name| screen.names([name.as_str()], &[]));
            holder
                .task
                .take_if(|task| screen.names([task.as_str()], &[]));
        }
        self
    }

    /// The texts that a member or a program wrote.
    pub(crate) fn texts(&mut self) -> impl Iterator<Item = &mut String> {
        let reasons = self
            .holds
            .iter_mut()
            .filter_map(|hold| hold.because.as_mut());
        reasons.chain(&mut self.refused)
    }
}
