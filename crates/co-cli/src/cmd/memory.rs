//! `memory`: company memory. A member who finds a memory wrong or out of date flags it, and the flag waits in the
//! queue for the worker that settles it. Knowledge the memory graph lacks waits in the memory queue, whose write run
//! has Claude models turn it into facts. While the curator's intake is live, a member sends a memory, lesson or
//! decision to the curator with what it came from, and each flag goes there too.

pub mod intake;
pub mod propose;
mod reader;

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{ArgGroup, Args, Subcommand};
use co_core::{Learned, NoteId, Refusal, System, TaskId};
use co_memory::Memory as Knowledge;
use co_memory::{
    ClaudeCli, FactFile, FactId, FactStore, FactStoreError, Facts, Flag, FlagQueue, Flagged, MemoryQueue, Model,
    Raised, Reason, Writer,
};
use co_memory::{FactLevel, Origin, OriginKind, SourceRef};
use co_messages::queue::QueueCheck;

use crate::cmd::memory::intake::Intake;
use crate::cmd::memory::propose::Proposal;
use crate::cmd::memory::reader::{Evidence, NoteReader};
use crate::cmd::msg::{BodyFile, Print};
use crate::{Checked, Command, Context};

/// The queue's folder in the work folder.
const FOLDER: &str = "memory";
/// The kinds a member proposes: a memory file reaches the curator through its hook or the sweep, a flag through
/// `co memory flag`.
const PROPOSED: [OriginKind; 3] = [OriginKind::Knowledge, OriginKind::Decision, OriginKind::Lesson];

/// `memory`: company memory.
#[derive(Debug, Subcommand)]
pub enum MemoryArgs {
    /// Propose and flag company memory. Operator commands: flags, queue, write, store, check.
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
    ///
    /// With `--kind`, a memory for the curator instead:
    ///
    /// `--kind knowledge`: a fact others will need.
    ///
    /// `--kind decision`: a decision later work must follow, with `--turn` for where it was taken.
    ///
    /// `--kind lesson`: what a mistake taught you.
    Propose {
        /// What it is: knowledge, decision or lesson.
        #[arg(long)]
        kind: Option<OriginKind>,
        /// How far it holds: task, repo, project or company.
        #[arg(long)]
        level: Option<FactLevel>,
        /// The task it came from, by its id.
        #[arg(long)]
        task: Option<String>,
        /// The turn it came from: a session file and line, or a PR link.
        #[arg(long)]
        turn: Option<String>,
        /// A source it rests on, once each: `F…`, `P-…`, `D-…`, `<task>/lessons.md:<line>` or
        /// `memory:<project folder>/<file>.md`.
        #[arg(long = "source")]
        sources: Vec<SourceRef>,
        /// Its text; - reads standard input.
        #[arg(long, required_unless_present = "memory_files")]
        body_file: Option<BodyFile>,
        /// Keep the note without another look at where its event would have come.
        #[arg(long, conflicts_with_all = ["kind", "level", "turn", "sources"])]
        save: bool,
        /// Instead of one text, each memory file of the projects `[intake]` lists whose text the queue did not last
        /// queue, said when it was last written: the curator's dispatcher runs it before each batch.
        #[arg(long, conflicts_with_all = ["kind", "level", "task", "turn", "sources", "body_file", "save"])]
        memory_files: bool,
    },
    /// Queue files whose knowledge the memory graph lacks, each as one memory: its text after any frontmatter, keys and
    /// passwords masked. A file queued with the same text is left out.
    Queue {
        /// The files.
        #[arg(required = true)]
        files: Vec<PathBuf>,
    },
    /// Write the facts of each queued memory, one memory at a time, until the models have cost the budget.
    Write {
        /// Dollars at list prices after which no memory starts.
        #[arg(long)]
        budget: f64,
        /// The model writing the facts.
        #[arg(long, default_value = "claude-opus-5-6")]
        facts_model: Model,
        /// The model writing each fact's triggers.
        #[arg(long, default_value = "claude-haiku-5-5")]
        triggers_model: Model,
    },
    /// Add the written facts of each memory to the fact store in a folder, each once.
    Store {
        /// The store's folder: graph.jsonl, applies.jsonl and triggers.jsonl.
        #[arg(long)]
        folder: PathBuf,
    },
    /// Load the fact store in a folder, or at a link to one: its facts,
    /// passages and triggers counted, or the file, the line and the error that stop the load.
    Check {
        /// The store's folder, graph.jsonl, applies.jsonl and triggers.jsonl, or a link to it.
        #[arg(long)]
        store: PathBuf,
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
            Action::Propose {
                kind: None,
                memory_files: false,
                ..
            } => QueueCheck::Resolve,
            Action::Read { .. } | Action::Learned { .. } => QueueCheck::Resolve,
            _ => QueueCheck::Read,
        }
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let MemoryArgs::Memory(args) = self;
        let folder = ctx.company.home()?.work().join(FOLDER);
        let queue = FlagQueue::of(&folder);
        let memories = MemoryQueue::of(&folder);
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
                let sent =
                    Intake::live(&ctx.company).and_then(|live| live.map(|intake| intake.flag(&flag)).transpose());
                Intake::said("memory flag", sent);
                let out: &mut dyn Write = ctx.out;
                out.print(format_args!("flagged {item}\n"))?;
            }
            Action::Learned { task, learned } => {
                let store = ctx.company.store(&checked)?;
                ctx.company.acting(store)?.learned(task.as_str(), learned)?;
                let out: &mut dyn Write = ctx.out;
                out.print(format_args!("{task}: learned {learned}\n"))?;
            }
            Action::Propose { memory_files: true, .. } => {
                let intake = Intake::on(&ctx.company)?;
                let by = ctx.company.caller(ctx.company.store(&checked)?)?;
                let sent = intake.memory_files(&by)?;
                let out: &mut dyn Write = ctx.out;
                if sent.is_empty() {
                    out.print(format_args!(
                        "the curator's queue holds every memory file's text already\n"
                    ))?;
                }
                for source in sent {
                    out.print(format_args!("sent {source} to the curator\n"))?;
                }
            }
            Action::Propose {
                kind: Some(kind),
                level,
                task,
                turn,
                sources,
                body_file: Some(body_file),
                ..
            } => {
                if !PROPOSED.contains(&kind) {
                    return Err(Refusal::new(format!(
                        "{kind} is no kind a member proposes: knowledge, decision or lesson"
                    )));
                }
                let intake = Intake::on(&ctx.company)?;
                let text = body_file.read()?;
                if text.trim().is_empty() {
                    return Err(Refusal::new("no text: give the memory on --body-file"));
                }
                let by = ctx.company.caller(ctx.company.store(&checked)?)?;
                let said = intake.now();
                let source = format!("propose:{by}:{said}");
                let mut origin = Origin::of(kind, Some(by), said, sources);
                origin.task = task;
                origin.level = level;
                origin.turn = turn;
                let queued = intake.send(source.clone(), &text, origin)?;
                let out: &mut dyn Write = ctx.out;
                if queued {
                    out.print(format_args!("sent {source} to the curator\n"))?;
                } else {
                    out.print(format_args!(
                        "the curator's queue holds this text of {source} already\n"
                    ))?;
                }
            }
            Action::Propose {
                kind: None,
                task,
                body_file: Some(body_file),
                save,
                ..
            } => {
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
            Action::Propose { .. } => return Err(Refusal::new("give the note on --body-file")),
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
            Action::Queue { files } => {
                let mut queued = 0;
                for file in &files {
                    let text =
                        fs::read_to_string(file).map_err(|e| Refusal::new(format!("{}: {e}", file.display())))?;
                    let memory = Knowledge::of(file.display().to_string(), &text);
                    queued += usize::from(memories.queue(memory, ctx.company.now())?);
                }
                let out: &mut dyn Write = ctx.out;
                out.print(format_args!("queued {queued} of {} files\n", files.len()))?;
            }
            Action::Write {
                budget,
                facts_model,
                triggers_model,
            } => {
                let runner = System::default();
                let claude = ClaudeCli::new(&runner, ctx.company.home()?.claude(), ctx.company.env(), folder.clone());
                let writer = Writer {
                    claude: &claude,
                    facts: facts_model,
                    triggers: triggers_model,
                };
                let ran = memories.write(&writer, budget)?;
                let out: &mut dyn Write = ctx.out;
                out.print(format_args!("{ran}\n"))?;
            }
            Action::Store { folder: place } => {
                let mut store =
                    FactFile::open(&place).map_err(|e| Refusal::new(format!("{}: {e}", place.display())))?;
                let ran = memories.store(&mut store)?;
                let out: &mut dyn Write = ctx.out;
                out.print(format_args!("{ran}\n"))?;
            }
            Action::Check { store } => {
                let refused = |e: FactStoreError| Refusal::new(format!("co memory check: {e}"));
                let folder = FactFile::folder(&store).map_err(refused)?;
                let read = FactFile::open(&folder).map_err(refused)?;
                let out: &mut dyn Write = ctx.out;
                out.print(format_args!(
                    "{}: {} facts, {} passages, {} triggers\n",
                    folder.display(),
                    read.all().len(),
                    read.passages().len(),
                    read.triggers().len()
                ))?;
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}
