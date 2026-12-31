//! `co claude`: Claude Code, started as co itself starts it.

use std::{
    env,
    ffi::OsString,
    os::unix::process::CommandExt as _,
    process::{
        self,
        ExitCode,
    },
};

use clap::Args;
use co_core::{
    GitDir,
    Refusal,
    System,
};
use co_messages::queue::QueueCheck;
use co_staff::sources::{
    SETTINGS,
    SOURCES,
    Sources,
};
use co_usage::SignedIn as _;

use crate::{
    Checked,
    Command,
    Context,
    cmd::{
        hook::settings::SETTINGS as FILE,
        roles::CHECKOUT,
    },
};

/// `co claude [<argument>]...`
#[derive(Debug, Args)]
pub struct ClaudeArgs {
    /// Claude Code's own arguments.
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    args: Vec<OsString>,
}

impl ClaudeArgs {
    /// The flags that give a session in the company's checkout, or in a worktree of it, the main checkout's settings; none
    /// elsewhere, nor where the caller names settings of its own.
    fn sources(&self, ctx: &Context<'_>) -> Result<Vec<OsString>, Refusal> {
        let own = self.args.iter().any(|arg| {
            let arg = arg.to_string_lossy();
            let name = arg.split_once('=').map_or(&*arg, |(name, _)| name);
            [SOURCES, SETTINGS].contains(&name)
        });
        if own {
            return Ok(Vec::new());
        }
        // A co that serves no checkout, and a folder in no repository, have no settings to give.
        let here = env::current_dir()
            .ok()
            .and_then(|folder| GitDir::shared(&folder, &System::default()).ok());
        let (Some(here), Ok(main)) = (here, ctx.company.main_checkout()) else {
            return Ok(Vec::new());
        };
        if here.parent() != Some(main.as_path()) {
            return Ok(Vec::new());
        }
        Sources(main.join(FILE)).flags().map_err(Refusal::of)
    }
}

impl Command for ClaudeArgs {
    /// It writes nothing of the company's, so it never waits on a queue.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    /// Puts Claude Code in this process's place; it returns only when that fails.
    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let program = ctx.company.home()?.claude();
        let sources = self.sources(ctx)?;
        // `bin/co` set the variable for this call alone: a co that claude runs from another checkout serves its own.
        let failed = process::Command::new(&program)
            .args(sources)
            .args(self.args)
            .envs(ctx.company.env().clone().signed_in().0)
            .env_remove(CHECKOUT)
            .exec();
        Err(Refusal::new(format!(
            "co claude: {}: {failed}",
            program.display()
        )))
    }
}
