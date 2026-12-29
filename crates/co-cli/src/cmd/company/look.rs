//! `co look`: the last look at a row whose work is merged.

use std::process::ExitCode;

use clap::{
    Args,
    Subcommand,
};
use co_core::{
    Found,
    Refusal,
    SeenOnce,
    TaskId,
};
use co_messages::{
    envelope::Kind,
    queue::QueueCheck,
};
use co_review::{
    last_look::{
        BuiltBeside,
        OpenLooks,
        Rest,
        Saw,
        SeenPart,
        Settled,
    },
    look::OneLine,
};
use co_store::order::Subtask;
use jiff::Timestamp;

use super::Post;
use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::msg::Print,
};

/// Look whether a row whose work is merged works live, for a member who never took it. It works: the row is over. It does
/// not: anybody of its role may take it, before all others. With nothing after it: each open look, the oldest first, with
/// who has it and what it waits for.
#[derive(Debug, Args)]
pub struct LookArgs {
    #[command(subcommand)]
    what: Option<What>,
}

/// What is said of a look.
#[derive(Debug, Subcommand)]
enum What {
    /// Take the look at a row: it is yours until you say what you saw.
    Take(LookedRow),
    /// It works, by what you saw of each part of the row; one that you say nothing of goes to the row's team lead. Refused
    /// while a request of the row is open.
    Works(Working),
    /// It does not work: the row is free again, with what you saw for whoever takes it.
    Fails(Saying),
    /// More is to come in a row that you built: nobody looks at what is merged before the next merge.
    Later(Saying),
    /// The merged requests of a row that you built hold others too, which wait for it: those end with them, and nobody begins
    /// them.
    Built(Beside),
    /// What there is to see has not happened yet, or not all of it: you are free of the look, and somebody at rest gets it
    /// once it can be seen, after a day where that is an event.
    Waits(Waiting),
    /// Look once more at a done row with merged requests, whatever its last look came to: somebody at rest gets the look.
    Again(LookedRow),
}

/// The row a look is at.
#[derive(Debug, Args)]
struct LookedRow {
    /// The task.
    id: TaskId,
    /// The row's short name, the first word of its first cell.
    row: String,
}

/// A row and what is said of it.
#[derive(Debug, Args)]
struct Saying {
    #[command(flatten)]
    at: LookedRow,
    /// In one line: what you ran or looked at, where, and what it showed; with `later`, what comes.
    said: String,
}

/// A row and the others that its requests built too.
#[derive(Debug, Args)]
struct Beside {
    #[command(flatten)]
    at: LookedRow,
    /// Each that is built whole, by its task: T-0001/Menu
    #[arg(required = true)]
    built: Vec<Subtask>,
}

/// What was seen of a row that works.
#[derive(Debug, Args)]
struct Working {
    #[command(flatten)]
    saying: Saying,
    /// What parts of the row showed, by the numbers that `co look take` prints: `1,3-5=<what>`. May be given again.
    #[arg(long = "seen", value_name = "PARTS=WHAT")]
    parts: Vec<SeenPart>,
}

/// What a look waits for, and when that can be seen.
#[derive(Debug, Args)]
struct Waiting {
    #[command(flatten)]
    looked: LookedRow,
    /// In one line: what has to happen first.
    said: OneLine,
    /// When it can be seen, within a week: `2026-12-26T20:00Z`.
    #[arg(long, value_name = "TIME", conflicts_with = "event")]
    at: Option<Timestamp>,
    /// What has to happen first, where nobody knows the hour.
    #[arg(long, value_name = "WHAT")]
    event: Option<OneLine>,
    /// What other parts of the row showed already, by the numbers that `co look take` prints: `1,3-5=<what>`. The look goes
    /// on about the rest alone. May be given again.
    #[arg(long = "seen", value_name = "PARTS=WHAT")]
    parts: Vec<SeenPart>,
}

impl Waiting {
    /// When it can be seen; refused with the command where nothing says so.
    fn seen(&self) -> Result<SeenOnce, Refusal> {
        match (self.at, &self.event) {
            (Some(at), _) => Ok(SeenOnce::At(at.into())),
            (None, Some(event)) => Ok(SeenOnce::Event(event.as_ref().to_owned())),
            (None, None) => {
                let LookedRow { id, row } = &self.looked;
                Err(Refusal::new(format!(
                    "say when it can be seen: `co look waits {id} {row} \"<for what>\" --at <time>`, or `--event \"<what \
                     has to happen>\"` where nobody knows the hour."
                )))
            }
        }
    }
}

impl What {
    fn at(&self) -> &LookedRow {
        match self {
            What::Take(at) | What::Again(at) => at,
            What::Works(working) => &working.saying.at,
            What::Fails(saying) | What::Later(saying) => &saying.at,
            What::Built(beside) => &beside.at,
            What::Waits(waiting) => &waiting.looked,
        }
    }
}

impl Command for LookArgs {
    fn queue(&self) -> QueueCheck {
        match self.what {
            Some(_) => QueueCheck::Forward,
            None => QueueCheck::Read,
        }
    }

    fn about(&self) -> Option<About> {
        let at = self.what.as_ref()?.at();
        Some(About::default().rows([&at.row]).within(&at.id))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let Some(what) = self.what else {
            let closed = place.build.closed_tasks();
            let closed = closed.map_err(|e| Refusal::new(format!("co look: {e}")))?;
            let looks =
                OpenLooks::of(place.reader()?, |task| closed.named(&task.id).is_some())?;
            ctx.out.print(looks)?;
            return Ok(ExitCode::SUCCESS);
        };
        let store = place.store(&checked)?;
        let mut co = place.acting(store)?;
        let out = &mut *ctx.out;
        let settled = match what {
            What::Take(LookedRow { id, row }) => {
                let (task, row) = co.take_look(&id, &row)?;
                let parts = task.parts_left(&row);
                let row = row.id();
                out.print(format_args!(
                    "You have the look at row {row} of {id}. `co look works {id} {row} \"<what it showed>\"{}` ends the look, \
                     `co look fails` opens it again, and `co look waits` says what has to happen first.\n",
                    parts.options()
                ))?;
                if !parts.is_empty() {
                    out.print(format_args!(
                        "Say what you saw of each part; one `--seen` may answer for several, as `1,3-5=<what it showed>`. One without a word goes \
                         to the row's team lead:\n{parts}"
                    ))?;
                }
                return Ok(ExitCode::SUCCESS);
            }
            What::Again(LookedRow { id, row }) => {
                let (_, row) = co.look_again(&id, &row)?;
                out.print(format_args!(
                    "Noted: somebody at rest looks once more whether row {} of {id} works.\n",
                    row.id()
                ))?;
                return Ok(ExitCode::SUCCESS);
            }
            What::Waits(waiting) => {
                let seen = waiting.seen()?;
                let Waiting {
                    looked: at,
                    said,
                    parts,
                    ..
                } = waiting;
                let (_, row) = co.look_waits(
                    &at.id,
                    &at.row,
                    Rest {
                        on: said.as_ref(),
                        seen,
                        shown: &parts,
                    },
                )?;
                out.print(format_args!(
                    "Noted: the look at row {} of {} waits, and you are free of it. Somebody at rest gets it then.\n",
                    row.id(),
                    at.id
                ))?;
                return Ok(ExitCode::SUCCESS);
            }
            What::Later(Saying { at, said }) => {
                let (_, row) = co.look_later(&at.id, &at.row, &said)?;
                out.print(format_args!(
                    "Noted: more comes in row {} of {}, and it stays yours. Link its next request with `co pr link`.\n",
                    row.id(),
                    at.id
                ))?;
                return Ok(ExitCode::SUCCESS);
            }
            What::Built(Beside { at, built }) => {
                let over = co.look_built(&at.id, &at.row, &built)?;
                let roster = co.store.roster()?;
                for BuiltBeside { row, meant, closed } in &over {
                    out.print(closed)?;
                    let mut post = Post { place, out };
                    let ended = post.rows_ended(&mut co, &row.task, closed);
                    Post::landed(ended, format!("the messages that {row} is done"));
                    let meant = meant.iter().filter_map(|name| roster.member(name));
                    for member in meant.filter(|one| one.session != co.session.id) {
                        let text = format!(
                            "{row}, which was meant for you, is done: {} built it with {}/{}. There is nothing for you to do.",
                            closed.results.join(", "),
                            at.id,
                            at.row
                        );
                        let told = post.tell(&member.session, text, Kind::Notice);
                        Post::landed(told, format!("the word to {}", member.name));
                    }
                }
                return Ok(ExitCode::SUCCESS);
            }
            What::Works(Working {
                saying: Saying { at, said },
                parts,
            }) => {
                let saw = Saw {
                    found: Found::Works(said),
                    parts: Some(parts),
                };
                (co.settle_look(&at.id, &at.row, saw)?, at.id)
            }
            What::Fails(Saying { at, said }) => {
                (co.settle_look(&at.id, &at.row, Found::Fails(said))?, at.id)
            }
        };
        match settled {
            (Settled::Closed(closed), id) => {
                out.print(&closed)?;
                let ended = Post { place, out }.rows_ended(&mut co, &id, &closed);
                Post::landed(ended, format!("the messages that rows of {id} are done"));
            }
            (Settled::Seen { row }, id) => out.print(format_args!(
                "Noted: row {} of {id} works. It was done at its last merge.\n",
                row.id()
            ))?,
            (Settled::Broken { row }, id) => out.print(format_args!(
                "Noted: row {} of {id} does not work. {id} is closed: its team lead and the manager hear of it.\n",
                row.id()
            ))?,
            (Settled::Freed { task: _, row }, id) => out.print(format_args!(
                "Row {} of {id} is open again and stands before all others; whoever takes it reads what you saw. Its team lead \
                 and the manager hear of it.\n",
                row.id()
            ))?,
        }
        Ok(ExitCode::SUCCESS)
    }
}
