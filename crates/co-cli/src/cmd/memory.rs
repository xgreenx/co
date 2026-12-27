//! `memory`: the notes members write for each other.

pub mod propose;
mod reader;

use std::{
    io::Write,
    process::ExitCode,
};

use clap::{
    Args,
    Subcommand,
};
use co_core::{
    Learned,
    NoteId,
    Refusal,
    TaskId,
};
use co_messages::queue::QueueCheck;

use crate::{
    Checked,
    Command,
    Context,
    cmd::{
        memory::{
            propose::Proposal,
            reader::{
                Evidence,
                NoteReader,
            },
        },
        msg::{
            BodyFile,
            Print,
        },
    },
};

/// The folder of the memory commands' logs, in the work folder.
const FOLDER: &str = "memory";

/// `memory`: company memory.
#[derive(Debug, Subcommand)]
pub enum MemoryArgs {
    /// The notes members write for each other.
    Memory(MemoryCommand),
}

/// What `memory` does.
#[derive(Debug, Args)]
pub struct MemoryCommand {
    #[command(subcommand)]
    command: Action,
}

/// What `memory` does.
#[derive(Debug, Subcommand)]
enum Action {
    /// Have a waiting note read against today's code and the owner's decisions: it goes live, or out with the reason.
    Read {
        /// The note, `N-0001`.
        note: NoteId,
    },
    /// Say what you learned on a task: a note you wrote, by its id, or `nothing`.
    Learned {
        /// The task.
        task: TaskId,
        /// The note, `N-0001`, or `nothing`.
        learned: Learned,
    },
    /// Serve the note reader's look-ups on standard input and output, as its session's tool server.
    #[command(hide = true)]
    Look,
    /// Keep what you learned: a note other members see when they need it. Send the note
    /// alone, two sentences, and co asks
    /// what goes with it; send it with the answers, and co checks each line they name.
    Propose {
        /// The task it came from, by its id.
        #[arg(long)]
        task: Option<String>,
        /// Its text; - reads standard input.
        #[arg(long)]
        body_file: BodyFile,
        /// Keep the note; where its event would have come is shown all the same.
        #[arg(long)]
        save: bool,
    },
}

impl Command for MemoryArgs {
    /// Reading a note moves it in the store and `learned` clears an open item, so none holds either back; the rest
    /// writes nothing there.
    fn queue(&self) -> QueueCheck {
        let MemoryArgs::Memory(args) = self;
        match args.command {
            Action::Propose { .. } | Action::Read { .. } | Action::Learned { .. } => {
                QueueCheck::Resolve
            }
            Action::Look => QueueCheck::Read,
        }
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let MemoryArgs::Memory(args) = self;
        let folder = ctx.company.home()?.work().join(FOLDER);
        match args.command {
            Action::Learned { task, learned } => {
                let store = ctx.company.store(&checked)?;
                ctx.company.acting(store)?.learned(task.as_str(), learned)?;
                let out: &mut dyn Write = ctx.out;
                out.print(format_args!("{task}: learned {learned}\n"))?;
            }
            Action::Propose {
                task,
                body_file,
                save,
            } => {
                let body = body_file.read()?;
                let proposal = Proposal {
                    body: &body,
                    task,
                    save,
                };
                let said =
                    proposal.of(&ctx.company, ctx.company.store(&checked)?, &folder)?;
                let out: &mut dyn Write = ctx.out;
                out.print(said)?;
            }
            Action::Look => NoteReader::of(&ctx.company)?.serve()?,
            Action::Read { note } => {
                let store = ctx.company.store(&checked)?;
                let evidence = Evidence::of(&ctx.company, store, note)?;
                NoteReader::of(&ctx.company)?.settle(store, note, evidence, ctx.out)?;
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}
