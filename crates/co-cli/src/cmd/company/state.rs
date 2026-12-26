//! `co pr state`: where a pull request stands.

use std::process::ExitCode;
use std::time::Duration;

use clap::Args;
use co_core::daemon::ask;
use co_core::{Command as Program, CommandRunner as _, PullRequestRef, Refusal, Sha, System};
use co_messages::queue::QueueCheck;
use co_review::company::CompanyError;
use co_review::state::{Head, JustPushed, StateRoute};
use co_watch::calls::CallsRoute;

use crate::cmd::msg::{ANSWER, Print};
use crate::{Checked, Command, Context};

/// Where a PR stands, in one short block: state, head, base, whether it merges now, checks, each reviewer's last
/// verdict and the head it judged, and what people of the repo wrote since the last push.
#[derive(Debug, Args)]
pub struct StateArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>
    url: PullRequestRef,
}

/// How long git may take to tell a head.
const GIT: Duration = Duration::from_secs(20);

/// What git printed for `args` in the working folder; none where it failed.
fn git(args: &[&str]) -> Option<String> {
    let done = System::default().run(&Program::git(args, GIT)).ok()?;
    let printed = String::from_utf8_lossy(&done.stdout).trim().to_owned();
    done.succeeded().then_some(printed)
}

impl StateArgs {
    /// The commit that this checkout pushed to `told`'s branch after `told`; none where it pushed none. It asks no remote.
    fn pushed_after(told: &Head) -> Option<Sha> {
        let pushed = format!("refs/remotes/origin/{}", told.branch);
        let pushed: Sha = git(&["rev-parse", "--verify", "--quiet", &pushed])?.parse().ok()?;
        let after =
            pushed != told.sha && git(&["merge-base", "--is-ancestor", told.sha.as_str(), pushed.as_str()]).is_some();
        after.then_some(pushed)
    }

    /// The head that GitHub's own git names for the pull request.
    fn head_by_git(&self) -> Option<Sha> {
        let PullRequestRef { repo, number, .. } = &self.url;
        let head = format!("refs/pull/{number}/head");
        let told = git(&["ls-remote", &format!("https://github.com/{repo}"), &head])?;
        told.split_whitespace().next()?.parse().ok()
    }
}

impl Command for StateArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let url = &self.url;
        let place = &ctx.company;
        let github = place.github()?.with_reserve();
        // Without the daemon, or where it does not keep all of it, GitHub tells.
        let kept = place
            .daemon()
            .and_then(|daemon| Ok(ask::<StateRoute>(daemon, url, ANSWER)?));
        match kept {
            Ok(Some(kept)) => match kept.head.as_ref().and_then(StateArgs::pushed_after) {
                Some(head) => ctx.out.print(JustPushed { pr: url.clone(), head })?,
                None => ctx.out.print(kept)?,
            },
            Ok(None) | Err(_) => {
                let mut co = place.reviewing(&github)?;
                match co.stands(&github, url) {
                    Err(CompanyError::Moved(pr)) => {
                        let head = self.head_by_git().ok_or(CompanyError::Moved(pr.clone()))?;
                        ctx.out.print(JustPushed { pr, head })?;
                    }
                    state => ctx.out.print(state?)?,
                }
            }
        }
        // Without the daemon nobody is called.
        let seats = place
            .daemon()
            .and_then(|daemon| Ok(ask::<CallsRoute>(daemon, url, ANSWER)?));
        for seat in seats.unwrap_or_default() {
            ctx.out.print(format_args!("{seat}\n"))?;
        }
        Ok(ExitCode::SUCCESS)
    }
}
