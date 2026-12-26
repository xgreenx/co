//! `co assign`: a session given a role on a task.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    Refusal,
    TaskId,
};
use co_messages::queue::QueueCheck;
use co_review::company::Assignment;

use super::Post;
use crate::{
    Checked,
    Command,
    Context,
};

/// Give a session a role on a task (manager).
#[derive(Debug, Args)]
pub struct AssignArgs {
    /// The task.
    id: TaskId,
    /// The role.
    role: String,
    /// The session: a local_… id from the desktop app, or a headless session's id.
    session: String,
    /// The session's name; its clones live under <clones>/<name>/.
    #[arg(long)]
    name: String,
    /// The one repo this member works for; a code owner names one.
    #[arg(long, value_name = "owner/name")]
    repo: Option<String>,
    /// A peer developer: the name of the member whose PRs it reviews.
    #[arg(long)]
    reviews: Option<String>,
}

impl Command for AssignArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let AssignArgs {
            id,
            role,
            session,
            name,
            repo,
            reviews,
        } = self;
        let place = &ctx.company;
        let store = place.store(&checked)?;
        let mut co = place.acting(store)?;
        let out = &mut *ctx.out;
        let assignment = Assignment {
            task_id: &id,
            role: &role,
            member: &session,
            name: &name,
            repo: repo.as_deref(),
            reviews: reviews.as_deref(),
        };
        let task = co.assign(&assignment)?;
        Post { place, out }.joined(&co, &task, &assignment);
        Ok(ExitCode::SUCCESS)
    }
}
