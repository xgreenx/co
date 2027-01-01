//! `co pr design`: the draft request in which a row is designed before anybody writes its code.

use std::{
    fmt,
    io::Write,
    path::Path,
    process::ExitCode,
    time::Duration,
};

use clap::Args;
use co_core::{
    Env,
    PrState,
    PullRequestRef,
    Refusal,
};
use co_github::GitHub;
use co_messages::queue::QueueCheck;
use co_review::{
    company::Company as Desk,
    design::{
        Asked,
        Design,
    },
};
use co_store::order::Subtask;

use crate::{
    Checked,
    Command,
    Company,
    Context,
    about::About,
    cmd::{
        msg::Print,
        update::live::{
            CompanyRequests,
            Offer,
            Requests,
        },
    },
    git_in::{
        CHECKED,
        GitIn,
    },
};

/// Where the folder of a design keeps the branch that it goes into.
const BASE: &str = "refs/co/base";

/// Open the design of a row (team lead, manager): a draft request with the row's goal alone in it, in the repository
/// whose path rule in routing.toml names `designs/**`. `co` calls one free architect, who writes it. Once it is ready three
/// others read it to prove it wrong: another architect, a developer, and a security auditor or the role that `--role` names.
/// Run again after it stopped halfway, it goes on.
#[derive(Debug, Args)]
pub struct DesignArgs {
    /// The row, such as T-0001/Menu.
    pub(crate) row: Subtask,
    #[command(flatten)]
    pub(crate) who: WhoReads,
}

/// Who has a part in a design, beside those whom `co` calls by itself.
#[derive(Clone, Debug, Default, Args)]
pub struct WhoReads {
    /// Of a row that shares a format with another program: the role that reads its design for that one.
    #[arg(long, value_name = "role")]
    pub(crate) role: Option<String>,
    /// A member who is to have no part in the design, such as one who read an earlier one; once for each.
    #[arg(long, value_name = "member")]
    pub(crate) without: Vec<String>,
}

impl WhoReads {
    /// Whether it names nobody.
    pub(crate) fn is_empty(&self) -> bool {
        self.role.is_none() && self.without.is_empty()
    }

    /// What is asked of a design by it.
    pub(crate) fn asked(&self) -> Asked<'_> {
        Asked {
            role: self.role.as_deref(),
            without: &self.without,
        }
    }
}

impl fmt::Display for WhoReads {
    /// As it was typed, behind a space each.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if let Some(role) = &self.role {
            write!(f, " --role {role}")?;
        }
        self.without
            .iter()
            .try_for_each(|member| write!(f, " --without {member}"))
    }
}

impl Command for DesignArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn about(&self) -> Option<About> {
        Some(
            About::requests([])
                .rows([&self.row.row])
                .within(&self.row.task),
        )
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let mut co = place.judging(place.store(&checked)?)?;
        self.opens(place, &mut co, &mut *ctx.out)?;
        Ok(ExitCode::SUCCESS)
    }
}

impl DesignArgs {
    /// Opens the design through `co`, and prints whom it calls.
    pub(crate) fn opens(
        self,
        place: &Company<'_>,
        co: &mut Desk<'_>,
        out: &mut dyn Write,
    ) -> Result<(), Refusal> {
        let DesignArgs { row, who } = self;
        let github = place.github()?.with_reserve();
        let design = co.design(&row, who.asked())?;
        let folder = tempfile::tempdir()
            .map_err(|e| Refusal::new(format!("a folder for the design: {e}")))?;
        let requests = CompanyRequests {
            main: folder.path(),
            env: place.env(),
        };
        let repo = &design.repository;
        let opener = Opener {
            design: &design,
            folder: folder.path(),
            env: place.env(),
            address: format!("https://github.com/{repo}.git"),
            github: &github,
            requests: &requests,
            within: CHECKED,
        };
        let pr = opener.opened()?;
        co.opens_design(&design, &pr)?;
        out.print(format_args!(
            "{pr} is the design of {row}; `co` calls an architect to write it. Once it is ready these read it: {}\n`co pr state \
             {pr}` shows who has which.\n",
            design.readers.join(", ")
        ))
    }
}

/// What opens the request of a design.
pub struct Opener<'a> {
    /// The design.
    pub design: &'a Design,
    /// An empty folder.
    pub folder: &'a Path,
    /// The environment git runs with.
    pub env: &'a Env,
    /// Where the repository of the designs is.
    pub address: String,
    /// Where an open request is found.
    pub github: &'a dyn GitHub,
    /// What tells who sees the repository, and opens one.
    pub requests: &'a dyn Requests,
    /// How long its push may take, which waits for the checks of its commit where it has some.
    pub within: Duration,
}

impl Opener<'_> {
    /// The open request of the design, which a call that stopped halfway may have left; else a new one. Refused, before
    /// anything is pushed, where strangers see the repository, and where the branch holds more than the goal while no
    /// request of it is open.
    pub fn opened(&self) -> Result<PullRequestRef, Refusal> {
        let (design, repo) = (self.design, &self.design.repository);
        let visibility = self.requests.visibility(repo)?;
        if !["private", "internal"].contains(&visibility.as_str()) {
            return Err(Refusal::new(format!(
                "{repo} is {visibility}, so strangers would read the design: a private repository holds them"
            )));
        }
        let branch = design.branch();
        let main = self.github.repo_default_branch(repo)?;
        let main = format!("+refs/heads/{main}:{BASE}");
        let here = GitIn::of(self.folder, self.env);
        here.git(&["init", "--quiet"])?;
        here.git(&["remote", "add", "origin", &self.address])?;
        if here.tip("origin", &branch)?.is_some() {
            let found = self
                .github
                .pull_request(Some(&branch), Some(repo), self.folder);
            // Without one, the call before ended right after it pushed the branch.
            if let Ok(found) = found
                && found.state == PrState::Open
            {
                return Ok(found.reference);
            }
            here.git(&[
                "fetch",
                "--quiet",
                "--depth=2",
                "--filter=blob:none",
                "origin",
                &format!("+refs/heads/{branch}:refs/heads/{branch}"),
                &main,
            ])?;
            if !self.is_goal_alone(&here, &branch)? {
                return Err(Refusal::new(format!(
                    "the branch {branch} of {repo} holds another design than this goal alone, and GitHub shows no open request \
                     of it: open that request again, or delete the branch and ask once more"
                )));
            }
        } else {
            here.git(&[
                "fetch",
                "--quiet",
                "--depth=1",
                "--filter=blob:none",
                "origin",
                &main,
            ])?;
            self.push(&here, &branch)?;
        }
        // The call that opens it looks at the branch and the files of the folder.
        here.git(&["symbolic-ref", "HEAD", &format!("refs/heads/{branch}")])?;
        self.requests.open(&Offer {
            repo,
            branch: &branch,
            title: &design.title(),
            body: &format!(
                "The goal of {} and, once it is ready, its design.",
                design.row
            ),
        })
    }

    /// Whether the last commit of `branch` adds the goal and nothing else, as [`Opener::push`] makes it.
    fn is_goal_alone(&self, here: &GitIn<'_>, branch: &str) -> Result<bool, Refusal> {
        let blob = here.fed(&["hash-object", "--stdin"], &self.design.goal)?;
        let added =
            here.git(&["diff-tree", "-r", "--no-commit-id", "--no-renames", branch])?;
        let none = "0".repeat(blob.trim().len());
        let goal = format!(
            ":000000 100644 {none} {} A\t{}",
            blob.trim(),
            self.design.file()
        );
        Ok(added.trim() == goal)
    }

    /// Makes the commit with the goal on main and pushes it as `branch`.
    fn push(&self, here: &GitIn<'_>, branch: &str) -> Result<(), Refusal> {
        let file = self.design.file();
        let made = here.fed(&["hash-object", "-w", "--stdin"], &self.design.goal)?;
        here.git(&["read-tree", BASE])?;
        let entry = format!("100644,{},{file}", made.trim());
        here.git(&["update-index", "--add", "--cacheinfo", &entry])?;
        // The other files' contents stay with the remote.
        let tree = here.git(&["write-tree", "--missing-ok"])?;
        let who = here.git(&["var", "GIT_COMMITTER_IDENT"])?;
        let who = who.split_inclusive('>').next().unwrap_or_default();
        let message = format!("{}\n\nSigned-off-by: {who}\n", self.design.title());
        let commit = here.fed(&["commit-tree", tree.trim(), "-p", BASE], &message)?;
        let branch = format!("refs/heads/{branch}");
        here.git(&["update-ref", &branch, commit.trim()])?;
        GitIn::of(here.folder, here.env)
            .within(self.within)
            .git(&["push", "--quiet", "origin", &format!("{branch}:{branch}")])
            .map(drop)
    }
}
