//! `co pr says`: the line of a request's text that says why it keeps apart from the others.

use std::{
    env,
    process::ExitCode,
};

use clap::Args;
use co_core::{
    PullRequestRef,
    Refusal,
    RunRef,
};
use co_github::{
    GitHub as _,
    crowd::Apart,
};
use co_messages::queue::QueueCheck;
use co_review::look::OneLine;

use super::join::Tools;
use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::msg::Print,
};

/// Say in the text of an open PR why it keeps apart from the others: `co` writes the line that it reads there itself, in
/// place of the one of its kind that stands there. A PR that you open says it in the text that it is opened with.
#[derive(Debug, Args)]
pub struct SaysArgs {
    /// The PR: https://github.com/<owner>/<repo>/pull/<n>
    url: PullRequestRef,
    #[command(flatten)]
    line: Line,
}

/// The one line that is written.
#[derive(Debug, Args)]
#[group(required = true, multiple = false)]
struct Line {
    /// Why it is joined with no other
    #[arg(long, value_name = "WHY")]
    alone: Option<OneLine>,
    /// The red run on the main branch that it mends, by its link
    #[arg(long, value_name = "RUN")]
    mends: Option<RunRef>,
    /// Why you can neither help an open one to its merge nor put your change into one
    #[arg(long, value_name = "WHY")]
    waits: Option<OneLine>,
}

impl Line {
    fn apart(self) -> Option<Apart> {
        let Line {
            alone,
            mends,
            waits,
        } = self;
        alone
            .map(|why| Apart::Alone(why.as_ref().to_owned()))
            .or(mends.map(Apart::Mends))
            .or(waits.map(|why| Apart::Waits(why.as_ref().to_owned())))
    }
}

impl Command for SaysArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn about(&self) -> Option<About> {
        Some(About::requests([&self.url]))
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let SaysArgs { url, line } = self;
        let Some(apart) = line.apart() else {
            return Err(Refusal::new("it says one of --alone, --mends and --waits"));
        };
        let cwd = env::current_dir()
            .map_err(|error| Refusal::new(format!("no working folder: {error}")))?;
        let link = url.to_string();
        let open = ctx.company.github()?.open_pulls(&url.repo)?;
        let Some(open) = open.into_iter().find(|one| one.pr == url) else {
            return Err(Refusal::new(format!("{url} is not open")));
        };
        let here = Tools {
            folder: &cwd,
            env: ctx.company.env(),
        };
        here.gh(
            &["pr", "edit", &link, "--body-file", "-"],
            &apart.put_into(&open.body),
        )?;
        ctx.out
            .print(format_args!("the text of {url} says `{apart}`\n"))?;
        Ok(ExitCode::SUCCESS)
    }
}
