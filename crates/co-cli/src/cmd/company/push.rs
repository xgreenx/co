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
        let git = Pushing::new(format!("https://github.com/{}.git", push.repo))?;
        let landing = Landing {
            from: &from,
            branch: &push.branch,
            trunk: &trunk,
            sha: &sha,
            seen: seen.as_deref(),
            decided: yes.is_some(),
        };
        let told = match git.land(&landing)? {
            Landed::Shown(shown) => format!(
                "{}\nThe change of {author} from {} to {sha}. Read it, then push it with --seen {}.\n",
                shown.diff,
                shown.base,
                shown.digest()
            ),
            Landed::Pushed => format!("Pushed {sha} of {author} onto {push}.\n"),
        };
        ctx.out.print(told)?;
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

/// What a push lands: the commit from a branch of the author's clone, onto the same branch of the repository.
#[derive(Debug)]
pub struct Landing<'a> {
    /// The author's clone, relative to this process's folder or absolute.
    pub from: &'a Path,
    /// The branch, of the clone and of the repository.
    pub branch: &'a str,
    /// The repository's default branch, where a new branch starts from.
    pub trunk: &'a str,
    /// The commit.
    pub sha: &'a Sha,
    /// The digest of the change that the person who pushes read.
    pub seen: Option<&'a str>,
    /// Whether the owner's decision for this push holds, which lets lines through that no rule knows as harmless.
    pub decided: bool,
}

/// What a landing did.
#[derive(Debug, PartialEq, Eq)]
pub enum Landed {
    /// Nothing yet: here is the change, whose digest a call that pushes names.
    Shown(Shown),
    /// The commit stands at the end of the branch.
    Pushed,
}

/// An empty repository of its own where the commit is fetched, read and pushed: none of the author's settings or hooks
/// run there, and git asks gh alone for the password.
pub struct Pushing {
    folder: TempDir,
    env: Env,
    /// The repository's address.
    address: String,
}

impl Pushing {
    /// A new one for the repository at `address`.
    pub fn new(address: String) -> Result<Pushing, Refusal> {
        let folder = TempDir::new().map_err(|e| Refusal::new(format!("no folder for the push: {e}")))?;
        let pushing = Pushing {
            folder,
            env: Env::current().real().without_tokens().own_git(),
            address,
        };
        pushing.git(&["init", "--quiet", "--bare"])?;
        pushing.git(&["config", "credential.helper", "!gh auth git-credential"])?;
        Ok(pushing)
    }

    /// Fetches the commit, then shows its change, or pushes it where `seen` names that change's digest and reads the
    /// branch back. Refused where the clone's branch holds another commit, where it lands as no fast-forward, and where
    /// the change holds a line under `.github/` that no rule knows as harmless and nothing is decided.
    pub fn land(&self, landing: &Landing<'_>) -> Result<Landed, Refusal> {
        let Landing {
            from,
            branch,
            trunk,
            sha,
            seen,
            decided,
        } = *landing;
        let fetched = self.fetch(from, branch)?;
        if fetched != *sha {
            return Err(Refusal::new(format!(
                "refs/heads/{branch} of {} is at {fetched}, not {sha}.",
                from.display()
            )));
        }
        let base = self.base(branch, trunk, sha)?;
        let (from_base, to) = (base.to_string(), sha.to_string());
        let diff = [
            "diff",
            "--no-renames",
            "--text",
            "--no-ext-diff",
            "--no-textconv",
            &from_base,
            &to,
        ];
        let shown = Shown {
            diff: self.git(&diff)?,
            base,
            head: sha.clone(),
        };
        let unsure = shown.unsure();
        if !unsure.is_empty() && !decided {
            return Err(Refusal::new(format!(
                "these lines are of no kind known to be harmless, so the push also needs --yes, the owner's decision \
                 naming it:\n{}",
                unsure.join("\n")
            )));
        }
        if seen != Some(shown.digest().as_str()) {
            return Ok(Landed::Shown(shown));
        }
        self.git(&["push", "--quiet", &self.address, &format!("{sha}:refs/heads/{branch}")])?;
        match self.tip(branch)? {
            Some(tip) if tip == *sha => Ok(Landed::Pushed),
            tip => Err(Refusal::new(format!(
                "pushed, but {branch} is at {}.",
                tip.map_or_else(|| "no commit".to_owned(), |tip| tip.to_string())
            ))),
        }
    }

    /// The commit `refs/heads/<branch>` of the clone `from` holds, fetched here. `from` has to be a folder, so that it
    /// never reads as one of git's options.
    fn fetch(&self, from: &Path, branch: &str) -> Result<Sha, Refusal> {
        let folder = from
            .canonicalize()
            .ok()
            .filter(|folder| folder.is_dir())
            .ok_or_else(|| Refusal::new(format!("{} is no folder.", from.display())))?;
        let folder = folder
            .to_str()
            .ok_or_else(|| Refusal::new("the clone's path is not UTF-8"))?;
        self.git(&[
            "fetch",
            "--quiet",
            "--no-tags",
            "--",
            folder,
            &format!("refs/heads/{branch}"),
        ])?;
        self.commit("FETCH_HEAD")
    }

    /// Where the change starts: the commit `branch` holds at the address, which `sha` has to hold, or where `sha`
    /// leaves `trunk` for a new branch.
    fn base(&self, branch: &str, trunk: &str, sha: &Sha) -> Result<Sha, Refusal> {
        if let Some(tip) = self.tip(branch)? {
            let ancestor = self.run(&["merge-base", "--is-ancestor", &tip.to_string(), &sha.to_string()])?;
            return match ancestor.succeeded() {
                true => Ok(tip),
                false => Err(Refusal::new(format!(
                    "{sha} does not hold {tip}, where {branch} stands: it lands only as a fast-forward."
                ))),
            };
        }
        let main = self
            .tip(trunk)?
            .ok_or_else(|| Refusal::new(format!("{} has no {trunk}.", self.address)))?;
        let base = self.run(&["merge-base", &main.to_string(), &sha.to_string()])?;
        match base.succeeded() {
            true => self.commit(String::from_utf8_lossy(&base.stdout).trim()),
            false => Err(Refusal::new(format!(
                "the author's clone lacks {main}, where {trunk} stands: fetch it there first."
            ))),
        }
    }
    /// The commit at the end of `branch` at the address now; none without that branch.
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
