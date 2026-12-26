//! `co pr push`: a reviewed commit that its author cannot push, such as one that changes a workflow, pushed by a manager
//! from the account gh is signed in as.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::Args;
use co_core::{Command as Run, CommandRunner as _, DecisionId, Done, Env, PushRef, Refusal, Sha, Subject, System};
use co_github::GitHub as _;
use co_messages::queue::QueueCheck;
use co_review::push::Shown;
use tempfile::TempDir;

use crate::cmd::msg::Print;
use crate::{Checked, Command, Context};

/// How long one call of git may take.
const CALL: Duration = Duration::from_secs(120);

/// Push a reviewed commit onto a branch of its repository, a manager alone: one its author cannot push, such as a
/// change of `.github/workflows`, from the account gh is signed in as. Its author asked for the push, and the last
/// verdict of each reviewer at that commit approves, a security auditor's among them; the author is not you. The
/// commit comes from `refs/heads/<branch>` of the author's clone and lands only as a fast-forward, never on the default
/// branch or one a ruleset or protection guards. The first call prints the change and its digest; a second that names
/// the digest in --seen pushes, then reads the branch back. A change that adds `secrets.`, `environment:`,
/// `id-token: write`, `contents: write`, `pull_request_target`, `workflow_run` or `inputs:` also needs --yes.
#[derive(Debug, Args)]
pub struct PushArgs {
    /// `push:<owner>/<repo>@<branch>`: where the commit lands.
    #[arg(value_parser = PushArgs::push)]
    push: PushRef,
    /// The commit, in full.
    #[arg(long)]
    sha: Sha,
    /// The author's clone, whose `refs/heads/<branch>` holds the commit.
    #[arg(long, value_name = "CLONE")]
    from: PathBuf,
    /// The digest the first call printed, once you read its change.
    #[arg(long, value_name = "DIGEST")]
    seen: Option<String>,
    /// The owner's recorded decision that holds for this push.
    #[arg(long, value_name = "DECISION")]
    yes: Option<DecisionId>,
}

impl Command for PushArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let github = place.github()?;
        let PushArgs {
            push,
            sha,
            from,
            seen,
            yes,
        } = self;
        push.refusal(&System::default())?;
        let trunk = github.repo_default_branch(&push.repo)?;
        if push.branch == trunk || github.guarded(&push.repo, &push.branch)? {
            return Err(Refusal::new(format!(
                "{push}: a reviewed push never lands on the default branch or a guarded one."
            )));
        }
        let author = place.reviewing(&github)?.pushable(&push, &sha, yes)?;
        let git = Pushing::new(&push)?;
        let fetched = git.fetch(&from, &push.branch)?;
        if fetched != sha {
            return Err(Refusal::new(format!(
                "refs/heads/{} of {} is at {fetched}, not {sha}.",
                push.branch,
                from.display()
            )));
        }
        let base = git.base(&push, &trunk, &sha)?;
        let shown = Shown {
            diff: git.git(&["diff", &base.to_string(), &sha.to_string()])?,
            base,
            head: sha.clone(),
        };
        let risky = shown.risky();
        if !risky.is_empty() && yes.is_none() {
            return Err(Refusal::new(format!(
                "the change adds {}: it also needs --yes, the owner's decision for this push.",
                risky.join(", ")
            )));
        }
        let digest = shown.digest();
        if seen.as_deref() != Some(digest.as_str()) {
            ctx.out.print(format!(
                "{}\nThe change of {author} from {} to {sha}. Read it, then push it with --seen {digest}.\n",
                shown.diff, shown.base
            ))?;
            return Ok(ExitCode::SUCCESS);
        }
        git.git(&[
            "push",
            "--quiet",
            &git.address,
            &format!("{sha}:refs/heads/{}", push.branch),
        ])?;
        match git.tip(&push.branch)? {
            Some(tip) if tip == sha => {}
            tip => {
                return Err(Refusal::new(format!(
                    "pushed, but GitHub shows {} at {}.",
                    push.branch,
                    tip.map_or_else(|| "no commit".to_owned(), |tip| tip.to_string())
                )));
            }
        }
        ctx.out.print(format!("Pushed {sha} of {author} onto {push}.\n"))?;
        Ok(ExitCode::SUCCESS)
    }
}

impl PushArgs {
    /// A push's subject, `push:<owner>/<repo>@<branch>`.
    fn push(text: &str) -> Result<PushRef, String> {
        match text.parse::<Subject>() {
            Ok(Subject::Push(push)) => Ok(push),
            Ok(_) => Err("name a push, push:<owner>/<repo>@<branch>".to_owned()),
            Err(error) => Err(error.to_string()),
        }
    }
}

/// An empty repository of its own where the commit is fetched, read and pushed: none of the author's settings or hooks
/// run there, and git asks gh alone for the password.
struct Pushing {
    folder: TempDir,
    env: Env,
    /// The repository's address on GitHub.
    address: String,
}

impl Pushing {
    /// A new one for `push`'s repository.
    fn new(push: &PushRef) -> Result<Pushing, Refusal> {
        let folder = TempDir::new().map_err(|e| Refusal::new(format!("no folder for the push: {e}")))?;
        let pushing = Pushing {
            folder,
            env: Env::current().real().without_tokens().own_git(),
            address: format!("https://github.com/{}.git", push.repo),
        };
        pushing.git(&["init", "--quiet", "--bare"])?;
        pushing.git(&["config", "credential.helper", "!gh auth git-credential"])?;
        Ok(pushing)
    }

    /// The commit `refs/heads/<branch>` of the clone `from` holds, fetched here.
    fn fetch(&self, from: &Path, branch: &str) -> Result<Sha, Refusal> {
        let from = from
            .to_str()
            .ok_or_else(|| Refusal::new("the clone's path is not UTF-8"))?;
        self.git(&["fetch", "--quiet", "--no-tags", from, &format!("refs/heads/{branch}")])?;
        self.commit("FETCH_HEAD")
    }

    /// Where the change starts: the commit `push`'s branch holds on GitHub, which `sha` has to hold, or where `sha`
    /// leaves `trunk` for a new branch.
    fn base(&self, push: &PushRef, trunk: &str, sha: &Sha) -> Result<Sha, Refusal> {
        if let Some(tip) = self.tip(&push.branch)? {
            let ancestor = self.run(&["merge-base", "--is-ancestor", &tip.to_string(), &sha.to_string()])?;
            return match ancestor.succeeded() {
                true => Ok(tip),
                false => Err(Refusal::new(format!(
                    "{sha} does not hold {tip}, where {push} stands: it lands only as a fast-forward."
                ))),
            };
        }
        let main = self
            .tip(trunk)?
            .ok_or_else(|| Refusal::new(format!("GitHub shows no {trunk}.")))?;
        let base = self.run(&["merge-base", &main.to_string(), &sha.to_string()])?;
        match base.succeeded() {
            true => self.commit(String::from_utf8_lossy(&base.stdout).trim()),
            false => Err(Refusal::new(format!(
                "the author's clone lacks {main}, where {trunk} stands: fetch it there first."
            ))),
        }
    }

    /// The commit at the end of `branch` on GitHub now; none without that branch.
    fn tip(&self, branch: &str) -> Result<Option<Sha>, Refusal> {
        let told = self.git(&["ls-remote", &self.address, &format!("refs/heads/{branch}")])?;
        let tip = told.split_whitespace().next();
        tip.map(|tip| tip.parse().map_err(|e| Refusal::new(format!("{branch}: {e}"))))
            .transpose()
    }

    /// The commit that `rev` names here.
    fn commit(&self, rev: &str) -> Result<Sha, Refusal> {
        let told = self.git(&["rev-parse", "--verify", &format!("{rev}^{{commit}}")])?;
        told.trim().parse().map_err(|e| Refusal::new(format!("{rev}: {e}")))
    }

    /// What git prints here, refused where it fails.
    fn git(&self, args: &[&str]) -> Result<String, Refusal> {
        let failed = |why: String| Refusal::new(format!("git {}: {why}", args.join(" ")));
        let done = self.run(args)?.checked().map_err(|e| failed(e.to_string()))?;
        String::from_utf8(done.stdout).map_err(|e| failed(e.to_string()))
    }

    /// git with `args` here, ended however it ended.
    fn run(&self, args: &[&str]) -> Result<Done, Refusal> {
        let git = Run::git(args, CALL).cwd(self.folder.path()).env(self.env.clone());
        System::default()
            .run(&git)
            .map_err(|e| Refusal::new(format!("git {}: {e}", args.join(" "))))
    }
}
