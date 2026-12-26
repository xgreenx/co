//! `co agent`: hands one narrow job, read on standard input, to a small agent and prints only its answer. What it spent
//! goes to standard error and to the calling session's jobs, which `co usage` counts.

use std::{
    fmt,
    io::{
        self,
        Read,
        Write,
    },
    path::PathBuf,
    process::ExitCode,
};

use clap::Args;
use co_core::{
    Refusal,
    System,
};
use co_messages::queue::QueueCheck;
use co_staff::agent::{
    Folders,
    Job,
    Model,
};
use co_usage::{
    JobSpend,
    Jobs,
};

use crate::{
    Checked,
    Command as CliCommand,
    Company,
    Context,
};

/// `co agent [--model read|search] [--web] [--dir <folder>]...`, the job on standard input.
#[derive(Debug, Args)]
pub struct AgentArgs {
    /// Which of the models under `[claude]` runs it: read, or search for a plain search.
    #[arg(long, default_value_t = Model::Read)]
    model: Model,
    /// Gives the agent WebSearch instead of the tools that read its folders.
    #[arg(long)]
    web: bool,
    /// A folder the agent reads, once per folder; it runs in the first. Without one, the current folder.
    #[arg(long = "dir", value_name = "FOLDER")]
    dirs: Vec<PathBuf>,
}

impl CliCommand for AgentArgs {
    /// It writes nothing of the store's, so it never waits on a queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let refused = |e: &dyn fmt::Display| Refusal::new(format!("co agent: {e}"));
        let mut text = String::new();
        io::stdin()
            .lock()
            .read_to_string(&mut text)
            .map_err(|e| refused(&format!("standard input: {e}")))?;
        let dirs = match self.dirs.is_empty() {
            true => vec![PathBuf::from(".")],
            false => self.dirs,
        };
        let home = ctx.company.home()?;
        let folders = Folders::of(&dirs, home).map_err(|e| refused(&e))?;
        let job =
            Job::of(text, self.model, self.web, folders).map_err(|e| refused(&e))?;
        let answered = job.answer(&System::default(), home, ctx.company.env());
        let printed = match &answered {
            Ok(answer) => ctx
                .out
                .write_all(format!("{}\n", answer.text.trim_end()).as_bytes()),
            Err(_) => Ok(()),
        };
        let spent = match &answered {
            Ok(answer) => Some(&answer.spent),
            Err(e) => e.spent(),
        };
        if let Some(spent) = spent {
            writeln!(io::stderr(), "co agent: {spent}").ok();
            if let Err(error) = ctx.company.add_job(&spent.job(ctx.company.now())) {
                tracing::warn!(%error, "co agent: `co usage` does not count this job");
            }
        }
        answered.map_err(|e| refused(&e))?;
        printed.map_err(|e| refused(&e))?;
        Ok(ExitCode::SUCCESS)
    }
}

impl Company<'_> {
    /// Adds a job that ended to the calling session's jobs, which `co usage` counts.
    pub(crate) fn add_job(&self, job: &JobSpend) -> Result<(), Refusal> {
        let session = &self.session()?.id;
        let jobs = Jobs::of(&self.members_dir()?, &self.state_dir()?);
        let log = jobs.log(session);
        jobs.add(session, job)
            .map_err(|e| Refusal::new(format!("{}: {e}", log.display())))
    }
}
