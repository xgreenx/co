//! `co pr theirs`: the open requests of people that no task reviews, and how a team lead lets one in.

use std::{
    process::ExitCode,
    sync::Arc,
    time::Duration,
};

use clap::Args;
use co_core::{
    MANAGER,
    PullRequestRef,
    Refusal,
    TEAM_LEAD,
    daemon::{
        Route,
        ask,
    },
};
use co_github::GitHub;
use co_messages::{
    answer::Answer,
    envelope::Asking,
    queue::QueueCheck,
};
use co_watch::theirs::TheirRequests;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    Checked,
    Command,
    Context,
    cmd::msg::Print as _,
};

/// How long the call waits: past the daemon's search of each organisation and its read of what they found.
const ANSWER: Duration = Duration::from_secs(120);

/// Print the open pull requests of people that no task reviews yet, the last active first, each with why; with a link, let that one in:
/// it gets a task of its own, and free reviewers are called. For a team lead or the manager. One that is opened or made ready from
/// the day in `[theirs]` of reviews.toml on gets its task by itself.
#[derive(Debug, Args)]
pub struct TheirsArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>
    url: Option<PullRequestRef>,
}

/// `coworkers.theirs`: lists the requests, or lets one in.
pub struct TheirsRoute;

/// What a lead asks.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TheirsAsk {
    /// The request to let in; none for the list.
    pub begins: Option<PullRequestRef>,
}

impl Route for TheirsRoute {
    const NAME: &'static str = "coworkers.theirs";
    type Ask = TheirsAsk;
    /// What the lead reads.
    type Answer = String;
}

/// Answers the leads.
pub struct LetsIn<G> {
    /// Makes the tasks.
    pub theirs: TheirRequests,
    /// GitHub.
    pub github: Arc<G>,
}

impl<G: GitHub + Send + Sync> Answer<TheirsRoute> for LetsIn<G> {
    fn answer(
        &self,
        asking: &Asking,
        TheirsAsk { begins }: TheirsAsk,
    ) -> Result<String, Refusal> {
        let session = asking.member.to_string();
        let may = self.theirs.staff.read(|_, roster| {
            let role = roster
                .by_session(&session)
                .map(|member| member.role.as_str());
            role.is_some_and(|role| [TEAM_LEAD, MANAGER].contains(&role))
        })?;
        if !may {
            return Err(Refusal::new(
                "a team lead or the manager lets in the requests of people, and you are neither",
            ));
        }
        match begins {
            Some(pr) => self.theirs.begins(&*self.github, &pr),
            None => self.theirs.lists(&*self.github),
        }
    }
}

impl Command for TheirsArgs {
    /// A coworker waits for it, so it waits on nothing.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Resolve
    }

    fn run(self, ctx: &mut Context<'_>, _: Checked<Self>) -> Result<ExitCode, Refusal> {
        let asked = TheirsAsk { begins: self.url };
        let told = ask::<TheirsRoute>(ctx.company.daemon()?, &asked, ANSWER)?;
        ctx.out.print(format_args!("{told}"))?;
        Ok(ExitCode::SUCCESS)
    }
}
