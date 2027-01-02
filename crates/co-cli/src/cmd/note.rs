//! `note`: a shown note a member sends back to its reader, ends, or gives the moment that brings it.

use clap::{
    Args,
    Subcommand,
    ValueEnum,
};
use co_core::{
    NoteId,
    Refusal,
};
use co_ledger::{
    Signature,
    notes::{
        Ending,
        Event,
        Move,
        Moving,
        Notes,
        Topic,
    },
};

use super::{
    ledger::Pen,
    memory::propose::{
        Answers,
        Back,
        Told,
    },
    msg::BodyFile,
};

/// `co note`'s subcommands.
#[derive(Debug, Subcommand)]
pub enum NoteCommand {
    /// Send a shown note back to its reader, who judges it again; until then nobody is shown it.
    Recheck(NoteRecheck),
    /// End a note for good. A better text is a new note that replaces it.
    End(NoteEnd),
    /// Give a note the event that brings it; without a note, list those that neither an event brings nor their writer said when they matter.
    Moment(NoteMomentArgs),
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

/// `co note moment`.
#[derive(Debug, Args)]
pub struct NoteMomentArgs {
    /// The note, `N-0001`.
    #[arg(requires = "body_file")]
    pub id: Option<NoteId>,
    /// The lines `on`, `has`, `or`, `lacks` and `command` as `co memory propose` takes them; - reads standard input.
    #[arg(long, requires = "id")]
    pub body_file: Option<BodyFile>,
    /// Keep the event; where it would have come is shown all the same.
    #[arg(long, requires = "id")]
    pub save: bool,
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
    /// Records the move under the store lock, in the caller's name; prints where the note stands. `told` tells where an
    /// event would have come in the last days.
    pub fn run(
        self,
        office: &Pen<'_>,
        told: impl FnOnce(&Event) -> Result<Told, Refusal>,
    ) -> Result<String, Refusal> {
        let (id, to, because) = match self {
            NoteCommand::Recheck(NoteRecheck { id, because }) => {
                (id, Move::Waiting, because)
            }
            NoteCommand::End(NoteEnd { id, why, because }) => {
                (id, Move::Ended { why: why.into() }, because)
            }
            NoteCommand::Moment(moment) => return moment.run(office, told),
        };
        office.store.write(|write| {
            let by = office.caller()?;
            let notes = Notes::of(write)?;
            let (standing, line) = {
                let moving = Moving {
                    to: to.clone(),
                    because: &because,
                };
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
            write.add_rows(&[line], "note moved")?;
            Ok(format!("{id} is {}\n", standing.state))
        })
    }
}

impl NoteMomentArgs {
    /// Shows where the event would have come each time, and records it with `--save`.
    fn run(
        self,
        office: &Pen<'_>,
        told: impl FnOnce(&Event) -> Result<Told, Refusal>,
    ) -> Result<String, Refusal> {
        let (Some(id), Some(body)) = (self.id, self.body_file) else {
            let notes = Notes::of(office.store)?;
            let bare = notes.live().filter(|standing| {
                standing.event().is_none() && !standing.topics().any(Topic::is_when)
            });
            return Ok(bare
                .map(|standing| {
                    format!("{} {}\n", standing.note.id, standing.note.form.text)
                })
                .collect());
        };
        let event = Answers::from(body.read()?.as_str()).event();
        let event = event.map_err(|wrong| Refusal::from(Back::from(wrong)))?;
        Notes::of(office.store)?.note(id)?;
        let places = told(&event)?;
        if !self.save {
            return Ok(format!(
                "{places}Did these need {id}? Then send it again with --save. If not, name in `has` what somebody does \
                 there, or in `lacks` what tells these apart.\n"
            ));
        }
        office.store.write(|write| {
            let by = office.caller()?;
            let signature = Signature {
                by: &by,
                at: office.now,
            };
            let what = event.on.what();
            let (_, line) = Notes::of(write)?.give_moment(
                id,
                event.clone(),
                signature,
                &office.config.approvals,
            )?;
            write.add_rows(&[line], "note moment")?;
            Ok(format!("{places}{id} comes by itself at its {what}\n"))
        })
    }
}
