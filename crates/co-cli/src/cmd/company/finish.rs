//! `co finish`: a row ended with what it leaves, or given up.

use std::{
    env,
    process::ExitCode,
};

use clap::Args;
use co_core::{
    Refusal,
    TaskId,
    daemon::ask,
};
use co_messages::{
    envelope::ShowRoute,
    queue::QueueCheck,
};
use co_review::finish::{
    Done,
    Finish,
    How,
    LiveLook,
    MetAnswer,
    Part,
    Proof,
};

use super::Post;
use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::msg::{
        ANSWER,
        Print,
    },
    row_runs::QueueRuns,
};
use co_review::own_piece::ActOn;

/// End a plan row of yours: it reads `done`, and the rows that waited for it can start. The task's team lead or
/// manager may end any row, or give one up.
#[derive(Debug, Args)]
pub struct FinishArgs {
    /// The task.
    id: TaskId,
    /// The row's short name, the first word of its first cell; where rows share it, more of the cell's first words.
    #[arg(required = true)]
    row: Vec<String>,
    /// What the row leaves, once each: a merged pull request, another link, a file, a message or a decision. Without
    /// one it is the merged pull requests linked for the row, and those its owner linked for none since the take.
    #[arg(long = "result", value_name = "link|file|M-id|P-id")]
    results: Vec<Proof>,
    /// What was seen of it live, in one line: what you ran or looked at, where, and what it showed. A row that
    /// changes a program does not end without it, and stays open while what shows it is still to come.
    #[arg(long, value_name = "what, where, what it showed")]
    seen: Option<LiveLook>,
    /// How the sentences of the row's text stand, by the numbers `co finish` prints without it: `1,3-5=done`, or
    /// `2=<row>` for the open row that has it now, one of another task as `T-0001/Menu`. A row ends once each is
    /// answered for.
    #[arg(long = "part", value_name = "numbers=done|row")]
    parts: Vec<Part>,
    /// What you say of each thing that went wrong, by the numbers `co finish` prints without it: `1=N-0001` for a
    /// note you wrote on it, `1=fault <what is broken or missing>` for the list of gripes, or `1=once <why it was a
    /// single case>`.
    #[arg(long = "met", value_name = "number=note|fault what|once why")]
    met: Vec<MetAnswer>,
    /// Give the row up (team lead or manager): the rows that wait for it wait on.
    #[arg(long = "drop", requires = "because", conflicts_with_all = ["results", "seen", "parts", "met"])]
    dropped: bool,
    /// Why it is given up.
    #[arg(long, requires = "dropped")]
    because: Option<String>,
}

impl Command for FinishArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        Some(About::default().rows(self.row.first()).within(&self.id))
    }

    fn acts_on(&self) -> Option<ActOn> {
        // Who gives a row up leads its task.
        (!self.dropped).then(|| ActOn::work().rows(&self.id, self.row.first()))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let FinishArgs {
            id,
            row,
            results,
            seen,
            parts,
            met,
            dropped: _,
            because,
        } = self;
        let place = &ctx.company;
        let store = place.store(&checked)?;
        let mut co = place.acting(store)?;
        let out = &mut *ctx.out;
        let folder = env::current_dir()
            .map_err(|e| Refusal::new(format!("no working folder: {e}")))?;
        let results: Vec<Proof> = results
            .into_iter()
            .map(|one| one.from_folder(&folder))
            .collect();
        for result in &results {
            if let Proof::Message(message) = result {
                ask::<ShowRoute>(place.daemon()?, message, ANSWER)?;
            }
        }
        let runs = QueueRuns::of(place.home()?.clone());
        let done = Done {
            results: &results,
            seen: seen.as_ref(),
            parts: &parts,
            met: &met,
            runs: Some(&runs),
        };
        let how = because.as_deref().map_or(How::Done(done), How::Dropped);
        let github = place.pr_states()?;
        let finish = co.finish(&id, &row.join(" "), how, github.as_ref())?;
        out.print(&finish)?;
        if let Finish::Closed(closed) = finish {
            let ended = Post { place, out }.rows_ended(&mut co, &id, &closed);
            Post::landed(ended, format!("the messages that rows of {id} are done"));
            Post { place, out }.next_piece()?;
        }
        Ok(ExitCode::SUCCESS)
    }
}
