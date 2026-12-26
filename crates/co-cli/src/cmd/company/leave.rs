//! `co leave`: a row let go, with the question it waits for and how far its member came.

use std::path::PathBuf;
use std::process::ExitCode;
use std::slice;

use clap::Args;
use co_core::{Refusal, System};
use co_messages::question::Whom;
use co_messages::queue::QueueCheck;
use co_review::leave::{HowFar, Leaving};
use co_store::raised::{RaisedId, Stands, TellsQuestions};
use co_store::roster::Roster;

use super::Post;
use crate::cmd::msg::Print;
use crate::cmd::question::AskArgs;
use crate::{Checked, Command, Context};

/// Let go of a row you took, with how far you came and a question it waits for: the row's owner cell reads again
/// what your take replaced, and once the question is answered the row is offered, first to you. Name the clone
/// of the work, pushed, with --clone: the one who goes on reads its branch; or say --no-clone.
#[derive(Debug, Args)]
pub struct LeaveArgs {
    /// The question the row waits for, about its row: `T-0001/Menu`.
    #[command(flatten)]
    ask: AskArgs,
    /// How far you came.
    #[command(flatten)]
    summary: SummaryArgs,
    /// Where the work stands.
    #[command(flatten)]
    work: WorkArgs,
}

/// Where the work of a row let go stands: a clone, whose pushed branch the one who goes on reads, or nowhere.
#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
pub(crate) struct WorkArgs {
    /// the clone of the work, all of it committed and pushed
    #[arg(long, value_name = "folder")]
    clone: Option<PathBuf>,
    /// the work has no clone: the summary says where it stands
    #[arg(long)]
    no_clone: bool,
}

/// How far a member came with a row it lets go, each part for the one who goes on with it.
#[derive(Debug, Args)]
pub(crate) struct SummaryArgs {
    /// What is done, and where: the branch, the request, the files.
    #[arg(long)]
    done: String,
    /// What is left, the next step first.
    #[arg(long)]
    left: String,
    /// What was tried and failed.
    #[arg(long)]
    tried: String,
    /// What only you know of it.
    #[arg(long)]
    known: String,
    /// What each answer to the question changes.
    #[arg(long)]
    changes: String,
}

impl From<SummaryArgs> for HowFar {
    fn from(args: SummaryArgs) -> HowFar {
        let SummaryArgs {
            done,
            left,
            tried,
            known,
            changes,
        } = args;
        HowFar {
            done,
            left,
            tried,
            known,
            changes,
        }
    }
}

impl Command for LeaveArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn run(self, ctx: &mut Context<'_>, checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let LeaveArgs { mut ask, summary, work } = self;
        let place = &ctx.company;
        let store = place.store(&checked)?;
        let mut co = place.acting(store)?;
        let out = &mut *ctx.out;
        let Some(row) = ask.about.row.clone() else {
            return Err(Refusal::new(format!(
                "name the row you let go with its task: co leave {}/<row> \"<question>\" ...",
                ask.about.task
            )));
        };
        let id = ask.about.task.clone();
        let named = row.to_string();
        let leaving = Leaving::of(summary.into())?;
        let leaving = match work.clone {
            Some(folder) => leaving.from_clone(&folder, &System::default())?,
            None => leaving,
        };
        co.may_leave(&id, &named)?;
        let asked = TellsQuestions::of(place, slice::from_ref(&id))?;
        let mine = asked
            .asked(id.as_str())
            .find_map(|raised| match (&raised.id, &raised.stands) {
                (RaisedId::Question(question), Stands::Open { asker, what, .. })
                    if *asker == co.session.id && *what == ask.what =>
                {
                    Some(*question)
                }
                _ => None,
            });
        let question = match mine {
            Some(question) => question,
            None => {
                if !ask.needs.contains(&Whom::Row(row.clone())) {
                    ask.needs.push(Whom::Row(row));
                }
                ask.put(place.daemon()?, false)?.id
            }
        };
        let (_, row) = co.leave(&id, &named, leaving.waiting(&question))?;
        out.print(format_args!(
            "{id} row {} is let go; it waits for {question}, then it is offered, first to you.\n",
            row.id()
        ))?;
        let roster = Roster::of(&**store)?;
        let member = co.standing(&roster)?;
        out.print(format_args!("{}\n", co.free_rows(member)?))?;
        Post { place, out }.next_piece()?;
        Ok(ExitCode::SUCCESS)
    }
}
