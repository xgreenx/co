//! `note`: a shown note a member sends back to its reader, or ends.

use clap::{Args, Subcommand, ValueEnum};
use co_core::NoteId;
use co_ledger::Signature;
use co_ledger::notes::{self, Ending, Move, Moving, Notes};

use super::ledger::{LedgerError, Office};

/// `co note`'s subcommands.
#[derive(Debug, Subcommand)]
pub enum NoteCommand {
    /// Send a shown note back to its reader, who judges it again; until then nobody is shown it.
    Recheck(NoteRecheck),
    /// End a note for good. A better text is a new note that replaces it.
    End(NoteEnd),
}

/// `co note recheck`.
#[derive(Debug, Args)]
pub struct NoteRecheck {
    /// The note, `N-0001`.
    pub id: NoteId,
    /// What to judge again, in one line.
    #[arg(long)]
    pub because: String,
}

/// `co note end`.
#[derive(Debug, Args)]
pub struct NoteEnd {
    /// The note, `N-0001`.
    pub id: NoteId,
    /// Why it is over.
    #[arg(long)]
    pub why: Over,
    /// What shows it, in one line.
    #[arg(long)]
    pub because: String,
}

/// Why a member ends a note its reader let in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, ValueEnum)]
pub enum Over {
    /// Its source is gone, or a decision says otherwise.
    Overturned,
    /// Its program is live.
    Built,
    /// It is not true.
    Wrong,
    /// It is shown and does not help.
    Unhelpful,
}

impl From<Over> for Ending {
    fn from(why: Over) -> Ending {
        match why {
            Over::Overturned => Ending::Overturned,
            Over::Built => Ending::Built,
            Over::Wrong => Ending::Wrong,
            Over::Unhelpful => Ending::Unhelpful,
        }
    }
}

impl NoteCommand {
    /// Records the move under the store lock, in the caller's name; prints where the note stands.
    pub fn run(self, office: &Office<'_>) -> Result<String, LedgerError> {
        let (id, to, because) = match self {
            NoteCommand::Recheck(NoteRecheck { id, because }) => (id, Move::Waiting, because),
            NoteCommand::End(NoteEnd { id, why, because }) => (id, Move::Ended { why: why.into() }, because),
        };
        office.store.write(|write| {
            let by = office.caller()?;
            let notes = write.read_log(notes::LOG.folder)?.parse::<Notes>()?;
            let (standing, line) = {
                let moving = Moving { to, because: &because };
                notes.move_to(
                    id,
                    moving,
                    Signature {
                        by: &by,
                        at: office.now,
                    },
                    &office.config.approvals,
                )?
            };
            write.add_lines(notes::LOG.folder, &[line], "note moved")?;
            Ok(format!("{id} is {}\n", standing.state))
        })
    }
}
