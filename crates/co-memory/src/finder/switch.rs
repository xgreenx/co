//! For whom the daemon looks: one small file in its state folder, which it alone writes and each reader opens anew, so a switch
//! holds at once.

use std::{
    collections::BTreeMap,
    fs,
    io,
    path::PathBuf,
    sync::Mutex,
};

use co_core::{
    Home,
    IfThere as _,
    MemberName,
    Replace as _,
    daemon::StoreId,
};
use co_sys::OwnFolder as _;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

/// Its file in the daemon's state folder.
const FILE: &str = "memory-switch.json";

/// For whom the looks are on. Without a file they are off for everybody.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Switches {
    /// Whether for whoever `members` does not name.
    pub all: bool,
    /// Each member for whom it is otherwise, by its session.
    pub members: BTreeMap<String, bool>,
    /// Who turned it last, and when; none where nobody did.
    pub turned: Option<Turned>,
}

/// A turn of the switch.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Turned {
    /// The name of who turned it.
    pub by: MemberName,
    /// When.
    pub at: Timestamp,
}

impl Switches {
    /// Whether the looks are on for `member`.
    pub fn is_on(&self, member: &str) -> bool {
        self.members.get(member).copied().unwrap_or(self.all)
    }

    /// Whether they are on for anybody.
    pub fn is_any(&self) -> bool {
        self.all || self.members.values().any(|on| *on)
    }

    /// Turns `member`, or everybody for none, `on` or off.
    fn turn(&mut self, member: Option<&str>, on: bool) {
        match member {
            None => {
                self.all = on;
                self.members.clear();
            }
            Some(member) if self.all == on => {
                self.members.remove(member);
            }
            Some(member) => {
                self.members.insert(member.to_owned(), on);
            }
        }
    }
}

/// The switch of one store's daemon.
#[derive(Debug)]
pub struct Switch {
    file: PathBuf,
    /// Held while one turn is read and written.
    turn: Mutex<()>,
}

impl Switch {
    /// That of the daemon for the store `id` under `home`.
    pub fn of(home: &Home, id: &StoreId) -> Switch {
        Switch {
            file: home.state_dir(id).join(FILE),
            turn: Mutex::default(),
        }
    }

    /// How it stands now.
    pub fn now(&self) -> io::Result<Switches> {
        match fs::read(&self.file).if_there()? {
            None => Ok(Switches::default()),
            Some(text) => serde_json::from_slice(&text).map_err(io::Error::other),
        }
    }

    /// Whether the looks are on for `member` now. One that does not read is off: a look costs money.
    pub fn is_on(&self, member: &str) -> bool {
        match self.now() {
            Ok(switches) => switches.is_on(member),
            Err(error) => {
                tracing::warn!(%error, file = %self.file.display(), "co memory: the switch does not read, so nothing is looked for");
                false
            }
        }
    }

    /// Turns `member`, or everybody for none, `on` or off, as `turned` says by whom: how it stands then. Turning all begins anew,
    /// also where the file does not read.
    pub fn turn(
        &self,
        member: Option<&str>,
        on: bool,
        turned: Turned,
    ) -> io::Result<Switches> {
        let _turn = self
            .turn
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let mut switches = match member {
            None => Switches::default(),
            Some(_) => self.now()?,
        };
        switches.turn(member, on);
        switches.turned = Some(turned);
        if let Some(folder) = self.file.parent() {
            folder.make_own()?;
        }
        let text = serde_json::to_vec(&switches).map_err(io::Error::other)?;
        self.file.replace_with(&text)?;
        Ok(switches)
    }
}
