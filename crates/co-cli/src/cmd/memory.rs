//! `memory`: the notes members write for each other, and the switch of the looks for what fits a member's step.

mod compared;
mod decided;
mod fit;
mod learned;
pub mod own;
pub mod propose;
mod reader;

use std::{
    io::{
        self,
        Write,
    },
    process::ExitCode,
    sync::Arc,
};

use clap::{
    Args,
    Subcommand,
};
use co_core::{
    NoteId,
    OneLine as _,
    Refusal,
    daemon::ask,
};
use co_ledger::decisions::KeptLedger;
use co_memory::{
    MemoryToml,
    described::{
        By,
        Candidate,
        Measure,
    },
    finder::{
        SwitchAsk,
        SwitchRoute,
        Switched,
    },
};
use co_messages::queue::QueueCheck;
use co_store::roster::Directory;

use crate::{
    Checked,
    Command,
    Context,
    cmd::{
        daemon::described::{
            Asked,
            Memories,
            Nearby,
            Nearest,
            Vectors,
        },
        memory::{
            learned::LearnedOn,
            propose::{
                OwnLetters,
                Proposal,
            },
            reader::{
                Evidence,
                NoteReader,
            },
        },
        msg::{
            ANSWER,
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
    /// The notes members write for each other, and for whom the daemon looks for what fits a step.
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
    /// Say what you learned on a task: a note you wrote, by its id, or `nothing`. Of one of its rows a sentence does too: co then asks
    /// what makes a note of it.
    Learned {
        /// The task, or one of its rows, such as T-0001/Menu.
        of: LearnedOn,
        /// The note, `N-0001`, or `nothing`; of a row also the number of a draft that its end showed you, or what cost you time or
        /// surprised you there, in one sentence.
        #[arg(required_unless_present = "body_file", conflicts_with = "body_file")]
        learned: Option<String>,
        /// The same from a file; - reads standard input, where no shell runs what the sentence has in backticks.
        #[arg(long)]
        body_file: Option<BodyFile>,
    },
    /// Have the daemon look, beside the work, for the memories that fit each step, and hand them over at a later one: for all, or for
    /// one member. Who reviews a change gets none before its first look, and then what bears on the review as it is handed in. It
    /// holds at once, in the sessions that run too. A manager's or a team lead's to turn on.
    On {
        /// The member, by its name; all without it.
        member: Option<String>,
    },
    /// End that at once, for all or for one member. What was found and not handed over yet goes
    /// at the member's next step. Every member may.
    Off {
        /// The member, by its name; all without it, those turned on by name too.
        member: Option<String>,
    },
    /// Print the texts of the memory that are nearest to some words, by when each matters and by its own words: decisions, notes, the
    /// company's own texts and skills that you may read.
    Near {
        /// What somebody does or is about to do, in a sentence.
        words: String,
        /// Only what this member may read too, by its name.
        #[arg(long = "for")]
        member: Option<String>,
        /// The most texts.
        #[arg(long, default_value_t = 10)]
        most: usize,
        /// Which of a text's passages count: situation, what a model says of when it matters; moment, what its writer says of that;
        /// words, its own. It may stand several times; all count without it.
        #[arg(long)]
        by: Vec<By>,
        /// Hold the words themselves against the passages too, beside their meaning: for a command, a path or an id.
        #[arg(long)]
        words_too: bool,
    },
    /// Find what of the memory bears on a step: reads one on standard input with the texts that its member may read, as the daemon
    /// writes them, and prints the ids with what each part of the look did.
    #[command(hide = true)]
    Fit,
    /// Make the vectors of the passages on standard input, a JSON list, for `near`: the daemon starts it.
    #[command(hide = true)]
    Encode,
    /// Serve the note reader's look-ups on standard input and output, as its session's tool server.
    #[command(hide = true)]
    Look,
    /// Keep what you learned: a note other members see when they need it. Send the note alone, two sentences, and co asks three
    /// things; send it with the answers, and co checks each place they name and keeps it.
    ///
    /// A note needs no event. Who knows the exact one names it in lines of its own, and the note then comes at that act: `on` is
    /// `answer` for what a command answered, `written` or `created` for a file, `call` for a command; `has` is words that stand
    /// there, one line each, and all must; `or` gives another form of the line above it; `lacks` is what must not stand there;
    /// `command` is words of the answered command; `seen` is the line from your own session where it happened, or `can't show
    /// it: …`. The first call then shows where it would have come, and `--save` keeps the note.
    ///
    /// Two more lines where they fit: `touches: replaces N-…` or `extends N-…`, and `program: <command>: <what it would do>` where
    /// a program could take the note's place.
    Propose {
        /// The task it came from, by its id.
        #[arg(long)]
        task: Option<String>,
        /// Its text; - reads standard input.
        #[arg(long)]
        body_file: BodyFile,
        /// Keep a note whose event you named; where that would have come is shown all the same.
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
            Action::Look
            | Action::Fit
            | Action::On { .. }
            | Action::Off { .. }
            | Action::Near { .. }
            | Action::Encode => QueueCheck::Read,
        }
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let MemoryArgs::Memory(args) = self;
        // A call on a copy of the store is none of the company's.
        let folder = match ctx.company.copy_folder() {
            Some(_) => ctx.company.state_dir()?,
            None => ctx.company.home()?.work(),
        };
        let folder = folder.join(FOLDER);
        match args.command {
            Action::Learned {
                of,
                learned,
                body_file,
            } => {
                let learned = match body_file {
                    Some(file) => file.read()?,
                    None => learned.unwrap_or_default(),
                };
                let store = ctx.company.store(&checked)?;
                let said = of.says(&learned, &ctx.company, store, &folder)?;
                let out: &mut dyn Write = ctx.out;
                out.print(said)?;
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
            Action::On { member } => ctx.turns_looks(true, member)?,
            Action::Off { member } => ctx.turns_looks(false, member)?,
            Action::Near {
                words,
                member,
                most,
                by,
                words_too,
            } => {
                let asked = Asked {
                    words,
                    most,
                    by: match by.is_empty() {
                        true => vec![By::Situation, By::Moment, By::Words],
                        false => by,
                    },
                    measure: match words_too {
                        true => Measure::WordsToo,
                        false => Measure::Meaning,
                    },
                };
                ctx.near(&asked, member.as_deref())?;
            }
            Action::Encode => {
                let passages: Vec<String> = serde_json::from_reader(io::stdin().lock())
                    .map_err(|error| {
                    Refusal::new(format!("the passages: {error}"))
                })?;
                let (build, home) = (ctx.company.build(), ctx.company.home()?);
                Vectors::of(build, home, &ctx.company.state_dir()?)?.keep(&passages)?;
            }
            Action::Fit => ctx.fits()?,
            Action::Look => NoteReader::of(&ctx.company)?.serve()?,
            Action::Read { note } => {
                let store = ctx.company.store(&checked)?;
                let letters = OwnLetters(ctx.company.daemon()?);
                let evidence = Evidence::of(&ctx.company, store, note, &letters)?;
                let settled =
                    NoteReader::of(&ctx.company)?.settle(store, note, evidence, ctx.out);
                if settled.map_err(|unsettled| unsettled.why)?.is_live {
                    ctx.company.note_tasks(store, ctx.out);
                }
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}

impl Context<'_> {
    /// Prints the texts nearest to what is `asked` that the caller may read, and `member` too where it names one: of each what it is,
    /// what of it is near, and its words.
    fn near(&mut self, asked: &Asked, member: Option<&str>) -> Result<(), Refusal> {
        let company = &self.company;
        let build = company.build();
        if !MemoryToml::describes(build)? {
            return Err(Refusal::new(
                "no text is described here: `describes` in build/memory.toml is off",
            ));
        }
        let store = company.reader()?;
        let directory = Directory::load(store)?;
        let session = company.session()?;
        let caller = directory.member(session).unwrap_or(&session.id);
        let mut readers = vec![caller.to_owned()];
        if let Some(name) = member {
            match &directory.resolve(name)?[..] {
                [one] => readers.push(one.clone()),
                _ => {
                    return Err(Refusal::new(format!(
                        "{name} names several members: name one"
                    )));
                }
            }
        }
        let nearby = Nearby {
            memories: Memories {
                store: Arc::clone(store),
                ledger: Arc::new(KeptLedger::of(Arc::clone(store))),
                build: build.clone(),
                home: company.home()?.clone(),
            },
            state: company.state_dir()?,
        };
        let Nearest { texts, of, lacking } = nearby.to(asked, company.now(), &readers)?;
        let out: &mut dyn Write = self.out;
        for Candidate {
            text,
            by,
            passage,
            score,
        } in texts
        {
            let near = match by {
                By::Situation => format!("when: {}", passage.one_line()),
                By::Moment => format!("its writer's moment: {}", passage.one_line()),
                By::Words => "its own words".to_owned(),
            };
            out.print(format_args!(
                "{score:.3} {} ({}; for {}; {})\n  {near}\n  {}\n",
                text.id,
                text.kind,
                text.reach,
                text.until,
                text.words.trim().replace('\n', "\n  ")
            ))?;
        }
        out.print(format_args!("of {of} texts, {lacking} not described yet\n"))
    }

    /// Has the daemon turn the looks `on` or off for `member`, or for all, and prints for whom they are on then.
    fn turns_looks(&mut self, on: bool, member: Option<String>) -> Result<(), Refusal> {
        let asked = SwitchAsk { on, member };
        let Switched {
            all,
            apart,
            has_finder,
        } = ask::<SwitchRoute>(self.company.daemon()?, &asked, ANSWER)?;
        let names: Vec<String> = apart.into_keys().collect();
        let names = names.join(", ");
        let whom = match (all, names.is_empty()) {
            (false, true) => "off for everybody".to_owned(),
            (true, true) => "on for everybody".to_owned(),
            (false, false) => format!("on for {names} alone"),
            (true, false) => format!("on for everybody but {names}"),
        };
        let lacks = match has_finder {
            true => "",
            false => {
                "No way to find one is on in `[looks]` of build/memory.toml, so nothing is looked for yet.\n"
            }
        };
        let out: &mut dyn Write = self.out;
        out.print(format_args!("the looks for memories are {whom}\n{lacks}"))
    }
}
