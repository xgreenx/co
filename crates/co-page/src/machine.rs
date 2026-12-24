//! The machine that Docker runs in, as the page shows it beside the disk.

use co_core::{At, MemberName, TaskId};
use co_docker::{Given, Hold, Holder, Power, Stands};
use serde::{Deserialize, Serialize};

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
    /// The member and its task; none for the owner.
    pub by: Option<(MemberName, TaskId)>,
    /// What for.
    pub because: Option<String>,
    /// When it ends.
    pub until: At,
}

impl From<Hold> for ShownHold {
    fn from(hold: Hold) -> ShownHold {
        ShownHold {
            by: match hold.holder {
                Holder::Member { name, task } => Some((name, task)),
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
    /// The texts that a member or a program wrote.
    pub(crate) fn texts(&mut self) -> impl Iterator<Item = &mut String> {
        let reasons = self.holds.iter_mut().filter_map(|hold| hold.because.as_mut());
        reasons.chain(&mut self.refused)
    }
}
