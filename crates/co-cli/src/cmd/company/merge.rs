//! `co pr merge`: the pull requests that merge lines ask for, or one at a named head.

use std::{
    cell::RefCell,
    fmt,
    process::ExitCode,
    sync::Arc,
};

use clap::Args;
use co_core::{
    Acts,
    DecisionId,
    MANAGER,
    PullRequestRef,
    Refusal,
    SECURITY_AUDITOR,
    Sha,
    TEAM_LEAD,
    company::{
        OWNER,
        REPOSITORY,
    },
    daemon::ask,
};
use co_github::{
    AskAgain,
    Gh,
    Lent,
};
use co_messages::{
    envelope::MessageId,
    messages::record::{
        IdError,
        MergeLine,
    },
    queue::{
        Item,
        LastMergeLinesRoute,
        MergeLinesRoute,
        QueueCheck,
    },
};
use co_review::{
    company::Company,
    merge::{
        Attempt,
        MergeRequest,
        Merged,
        Merging,
        Reading,
        Trunk,
    },
};
use co_store::{
    settings::Settings,
    task::Tasks as _,
};
use co_watch::{
    conflicts::given::{
        GivenRoute,
        Landed,
    },
    event::{
        GitHubEvent,
        GitHubRoute,
    },
    leftapprovals::LeftApprovals,
    turns::{
        Head,
        MergeTurnRoute,
        Wait,
    },
};
use thiserror::Error;

use super::Post;
use crate::{
    Checked,
    Command,
    Context,
    about::About,
    cmd::{
        doers::CompanyDoers,
        msg::{
            ANSWER,
            Print,
        },
        settings::{
            head::HeadCheck,
            staff::OfPlace,
        },
    },
};

/// Merge PRs of a task (an owner of the merge gate): those the merge lines you name ask for, each on its own, or
/// one at the head you name. Each merges by its repo's method in build/approvals.toml as origin/main has it now, a
/// joint request by a merge commit, and its merge answers its line. It stops on what the repo's people wrote since
/// the last approval, a reviewer's changes and a failed or running check, until --read names the moment it printed:
/// what came since stops it again. It stops always at a moved head, a conflict, a person's changes request, a base
/// that is not the default branch, while that file or build/routing.toml does not read there, or for a change it
/// leaves to the owner unless --decision names the owner's recorded yes, while a member holds it or a request that
/// its description links and its head joins, and for every PR while the owner's stop of all work stands. It names
/// the reviews the change needs and lacks, and each test run build/approvals.toml asks for its files whose words no
/// merge line given holds, and merges. An unread message holds it that names one of them or its row, or no request and
/// no row at all, or whose sender is a manager, a team lead or a security auditor; another is shown first. `co self-merge
/// hand` lists the lines that a person merges, with one call for all those that only the merge is missing for.
#[derive(Debug, Args)]
pub struct MergeArgs {
    /// https://github.com/<owner>/<repo>/pull/<n>, for a PR without a merge line.
    #[arg(required_unless_present = "re")]
    url: Option<PullRequestRef>,
    /// With a link: the head to merge, in full.
    #[arg(long, required_unless_present = "re")]
    at: Option<Sha>,
    /// With a link: it is a joint request, which merges by a merge commit. A merge line at that head says so itself.
    #[arg(long)]
    joint: bool,
    /// The merge lines, `M-…`, whose PRs merge at the heads they name.
    #[arg(long, num_args = 1.., value_parser = MergeArgs::line)]
    re: Vec<MessageId>,
    /// You read what an earlier call stopped on: the moment that call printed, with the decision it showed, for one PR a
    /// call. What came since stops the merge again, and so does another decision.
    #[arg(long, value_name = "MOMENT[,DECISION]")]
    read: Option<Reading>,
    /// The decision that records the owner's yes to a merge that is the owner's, for one PR a call; a manager's alone.
    /// One that does not link the PR stops the merge until --read, and one for a single act has to link it.
    #[arg(long)]
    decision: Option<DecisionId>,
    /// The merged PR that this one takes back, by the owner's yes that --decision names. A check that failed or still
    /// runs doesn't stop it then, where git's own revert of that merge gives the same files.
    #[arg(long, value_name = "URL", requires = "decision")]
    reverts: Option<PullRequestRef>,
    /// What this PR mends on the red main branch it goes into, for one PR a call. Without it nothing merges there while
    /// the newest run that tells is red, where the branch's row in build/runs.toml says `stops_merges`.
    #[arg(long, value_name = "WHAT IS RED")]
    mends: Option<String>,
}

/// A word that names no merge line.
#[derive(Debug, Error)]
enum MergeLineError {
    /// It is a pull request's link.
    #[error("{}", MergeArgs::EITHER)]
    Link,
    /// It is no message's id.
    #[error(transparent)]
    Id(IdError),
}

/// When the build comes that a refused merge of `pr` waits for, as the daemon tells it.
struct BuildTurn<'a> {
    pr: &'a PullRequestRef,
    /// None where it waits for no build.
    wait: Result<Option<Wait>, Refusal>,
}

impl<'a> BuildTurn<'a> {
    /// Asks the daemon of `place` to build `sha` of `pr` first.
    fn asked(
        place: &crate::Company<'_>,
        pr: &'a PullRequestRef,
        sha: &Sha,
    ) -> BuildTurn<'a> {
        let head = Head {
            pr: pr.clone(),
            sha: sha.clone(),
        };
        let wait = place
            .daemon()
            .and_then(|daemon| Ok(ask::<MergeTurnRoute>(daemon, &head, ANSWER)?));
        BuildTurn { pr, wait }
    }
}

impl fmt::Display for BuildTurn<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let BuildTurn { pr, wait } = self;
        match wait {
            Ok(Some(wait)) => writeln!(f, "{pr}: {wait}"),
            Ok(None) => writeln!(
                f,
                "{pr}: its build has just ended, or the daemon has not read this commit yet"
            ),
            Err(why) => writeln!(f, "{pr}: its build comes in its usual turn: {why}"),
        }
    }
}

impl Command for MergeArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    /// It waits only on a message its merger has not read, which may say that the PR must not merge.
    fn passes(&self, item: &Item) -> bool {
        !matches!(item, Item::Unread { .. })
    }

    fn about(&self) -> Option<About> {
        Some(
            About::requests(self.url.iter().chain(&self.reverts))
                .lines(&self.re)
                .heeding(MergeArgs::HEEDED),
        )
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        if place.copy_folder().is_some() {
            return Err(Refusal::new(
                "a merge reads the company's own store, never a CO_STORE folder.",
            ));
        }
        let github = Arc::new(place.owners_github()?.with_reserve());
        let config = place.gated()?;
        let mut co = Company {
            config: &config,
            carry: Box::new(place.carry()?.map(Lent::anew)),
            ..place.acting(place.store(&checked)?)?
        };
        let out = &mut *ctx.out;
        self.act(&mut co, Post { place, out }, &github)?;
        Ok(ExitCode::SUCCESS)
    }
}

impl MergeArgs {
    /// The roles whose word may be that nothing merges, whichever request it names.
    const HEEDED: [&str; 3] = [MANAGER, TEAM_LEAD, SECURITY_AUDITOR];
    /// Which of a merge line and a link to leave out.
    const EITHER: &str = "a merge line names its pull request and head itself. Leave out the link and --at, or leave out \
                          --re and merge `co pr merge <PR link> --at <head>`";

    /// The merge line `word` names; a link is refused with what to leave out.
    fn line(word: &str) -> Result<MessageId, MergeLineError> {
        word.parse::<MessageId>()
            .map_err(|why| match word.parse::<PullRequestRef>() {
                Ok(_) => MergeLineError::Link,
                Err(_) => MergeLineError::Id(why),
            })
    }

    /// The merges asked, each once, `lines` holding the merge lines of the ids named, or those of the PR that the link names;
    /// and why an id gives none. A link merges as the line at its head says.
    pub fn requests(&self, lines: &[MergeLine]) -> (Vec<MergeRequest>, Vec<Refusal>) {
        let MergeArgs {
            url,
            at,
            joint,
            re,
            read,
            decision,
            reverts,
            mends: _,
        } = self;
        if !re.is_empty() && (url.is_some() || at.is_some()) {
            return (
                Vec::new(),
                vec![Refusal::new(format!("{}.", MergeArgs::EITHER))],
            );
        }
        if *joint && !re.is_empty() {
            let refusal = Refusal::new(
                "--joint goes with a PR link: a merge line carries the mark itself, sent as `co msg send <manager> \
                 --merge <PR link> --sha <head> --joint`. For a line sent without it: `co pr merge <PR link> --at <head> \
                 --joint`.",
            );
            return (Vec::new(), vec![refusal]);
        }
        let named = url.clone().zip(at.clone()).map(|(pr, sha)| MergeRequest {
            joint: *joint
                || lines
                    .iter()
                    .any(|line| line.joint && line.pr == pr && line.sha == sha.as_str()),
            pr,
            sha,
            unnamed: None,
            read: *read,
            decision: *decision,
            reverts: reverts.clone(),
        });
        let mut requests: Vec<MergeRequest> = named.into_iter().collect();
        let mut refused = Vec::new();
        for &id in re {
            let Some(line) = lines.iter().find(|line| line.id == id) else {
                refused.push(Refusal::new(format!(
                    "{id} is no merge line, or its PR merged already."
                )));
                continue;
            };
            let Ok(sha) = line.sha.parse() else {
                let (pr, sha) = (&line.pr, &line.sha);
                refused.push(Refusal::new(format!(
                    "{id} names no full commit of {pr}: {sha}. Merge it as `co pr merge {pr} --at <head>`."
                )));
                continue;
            };
            let request = MergeRequest {
                pr: line.pr.clone(),
                sha,
                joint: line.joint,
                unnamed: line.unnamed.clone(),
                read: *read,
                decision: *decision,
                reverts: reverts.clone(),
            };
            match requests.iter_mut().find(|same| same.is(&request)) {
                Some(same) => same.joined(request.unnamed),
                None => requests.push(request),
            }
        }
        (requests, refused)
    }

    /// Merges each PR asked in `co`, printing where each stood and the merges through `post`; refused with why each of
    /// the others did not merge. The daemon hears of each merge at once and answers its line.
    fn act(
        self,
        co: &mut Company<'_>,
        post: Post<'_, '_>,
        github: &Arc<Gh>,
    ) -> Result<(), Refusal> {
        if self.read.is_some() && self.re.len() > 1 {
            return Err(Refusal::new(
                "--read is for what one PR stopped on: name its merge line alone.",
            ));
        }
        if self.decision.is_some() && self.re.len() > 1 {
            return Err(Refusal::new(
                "--decision is the owner's yes to one PR: name its merge line alone.",
            ));
        }
        if self.mends.is_some() && self.re.len() > 1 {
            return Err(Refusal::new(
                "--mends is what one PR mends: name its merge line alone.",
            ));
        }
        let lines = match self.re.is_empty() {
            true => match (&self.url, self.joint) {
                (Some(pr), false) => {
                    let daemon = post.place.daemon();
                    let lines = daemon.and_then(|daemon| {
                        Ok(ask::<LastMergeLinesRoute>(daemon, pr, ANSWER)?)
                    });
                    lines.or_else(|why| {
                        post.out.print(format_args!(
                            "whether its merge line says --joint is not known: {why}\n"
                        ))?;
                        Ok::<_, Refusal>(Vec::new())
                    })?
                }
                (Some(_) | None, _) => Vec::new(),
            },
            false => ask::<MergeLinesRoute>(post.place.daemon()?, &self.re, ANSWER)?,
        };
        let (requests, mut refused) = self.requests(&lines);
        let Post { place, out } = post;
        let settings = Settings::of(co.build)?;
        let doers = CompanyDoers::installed(
            github,
            co.build,
            &settings,
            &place.records_home()?,
            &place.state_dir()?,
        )?
        .signed_by(place.app());
        let mains = place.mains().or_else(|why| {
            out.print(format_args!(
                "whether a main branch is red is not known: {why}\n"
            ))?;
            Ok::<_, Refusal>(Vec::new())
        })?;
        let checkout = place.main_checkout()?;
        let head = HeadCheck {
            repository: &REPOSITORY,
            checkout: &checkout,
            home: place.home()?,
            env: place.env(),
            staff: &OfPlace(place),
        };
        let by = Merging {
            github: &**github,
            acting: &doers,
            acts: Acts::installed(co.build)?,
            again: AskAgain::default(),
            trunk: Trunk {
                mains: &mains,
                mends: self.mends.as_deref(),
            },
            files: Some(&head),
        };
        // Ahead of every look: a merge may not go by an approval that an earlier run left.
        let left = LeftApprovals {
            acting: &doers,
            repos: by.acts.approves_as_owner(),
        };
        let tasks = co.store.as_ref().tasks()?.tasks;
        let mut unknown = Vec::new();
        for looked in left.take_back(&tasks) {
            out.print(&looked)?;
            if looked.taken.is_err() {
                unknown.push(looked.pr);
            }
        }
        let (unread, requests): (Vec<_>, Vec<_>) = requests
            .into_iter()
            .partition(|request| unknown.contains(&&request.pr));
        refused.extend(unread.iter().map(|request| {
            Refusal::new(format!(
                "{} is not merged while GitHub doesn't tell what approval stands there.",
                request.pr
            ))
        }));
        let out = RefCell::new(out);
        // What it says stops no merge, nor does a line that can't be written.
        let before = |request: &MergeRequest, how| {
            let landed = Landed {
                pr: request.pr.clone(),
                head: request.sha.clone(),
                how,
            };
            let given = place
                .daemon()
                .and_then(|daemon| Ok(ask::<GivenRoute>(daemon, &landed, ANSWER)?));
            let said = given.map_or_else(
                |why| format!("which open requests this merge gives a conflict is not known: {why}\n"),
                |given| given.to_string(),
            );
            let _ = out.borrow_mut().print(said);
        };
        for Attempt {
            request,
            state,
            merged,
            unread,
        } in co.merge(by, &requests, before)
        {
            let mut out = out.borrow_mut();
            if let Some(state) = state {
                out.print(state)?;
            }
            let MergeRequest { pr, sha, .. } = request;
            match merged {
                Ok(Merged {
                    method,
                    by,
                    unnamed,
                    yes,
                    approved,
                    trunk,
                    files,
                }) => {
                    for line in unnamed.into_iter().chain(files).chain(trunk) {
                        out.print(format_args!("{line}\n"))?;
                    }
                    let login =
                        by.map(|login| format!(", as {login}")).unwrap_or_default();
                    if approved {
                        out.print(format_args!(
                            "approved {pr} at {sha} from {OWNER}'s account\n"
                        ))?;
                    }
                    out.print(format_args!("merged {pr} at {sha} by {method}{login}\n"))?;
                    if let Some(yes) = yes {
                        out.print(format_args!("{yes}\n"))?;
                    }
                }
                Err(why) => {
                    refused.push(why);
                    if unread {
                        out.print(BuildTurn::asked(place, pr, sha))?;
                    }
                    continue;
                }
            }
            let news = GitHubEvent::merged(pr, sha);
            if let Err(e) = ask::<GitHubRoute>(place.daemon()?, &news, ANSWER) {
                out.print(format_args!(
                    "its merge line is answered once GitHub reports the merge: {e}\n"
                ))?;
            }
        }
        match refused.is_empty() {
            true => Ok(()),
            false => {
                let why: Vec<String> = refused.iter().map(Refusal::to_string).collect();
                Err(Refusal::new(why.join("\n")))
            }
        }
    }
}
