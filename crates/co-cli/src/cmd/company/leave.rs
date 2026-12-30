//! `co leave`: a row let go, with the question it waits for, or given back as it is.

use std::{
    path::PathBuf,
    process::ExitCode,
    slice,
};

use clap::{
    ArgMatches,
    Args,
    Command as Clap,
    FromArgMatches,
};
use co_core::{
    Refusal,
    System,
    TaskId,
    daemon,
};
use co_ledger::decisions::RowName;
use co_messages::{
    envelope::{
        AnsweredBy,
        Kind,
    },
    msg::acted::AskedAct,
    question::{
        About,
        Whom,
    },
    queue::QueueCheck,
};
use co_review::{
    at_rest::MovesRoute,
    company::Company,
    leave::{
        HowFar,
        Leaving,
    },
};
use co_store::{
    order::Subtask,
    raised::{
        RaisedId,
        Stands,
        TellsQuestions,
    },
    roster::Roster,
    store::Store,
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
    cmd::{
        msg::{
            ANSWER,
            Print,
        },
        question::AskArgs,
    },
};

/// Let go of a row you took, with a question it waits for: the row's owner cell reads again what your take
/// replaced, and once the question is answered the row is offered, first to you. Where `co` stores your conversation, how
/// far you came is yours to say or to leave out; anywhere else --done says it. Name the clone of the work, pushed, with
/// --clone: the one who goes on reads its branch; or say --no-clone.
///
/// A row you can't get to goes back with one sentence and no question: co leave T-0001/Menu --back "<why>". It is
/// offered at once, to others than you.
#[derive(Debug, Args)]
pub struct WaitArgs {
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

/// The two ways to let a row go.
#[derive(Debug)]
pub enum LeaveArgs {
    /// It waits for an answer.
    Waits(Box<WaitArgs>),
    /// It is given back as it is.
    Back(BackArgs),
}

/// A row given back as it is.
#[derive(Debug)]
pub struct BackArgs {
    /// The row.
    about: About,
    /// The clone whose pushed branch holds what was begun.
    clone: Option<PathBuf>,
    /// Why, and who goes on.
    said: BackSaid,
}

/// What only a row that is given back takes.
#[derive(Debug, Args)]
struct BackSaid {
    /// Give the row back as it is, with one sentence why: it is offered at once, and nothing else is asked.
    #[arg(long, value_name = "WHY")]
    back: Option<String>,
    /// With --back: the member to go on with your open request for the row alone, who hears of it first. Whoever takes the
    /// row gets the request with it.
    #[arg(long, value_name = "MEMBER", requires = "back")]
    request: Option<String>,
}

impl Args for LeaveArgs {
    /// Those of [`WaitArgs`], none of them needed beside `--back`, which takes the row and the clone alone.
    fn augment_args(command: Clap) -> Clap {
        const BACK: &str = "back";
        let command =
            WaitArgs::augment_args(command).mut_args(|arg| match arg.get_id().as_str() {
                "about" => arg,
                "clone" => arg.required_unless_present_any(["no_clone", BACK]),
                _ if arg.is_required_set() => arg
                    .required(false)
                    .required_unless_present(BACK)
                    .conflicts_with(BACK),
                _ => arg.conflicts_with(BACK),
            });
        BackSaid::augment_args(
            command.mut_group("WorkArgs", |group| group.required(false)),
        )
    }

    fn augment_args_for_update(command: Clap) -> Clap {
        LeaveArgs::augment_args(command)
    }
}

impl FromArgMatches for LeaveArgs {
    fn from_arg_matches(matches: &ArgMatches) -> Result<LeaveArgs, clap::Error> {
        let said = BackSaid::from_arg_matches(matches)?;
        let about = matches.get_one::<About>("about").cloned();
        Ok(match about.filter(|_| said.back.is_some()) {
            Some(about) => LeaveArgs::Back(BackArgs {
                about,
                clone: matches.get_one("clone").cloned(),
                said,
            }),
            None => LeaveArgs::Waits(Box::new(WaitArgs::from_arg_matches(matches)?)),
        })
    }

    fn update_from_arg_matches(
        &mut self,
        matches: &ArgMatches,
    ) -> Result<(), clap::Error> {
        *self = LeaveArgs::from_arg_matches(matches)?;
        Ok(())
    }
}

/// Where the work of a row let go stands: a clone, whose pushed branch the one who goes on reads, or nowhere.
#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
pub(crate) struct WorkArgs {
    /// the clone of the work, all of it committed and pushed
    #[arg(long, value_name = "folder")]
    clone: Option<PathBuf>,
    /// the work has no clone
    #[arg(long)]
    no_clone: bool,
}

/// How far a member came with a row it lets go, as far as they say it, for the one who goes on with it.
#[derive(Debug, Args)]
pub(crate) struct SummaryArgs {
    /// What is done, and where: the branch, the request, the files. Needed where `co` does not store your conversation.
    #[arg(long)]
    done: Option<String>,
    /// What is left, the next step first.
    #[arg(long)]
    left: Option<String>,
    /// What was tried and failed.
    #[arg(long)]
    tried: Option<String>,
    /// What only you know of it.
    #[arg(long)]
    known: Option<String>,
    /// What each answer to the question changes.
    #[arg(long)]
    changes: Option<String>,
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
            done: done.unwrap_or_default(),
            left: left.unwrap_or_default(),
            tried: tried.unwrap_or_default(),
            known: known.unwrap_or_default(),
            changes: changes.unwrap_or_default(),
        }
    }
}

impl Command for LeaveArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let store = place.store(&checked)?;
        let co = place.acting(store)?;
        let out = &mut *ctx.out;
        match self {
            LeaveArgs::Back(back) => back.run(co, Post { place, out }),
            LeaveArgs::Waits(waits) => waits.run(co, store, Post { place, out }),
        }
    }
}

impl LeaveArgs {
    /// The row that `about` names, refused for a task alone.
    fn row(about: &About) -> Result<(TaskId, RowName), Refusal> {
        let About { task, row } = about;
        let row = row.clone().ok_or_else(|| {
            Refusal::new(format!(
                "name the row you let go with its task: co leave {task}/<row> \"<question>\" ..., or --back \"<why>\"."
            ))
        })?;
        Ok((task.clone(), row))
    }
}

impl BackArgs {
    fn run(
        self,
        mut co: Company<'_>,
        mut post: Post<'_, '_>,
    ) -> Result<ExitCode, Refusal> {
        let BackArgs { about, clone, said } = self;
        let (id, row) = LeaveArgs::row(&about)?;
        let BackSaid { back, request } = said;
        let why = back.unwrap_or_default();
        let leaving = Leaving::back(why.clone(), request.clone())?;
        let leaving = match clone {
            Some(folder) => leaving.from_clone(&folder, &System::default())?,
            None => leaving,
        };
        let (_, row) = co.leave(&id, &row.to_string(), leaving)?;
        let task = co.store.load(id.as_str())?;
        let next = match row.free_for() {
            Some(_) => "it is offered now".to_owned(),
            None => format!("its owner cell reads '{}' again", row.owner),
        };
        let row = row.id();
        post.out
            .print(format_args!("{id} row {row} is given back, and {next}.\n"))?;
        if let Some(member) = request {
            let taken = AskedAct::Take(Subtask {
                task: id.clone(),
                row: row.to_owned(),
            });
            let text = format!(
                "{id} row {row} was given back: {why}\n{member} is named to go on with its open request: `co take {id} {row}` \
                 makes the row and that request yours."
            );
            Post::landed(
                post.tell_piece(
                    &co,
                    Rows {
                        task: &task,
                        rows: &[row.to_owned()],
                    },
                    text,
                    Kind::Ask(AnsweredBy::Acts(vec![taken])),
                ),
                format!("the message to {member} that it goes on with {id} row {row}"),
            );
        }
        post.next_piece()?;
        Ok(ExitCode::SUCCESS)
    }
}

impl WaitArgs {
    fn run(
        self,
        mut co: Company<'_>,
        store: &Store,
        post: Post<'_, '_>,
    ) -> Result<ExitCode, Refusal> {
        let WaitArgs {
            mut ask,
            summary,
            work,
        } = self;
        let Post { place, out } = post;
        let (id, row) = LeaveArgs::row(&ask.about)?;
        let named = row.to_string();
        let leaving = Leaving::of(summary.into());
        let leaving = match work.clone {
            Some(folder) => leaving.from_clone(&folder, &System::default())?,
            None => leaving,
        };
        co.may_leave(&id, &named, &leaving)?;
        let asked = TellsQuestions::of(place, slice::from_ref(&id))?;
        let mine = asked.asked(id.as_str()).find_map(|raised| {
            match (&raised.id, &raised.stands) {
                (RaisedId::Question(question), Stands::Open { asker, what, .. })
                    if *asker == co.session.id && *what == ask.what =>
                {
                    Some(*question)
                }
                _ => None,
            }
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
        let moves = daemon::ask::<MovesRoute>(place.daemon()?, &(), ANSWER)?;
        out.print(format_args!("{}\n", co.free_rows(member, &moves)?))?;
        Post { place, out }.next_piece()?;
        Ok(ExitCode::SUCCESS)
    }
}
