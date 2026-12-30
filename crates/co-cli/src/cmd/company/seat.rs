//! `co pr take` and `co change take`: a review taken; `co pr leave` and `co change leave`: one given back.

use std::process::ExitCode;

use clap::Args;
use co_core::{
    ChangeName,
    Refusal,
    daemon::ask,
};
use co_github::Source;
use co_messages::queue::QueueCheck;
use co_watch::calls::{
    LeaveRoute,
    TakeRoute,
    Taken,
};

use super::{
    diff::DiffArgs,
    form::Forms,
};
use crate::{
    Checked,
    Command,
    Context,
    cmd::{
        doers::FetchesAs as _,
        msg::{
            ANSWER,
            Print,
        },
    },
};

/// Take a review: the seat of this change that is open to your role, or without a link the one that has waited longest. It
/// prints what the ask says that you get for it, and your verdict ends that ask. It writes the change
/// of a pull request to files that one read each takes whole, and the form of its review
/// to a file, which `co verdict <link>` hands in. A second time, for a review of yours that takes longer, it keeps
/// the seat for as long again, and writes the form anew with all that you filled in and that is still asked.
#[derive(Debug, Args)]
pub struct SeatArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>, or the number of a change, `C-0001`
    url: Option<ChangeName>,
}

impl Command for SeatArgs {
    /// Someone else's request waits for it, so it waits on nothing.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let store = place.store(&checked)?;
        let Taken { change, said } =
            ask::<TakeRoute>(place.daemon()?, &self.url, ANSWER)?;
        let ChangeName::PullRequest(pr) = &change else {
            ctx.out.print(format_args!("{said}\n"))?;
            return Ok(ExitCode::SUCCESS);
        };
        // The seat is taken: without a text or a form its review is given all the same.
        let forms = Forms::of(place, store, None);
        let text = forms.as_ref().map_err(Refusal::clone);
        let text = text.and_then(|forms| DiffArgs::to_read(place, pr, forms.text(pr)));
        let has_files = text.is_ok();
        // The files come first: who reads the top of this alone finds them.
        match text {
            Ok(parts) => {
                ctx.out.print(format_args!(
                    "The change to review, whole, with its callers and tests. Read the first part: it says what stands \
                     in each, and only the last ones may be left out.\n"
                ))?;
                for part in parts {
                    ctx.out.print(format_args!("- {}\n", part.display()))?;
                }
            }
            Err(why) => ctx.out.print(format_args!(
                "The change is not written to files: {why}\n`co pr diff {pr}` prints it.\n"
            ))?,
        }
        ctx.out.print(format_args!("{said}\n"))?;
        let github = place.github()?.with_reserve();
        let source = Source::github(place.build().fetches_as());
        match forms.and_then(|forms| forms.written(pr, (&github, &source))) {
            Ok(form) => {
                ctx.out.print(format_args!(
                    "Your review's form: {}\n{}",
                    form.path.display(),
                    form.look_again()
                ))?;
                let lacks = &form.lacks;
                if !lacks.is_empty() {
                    ctx.out.print(format_args!(
                        "It may lack a trace of the change: `co pr take {pr}` writes it anew and keeps what you filled \
                         in.\n{lacks}"
                    ))?;
                }
                ctx.out.print(format_args!(
                    "Fill it in, then `co verdict {pr}` hands it in.\n"
                ))?;
                if has_files {
                    ctx.out.print(format_args!(
                        "Open each file of the change with the Read tool, not with `cat` or `head`: a command's output ends \
                         at 30,000 characters. They hold the diff, so run no `gh pr diff`, and `co pr diff {pr}` for the \
                         lines of a deleted file alone.\n"
                    ))?;
                }
                ctx.out.print(format_args!(
                    "Other code at this head: `git show '{}:<path>'`\n",
                    form.head()
                ))?;
            }
            Err(why) => ctx.out.print(format_args!(
                "Its form is not written: {why}\n`co pr take {pr}` tries again.\n"
            ))?,
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// Give back a review that you took: its seat is open to your role again at once, and at this commit you hear no more of it.
#[derive(Debug, Args)]
pub struct SeatLeaveArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>, or the number of a change, `C-0001`
    url: ChangeName,
}

impl Command for SeatLeaveArgs {
    /// Its role waits for the seat, so it waits on nothing.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let said = ask::<LeaveRoute>(ctx.company.daemon()?, &self.url, ANSWER)?;
        ctx.out.print(format_args!("{said}\n"))?;
        Ok(ExitCode::SUCCESS)
    }
}
