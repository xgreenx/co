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
use co_review::before_code::RowPoints;
use co_watch::designdrafts::{
    DraftText,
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
/// in and shows yours to nobody; all go out in one message once the last is in, or once the call is as old as `draft` under
/// `[waits]` of times.toml says. Nobody changes theirs.
#[derive(Debug, Args)]
#[command(group(ArgGroup::new("handed").required(true).args(["body_file", "none"])))]
pub struct ProposeArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>
    url: PullRequestRef,
    /// The draft, 25 lines at most, with a line more for each point of the owner: `P-0001.2=as asked`; - reads standard
    /// input.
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
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let handed = match self.body_file {
            Some(file) => {
                let draft: DraftText = file.read()?.try_into()?;
                let store = ctx.company.store(&checked)?;
                RowPoints::of_design(store, &self.url)?.answered_in(draft.as_ref())?;
                Handed::Draft(draft)
            }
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
