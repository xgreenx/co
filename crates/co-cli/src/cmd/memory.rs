//! `memory`: company memory: the notes members write for each other, and the flags on a memory a member finds wrong or
//! out of date, each waiting in the queue for the worker that settles it.

pub mod propose;
mod reader;

use std::io::Write;
use std::process::ExitCode;

use clap::{ArgGroup, Args, Subcommand};
use co_core::{Learned, NoteId, Refusal, TaskId};
use co_memory::{FactId, Flag, FlagQueue, Flagged, Raised, Reason};
use co_messages::queue::QueueCheck;

use crate::cmd::memory::propose::Proposal;
use crate::cmd::memory::reader::{Evidence, NoteReader};
use crate::cmd::msg::{BodyFile, Print};
use crate::{Checked, Command, Context};

/// The queue's folder in the work folder.
const FOLDER: &str = "memory";

/// `memory`: company memory.
#[derive(Debug, Subcommand)]
pub enum MemoryArgs {
    /// Propose and flag company memory. Operator command: flags.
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
    /// Flag a wrong or stale memory by id or words. The pipeline fixes or retires it.
    Flag {
        /// The memory.
        #[command(flatten)]
        memory: Memory,
        /// Why it is wrong or out of date, in one line.
        #[arg(long)]
        reason: Reason,
    },
    /// The memories with an open flag, each with its open flags, in the order each was first flagged.
    Flags,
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
        /// Keep the note without another look at where its event would have come.
        #[arg(long)]
        save: bool,
    },
}

/// The memory a flag names: exactly one of a fact's id and a memory's words.
#[derive(Debug, Args)]
#[command(group(ArgGroup::new("memory").required(true).args(["fact", "text"])))]
struct Memory {
    /// The fact's id, `F148`.
    fact: Option<FactId>,
    /// The memory's words, for a memory read anywhere else.
    #[arg(long)]
    text: Option<String>,
}

impl Memory {
    /// The memory as the queue names it.
    fn flagged(self) -> Result<Flagged, Refusal> {
        match (self.fact, self.text) {
            (Some(id), None) => Ok(Flagged::Fact(id)),
            (None, Some(words)) if !words.trim().is_empty() => Ok(Flagged::Text(words)),
            (None, Some(_)) => Err(Refusal::new("--text names the memory by its words: give them")),
            _ => Err(Refusal::new("name the memory by its fact id or by --text")),
        }
    }
}

impl Command for MemoryArgs {
    /// Reading a note moves it in the store and `learned` clears an open item, so none holds either back; the rest
    /// writes nothing there.
    fn queue(&self) -> QueueCheck {
        let MemoryArgs::Memory(args) = self;
        match args.command {
            Action::Propose { .. } | Action::Read { .. } | Action::Learned { .. } => QueueCheck::Resolve,
            _ => QueueCheck::Read,
        }
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let MemoryArgs::Memory(args) = self;
        let folder = ctx.company.home()?.work().join(FOLDER);
        let queue = FlagQueue::of(&folder);
        match args.command {
            Action::Flag { memory, reason } => {
                let flag = Flag {
                    memory: memory.flagged()?,
                    raised: Raised {
                        by: ctx.company.caller(ctx.company.store(&checked)?)?,
                        at: ctx.company.now(),
                        reason,
                    },
                };
                let item = queue.flag(&flag)?;
                let out: &mut dyn Write = ctx.out;
                out.print(format_args!("flagged {item}\n"))?;
            }
            Action::Learned { task, learned } => {
                let store = ctx.company.store(&checked)?;
                ctx.company.acting(store)?.learned(task.as_str(), learned)?;
                let out: &mut dyn Write = ctx.out;
                out.print(format_args!("{task}: learned {learned}\n"))?;
            }
            Action::Propose { task, body_file, save } => {
                let body = body_file.read()?;
                let proposal = Proposal {
                    body: &body,
                    task,
                    save,
                };
                let said = proposal.of(&ctx.company, ctx.company.store(&checked)?, &folder)?;
                let out: &mut dyn Write = ctx.out;
                out.print(said)?;
            }
            Action::Look => NoteReader::of(&ctx.company)?.serve()?,
            Action::Read { note } => {
                let store = ctx.company.store(&checked)?;
                let evidence = Evidence::of(&ctx.company, store, note)?;
                NoteReader::of(&ctx.company)?.settle(store, note, evidence, ctx.out)?;
            }
            Action::Flags => {
                let items = queue.items()?;
                let out: &mut dyn Write = ctx.out;
                if items.is_empty() {
                    out.print(format_args!("no memory is flagged\n"))?;
                }
                for item in items {
                    out.print(format_args!("{item}\n"))?;
                }
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}
