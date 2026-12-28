//! `co pr state`: where a pull request stands.

use std::{
    path::Path,
    process::ExitCode,
};

use clap::Args;
use co_core::{
    NamesChange as _,
    PrState,
    PullRequestRef,
    Refusal,
    Sha,
    daemon::ask,
};
use co_github::{
    Ancestry as _,
    GitHub as _,
    Holds,
};
use co_messages::queue::QueueCheck;
use co_review::{
    change::Checkout,
    company::CompanyError,
    state::{
        Head,
        JustPushed,
        StateRoute,
    },
};
use co_watch::{
    calls::CallsRoute,
    crowded::PlaceRoute,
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
        settings::kept::KeptChecks,
    },
};

/// Where a PR stands, in one short block: draft or ready, title, head, branch, base, its merge or whether it merges now,
/// checks that failed or run by name, each reviewer's last verdict and the head it judged, and what people of the repo
/// wrote since the last push. One that waits in line for a place says how many are before it, and which a team lead put
/// first.
#[derive(Debug, Args)]
pub struct StateArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>, each with a block of its own; without one, the pull request of this
    /// folder's branch
    #[arg(value_name = "URL")]
    urls: Vec<PullRequestRef>,
}

impl StateArgs {
    /// The request at the head that `here` pushed after the one `told`; none where that one is its newest.
    fn just_pushed(
        pr: &PullRequestRef,
        here: &Checkout,
        told: Option<&Head>,
    ) -> Option<JustPushed> {
        let head = Self::pushed_after(here, told?)?;
        Some(JustPushed {
            pr: pr.clone(),
            head,
        })
    }

    /// The commit that `here` pushed to `told`'s branch after `told`; none where it pushed none. It asks no remote.
    fn pushed_after(here: &Checkout, told: &Head) -> Option<Sha> {
        let pushed = here
            .named(&format!("refs/remotes/origin/{}", told.branch))
            .ok()??;
        let pushed = pushed.parse().ok()?;
        Self::follows(here, &told.sha, &pushed).then_some(pushed)
    }

    /// The one of two heads that follows the other in `here`; none where it lacks a commit or neither follows.
    fn newer(here: &Checkout, [one, other]: &[Sha; 2]) -> Option<Sha> {
        let newer = [(one, other), (other, one)]
            .into_iter()
            .find(|(before, later)| Self::follows(here, before, later));
        newer.map(|(_, later)| later.clone())
    }

    /// Whether `later` is another commit than `before` and holds it, as `here` knows.
    fn follows(here: &Checkout, before: &Sha, later: &Sha) -> bool {
        before != later
            && matches!(here.holds(later.as_str(), before.as_str()), Ok(Holds::Yes))
    }
}

impl Command for StateArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let named = match self.urls.as_slice() {
            [] => {
                let github = ctx.company.github()?;
                vec![github.pull_request(None, None, Path::new("."))?.reference]
            }
            urls => urls.to_vec(),
        };
        // One that cannot be told keeps no other from its block.
        let mut refused = Ok(ExitCode::SUCCESS);
        for (at, url) in named.iter().enumerate() {
            if at > 0 {
                ctx.out.print("\n")?;
            }
            if let Err(why) = Self::print(ctx, url) {
                refused = refused.and(Err(why));
            }
        }
        refused
    }
}

impl StateArgs {
    /// Prints where `url` stands.
    fn print(ctx: &mut Context<'_>, url: &PullRequestRef) -> Result<(), Refusal> {
        let place = &ctx.company;
        let github = place.github()?.with_reserve();
        // Without the daemon, or where it does not keep all of it, GitHub tells.
        let kept = place
            .daemon()
            .and_then(|daemon| Ok(ask::<StateRoute>(daemon, url, ANSWER)?));
        let here = Checkout::at(".");
        match kept {
            Ok(Some(kept)) => match Self::just_pushed(url, &here, kept.head.as_ref()) {
                Some(newer) => ctx.out.print(newer)?,
                None => ctx.out.print(kept)?,
            },
            Ok(None) | Err(_) => {
                let mut co = place.showing()?;
                match co.stands(&github, url) {
                    Err(CompanyError::Moved { pr, heads }) => {
                        let Some(head) = Self::newer(&here, &heads) else {
                            return Err(CompanyError::Moved { pr, heads }.into());
                        };
                        ctx.out.print(JustPushed { pr, head })?;
                    }
                    state => {
                        let state = state?;
                        let open = state.standing.merge.state == PrState::Open;
                        let told = open.then(|| Head::from(&state.standing.ci));
                        // GitHub too tells of the head before for some seconds.
                        match Self::just_pushed(url, &here, told.as_ref()) {
                            Some(newer) => ctx.out.print(newer)?,
                            None => ctx.out.print(state)?,
                        }
                    }
                }
            }
        }
        if let Some(found) = KeptChecks::told(place, url) {
            ctx.out.print(format_args!("{found}\n"))?;
        }
        // Without the daemon nobody is called.
        let seats = place
            .daemon()
            .and_then(|daemon| Ok(ask::<CallsRoute>(daemon, &url.name(), ANSWER)?));
        for seat in seats.unwrap_or_default() {
            ctx.out.print(format_args!("{seat}\n"))?;
        }
        let waits = place
            .daemon()
            .and_then(|daemon| Ok(ask::<PlaceRoute>(daemon, url, ANSWER)?));
        if let Ok(Some(waits)) = waits {
            ctx.out.print(format_args!("{waits}\n"))?;
        }
        Ok(())
    }
}
