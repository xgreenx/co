//! `co pr push`: a reviewed commit that its author cannot push, such as one that changes a workflow, pushed by a manager
//! from the account gh is signed in as.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use clap::Args;
use co_core::{Command as Run, CommandRunner as _, DecisionId, Done, Env, PushRef, Refusal, Sha, Subject, System};
use co_github::GitHub as _;
use co_messages::queue::QueueCheck;
use co_review::company::Company;
use co_review::push::{Next, Shown};
use tempfile::TempDir;

use crate::cmd::msg::Print;
use crate::{Checked, Command, Context};

/// How long one call of git may take.
const CALL: Duration = Duration::from_secs(120);

/// Push a reviewed commit onto a branch of its repository: one its author cannot push, such as a change of
/// `.github/workflows`, from the account gh is signed in as, by an owner of `[gate.push]` in approvals.toml who is not
/// its author. Its author approves that commit, nobody asks for changes there, and others' approves meet the groups the
/// gate and the paths ask for, a security auditor's among them for a file below `.github/`. The commit comes from
/// `refs/heads/<branch>` of the author's clone and lands only as a fast-forward, never on the default branch or one a
/// ruleset or protection guards. The first call prints the change and its digest; a second that names the digest in
/// --seen pushes, then reads the branch back. A change is judged by all its lines: below `.github/`, a line other than a
/// blank one, a comment, a plain name or a pin that moves to a full commit also needs --decision. It stops while the
/// owner's stop of all work stands, and never reads a CO_STORE folder.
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
    /// The owner's recorded decision whose words name the commit or the push.
    #[arg(long)]
    decision: Option<DecisionId>,
}

impl Command for PushArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        if place.copy_folder().is_some() {
            return Err(Refusal::new(
                "a push reads the company's own store, never a CO_STORE folder.",
            ));
        }
        let github = place.github()?;
        let PushArgs {
            push,
            sha,
            from,
            seen,
            decision,
        } = self;
        push.refusal(&System::default())?;
        let trunk = github.repo_default_branch(&push.repo)?;
        if push.branch == trunk || github.guarded(&push.repo, &push.branch)? {
            return Err(Refusal::new(format!(
                "{push}: a reviewed push never lands on the default branch or a guarded one."
            )));
        }
        let git = Pushing::new(format!("https://github.com/{}.git", push.repo))?;
        let landing = Landing {
            from: &from,
            branch: &push.branch,
            trunk: &trunk,
            sha: &sha,
        };
        let Some(shown) = git.show(&landing)? else {
            ctx.out
                .print(format!("{push} stands at {sha} already: nothing to push.\n"))?;
            return Ok(ExitCode::SUCCESS);
        };
        // Who pushes and whose approves it needs, as origin/main holds the gate, like a merge.
        let config = place.gated()?;
        let reviewing = Company {
            config: &config,
            ..place.reviewing()?
        };
        let pushable = reviewing.pushable(&push, &sha, &shown.files(), decision)?;
        let told = || shown.told(&pushable.author, pushable.settles.as_deref(), decision.is_some());
        match shown.next(seen.as_deref(), decision.is_some()) {
            Next::Show => {
                ctx.out.print(told())?;
                return Ok(ExitCode::SUCCESS);
            }
            Next::Changed => {
                ctx.out.print(told())?;
                return Err(Refusal::new(
                    "nothing is pushed: --seen names another change than the one above.",
                ));
            }
            Next::Undecided(unsure) => {
                return Err(Refusal::new(format!(
                    "nothing is pushed: these lines also need --decision, the owner's decision that names the push:\n{}",
                    unsure.join("\n")
                )));
            }
            Next::Push => {}
        }
        git.push(&push.branch, &sha)?;
        ctx.out
            .print(format!("Pushed {sha} of {} onto {push}.\n", pushable.author))?;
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

    /// The change the landing brings, its commit fetched here; none where the branch stands at the commit already.
    /// Refused where the clone's branch holds another commit, and where the commit lands as no fast-forward.
    pub fn show(&self, landing: &Landing<'_>) -> Result<Option<Shown>, Refusal> {
        let Landing {
            from,
            branch,
            trunk,
            sha,
        } = *landing;
        let fetched = self.fetch(from, branch)?;
        if fetched != *sha {
            return Err(Refusal::new(format!(
                "refs/heads/{branch} of {} is at {fetched}, not {sha}.",
                from.display()
            )));
        }
        let base = self.base(branch, trunk, sha)?;
        if base == *sha {
            return Ok(None);
        }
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
        // Each file a commit between touches, a merge's own resolutions among them, and each the whole diff changes:
        // `--cc` leaves out a merge that keeps one side's older version. By the name git keeps, unquoted.
        let between = format!("{from_base}..{to}");
        let listed = self.git(&[
            "log",
            "--no-renames",
            "--cc",
            "--name-only",
            "-z",
            "--format=",
            &between,
        ])?;
        let changed = self.git(&["diff", "--no-renames", "--name-only", "-z", &from_base, &to])?;
        let mut names: Vec<String> = [listed, changed]
            .iter()
            .flat_map(|listed| listed.split('\0'))
            .map(|name| name.trim_start_matches('\n'))
            .filter(|name| !name.is_empty())
            .map(str::to_owned)
            .collect();
        names.sort();
        names.dedup();
        let commits = self.git(&["log", "--format=%h %s", &between])?;
        Ok(Some(Shown {
            diff: self.git(&diff)?,
            names,
            commits: commits.lines().map(str::to_owned).collect(),
            base,
            head: sha.clone(),
        }))
    }

    /// Pushes `sha`, which [`Pushing::show`] fetched, onto `branch` without force, then reads the branch back.
    pub fn push(&self, branch: &str, sha: &Sha) -> Result<(), Refusal> {
        self.git(&["push", "--quiet", &self.address, &format!("{sha}:refs/heads/{branch}")])?;
        match self.tip(branch)? {
            Some(tip) if tip == *sha => Ok(()),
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
