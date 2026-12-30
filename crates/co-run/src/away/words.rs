//! What the two sides of a run say to each other: this machine, and the program on the other one, which is built from the same
//! commit. The [`Order`] goes over first, as one line. The files go as `<tree> <size>` and a pack, once the other side said what
//! it holds. The input stays open while the run is wanted. The exit code is the run's [`Fate`].

use co_core::Repo;
use serde::{
    Deserialize,
    Serialize,
};

/// Said each minute while another run has the folder.
pub(crate) const WAITS_ONE: &str = "waits 1";
/// Before the tree whose files are there already.
pub(crate) const HOLDS: &str = "holds ";
/// In the place of that tree where there is none.
pub(crate) const NOTHING: &str = "nothing";
/// Before the milliseconds that the folder and its files took.
pub(crate) const TOOK: &str = "took ";
/// The last line before the command's own.
pub(crate) const BEGINS: &str = "begins";
/// Before the reason of an order that never runs there.
pub(crate) const REFUSES: &str = "refused: ";
/// The only line of a machine that has no program of this commit.
pub(crate) const LACKS: &str = "lacks the program";

/// What is asked for: a command on files of a repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Order {
    pub(crate) repo: Repo,
    /// Whose folder it runs in.
    pub(crate) branch: String,
    pub(crate) command: Vec<String>,
}

/// What became of a run, as an exit code tells it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fate {
    /// The command ended with this code.
    Ended(u8),
    /// Its time was over.
    OverTime,
    /// It met its memory limit.
    OverMemory,
    /// It has no end of its own: ssh's code for a connection that broke.
    Lost,
}

impl From<Fate> for u8 {
    fn from(fate: Fate) -> u8 {
        match fate {
            Fate::OverTime => 252,
            Fate::OverMemory => 253,
            Fate::Lost => 255,
            // A command's own code never says one of the others.
            Fate::Ended(252 | 253 | 255) => 254,
            Fate::Ended(code) => code,
        }
    }
}

impl From<u8> for Fate {
    fn from(code: u8) -> Fate {
        match code {
            252 => Fate::OverTime,
            253 => Fate::OverMemory,
            255 => Fate::Lost,
            code => Fate::Ended(code),
        }
    }
}
