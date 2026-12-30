//! `co look`: what is said of a row once its work is merged.

use std::process::ExitCode;

use clap::{
    Args,
    Subcommand,
};
use co_core::{
    Refusal,
    TaskId,
};
use co_messages::{
    envelope::Kind,
    queue::QueueCheck,
};
use co_review::last_look::{
    BuiltBeside,
    Failed,
};
use co_store::{
    order::Subtask,
    task::Tasks as _,
};

use super::{
    Post,
    Rows,
};
use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::msg::Print,
};

/// Say of a row whose work is merged that it does not work, that more is to come, or which other rows were built with it. A
/// row is done at its last merge, and nobody is asked to look at it.
#[derive(Debug, Args)]
pub struct LookArgs {
    #[command(subcommand)]
    what: What,
}

/// What is said of a merged row.
#[derive(Debug, Subcommand)]
enum What {
    /// A done row does not work: it is free again before all others, with what you saw for whoever takes it.
    Fails(Saying),
    /// More is to come in a row that you built: what is merged of it does not end it.
    Later(Saying),
    /// The merged requests of a row that you built hold others too, which wait for it: those end with them, and nobody begins
    /// them.
    Built(Beside),
}

/// The row that something is said of.
#[derive(Debug, Args)]
struct MergedRow {
    /// The task.
    id: TaskId,
    /// The row's short name, the first word of its first cell.
    row: String,
}

/// A row and what is said of it.
#[derive(Debug, Args)]
struct Saying {
    #[command(flatten)]
    at: MergedRow,
    /// In one line: what you ran, where, and what it showed; with `later`, what comes.
    said: String,
}

/// A row and the others that its requests built too.
#[derive(Debug, Args)]
struct Beside {
    #[command(flatten)]
    at: MergedRow,
    /// Each that is built whole, by its task: T-0001/Menu
    #[arg(required = true)]
    built: Vec<Subtask>,
}

impl What {
    fn at(&self) -> &MergedRow {
        match self {
            What::Fails(saying) | What::Later(saying) => &saying.at,
            What::Built(beside) => &beside.at,
        }
    }
}

impl Command for LookArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        let at = self.what.at();
        Some(About::default().rows([&at.row]).within(&at.id))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let store = place.store(&checked)?;
        let mut co = place.acting(store)?;
        let out = &mut *ctx.out;
        match self.what {
            What::Later(Saying { at, said }) => {
                let (_, row) = co.look_later(&at.id, &at.row, &said)?;
                out.print(format_args!(
                    "Noted: more comes in row {} of {}, and it stays yours. Link its next request with `co pr link`.\n",
                    row.id(),
                    at.id
                ))?;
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
                            "{row}, which was meant for {}, is done: {} built it with {}/{}. There is nothing left to do.",
                            member.name,
                            closed.results.join(", "),
                            at.id,
                            at.row
                        );
                        let task = co.store.load(row.task.as_str())?;
                        let told = post.tell_piece(&co, Rows::none(&task), text, Kind::Notice);
                        Post::landed(told, format!("the word to {}", member.name));
                    }
                }
            }
            What::Fails(Saying { at: MergedRow { id, row }, said }) => {
                match co.look_fails(&id, &row, &said)? {
                    Failed::Freed(row) => out.print(format_args!(
                        "Row {} of {id} is open again and stands before all others; whoever takes it reads what you saw. Its team \
                         lead and the manager hear of it.\n",
                        row.id()
                    ))?,
                    Failed::Broken(row) => out.print(format_args!(
                        "Noted: row {} of {id} does not work. {id} is closed: its team lead and the manager hear of it.\n",
                        row.id()
                    ))?,
                }
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}
