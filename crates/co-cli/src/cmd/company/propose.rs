//! `co pr propose`: a member's own draft of a design.

use std::process::ExitCode;

use clap::{
    ArgGroup,
    Args,
};
use co_core::{
    PullRequestRef,
    Refusal,
    daemon::ask,
};
use co_messages::queue::QueueCheck;
use co_watch::designdrafts::{
    HandIn,
    HandInRoute,
    Handed,
};

use crate::{
    Checked,
    Command,
    Context,
    cmd::msg::{
        ANSWER,
        BodyFile,
        Print,
    },
};

/// Hand in your own draft of the design in this PR, whose seat you took, or say why you have none. `co` says how many are
/// in and shows yours to nobody; all go out in one message once the last is in, 30 minutes after the call at the latest.
/// Nobody changes theirs.
#[derive(Debug, Args)]
#[command(group(ArgGroup::new("handed").required(true).args(["body_file", "none"])))]
pub struct ProposeArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>
    url: PullRequestRef,
    /// The draft, 25 lines at most; - reads standard input.
    #[arg(long, value_name = "path")]
    body_file: Option<BodyFile>,
    /// Why you have no draft.
    #[arg(long, value_name = "why")]
    none: Option<String>,
}

impl Command for ProposeArgs {
    /// The others wait for it.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let handed = match self.body_file {
            Some(file) => Handed::Draft(file.read()?.try_into()?),
            None => Handed::Nothing(self.none.unwrap_or_default().try_into()?),
        };
        let hand_in = HandIn {
            pr: self.url,
            handed,
        };
        let are = ask::<HandInRoute>(ctx.company.daemon()?, &hand_in, ANSWER)?;
        ctx.out.print(format_args!("{are}\n"))?;
        Ok(ExitCode::SUCCESS)
    }
}
