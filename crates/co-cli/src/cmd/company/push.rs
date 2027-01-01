//! `co pr push`: a reviewed commit that its author cannot push, such as one that changes a workflow, pushed by a manager
//! from the account gh is signed in as.

use std::{
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
    time::Duration,
};

use clap::Args;
use co_core::{
    Ancestry as _,
    Build,
    DecisionId,
    Env,
    Fork,
    Holds,
    PushRef,
    Refusal,
    Sha,
    Subject,
    System,
};
use co_github::{
    FetchLogin,
    GitHub,
};
use co_messages::queue::QueueCheck;
use co_review::{
    company::Company as Reviewing,
    push::{
        Next,
        Shown,
    },
};
use co_store::store::ReadStore;
use tempfile::TempDir;

use crate::{
    Checked,
    Command,
    Company,
    Context,
    cmd::{
        doers::{
            FetchesAs as _,
            GH_HELPER,
        },
        msg::Print,
    },
    git_in::GitIn,
};

/// How long one call of git may take.
const CALL: Duration = Duration::from_secs(120);

/// Push a reviewed commit onto a branch of its repository: one its author cannot push, such as a change of
/// `.github/workflows`, from the account gh is signed in as, by an owner of `[gate.push]` in approvals.toml who is not
/// its author. Its author approves that commit, nobody asks for changes there, and others' approves meet the groups the
/// gate and the paths ask for. The commit comes from `refs/heads/<branch>` of the author's clone and lands only as a
/// fast-forward, never on the default branch or one a ruleset or protection guards. The first call prints the change and its digest; a second that names the digest in
/// --seen pushes, then reads the branch back. Any member of the task may make the first call: it prints the change, each
/// commit's own change of a file below `.github/` that several touch, and what the push still lacks. A file below
/// `.github/` needs the approve its row of `[[gate.push.asked]]` asks for, a security auditor's that carries
/// `not-critical`: the change does not affect production, and the workflow may run with the repository's secrets once
/// it is pushed. That approve is at this commit, from a member who neither pushes nor asked for it; without it, or
/// without a row, the file needs --decision: the owner's, which names the commit or the push, or which an architect and a
/// security auditor, such members too, each name in their approve of it, `--checks covers:P-…`. It stops while the owner's stop of all work stands, and never reads a
/// CO_STORE folder.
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
    /// The owner's recorded decision: one whose words name the commit or the push, or one that an architect and a
    /// security auditor each name in their approve of the commit, `--checks covers:P-…`. The push then lands on their
    /// word that the decision's words cover the change, not on one that it affects no production.
    #[arg(long)]
    decision: Option<DecisionId>,
}

impl Command for PushArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Forward
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let place = &ctx.company;
        let github = place.github()?;
        let login = self.signs_in(place.build());
        let PushArgs {
            push,
            sha,
            from,
            seen,
            decision,
        } = self;
        let trunk = PushArgs::trunk(place, &push, &github)?;
        let git = Pushing::new(format!("https://github.com/{}.git", push.repo), &login)?;
        let landing = Landing {
            from: &from,
            branch: &push.branch,
            trunk: &trunk,
            sha: &sha,
        };
        let Some(shown) = git.show(&landing)? else {
            ctx.out.print(format!(
                "{push} stands at {sha} already: nothing to push.\n"
            ))?;
            return Ok(ExitCode::SUCCESS);
        };
        // Who pushes and whose approves it needs, as origin/main holds the gate, like a merge.
        let config = place.gated()?;
        let reviewing = Reviewing {
            config: &config,
            ..place.reviewing()?
        };
        let standing = reviewing.push_standing(&push, &sha, &shown.files(), decision)?;
        match shown.next(seen.as_deref()) {
            Next::Show => {
                ctx.out.print(shown.told(&standing))?;
                return Ok(ExitCode::SUCCESS);
            }
            Next::Changed => {
                ctx.out.print(shown.told(&standing))?;
                return Err(Refusal::new(
                    "nothing is pushed: --seen names another change than the one above.",
                ));
            }
            Next::Push if !standing.missing.is_empty() => {
                return Err(Refusal::new(format!(
                    "nothing is pushed, it lacks:\n- {}",
                    standing.missing.join("\n- ")
                )));
            }
            Next::Push => {}
        }
        place
            .judging(place.store(&checked)?)?
            .push_let_go(&push, &sha, &shown.base)?;
        git.push(&push.branch, &sha)?;
        ctx.out.print(format!(
            "Pushed {sha} of {} onto {push}.\n",
            standing.author
        ))?;
        Ok(ExitCode::SUCCESS)
    }
}

impl PushArgs {
    /// Who signs in for git: as for any other fetch of a member's command while the change is only shown, and gh's own
    /// login, which the push's owner alone reaches, once `--seen` asks for the push.
    pub fn signs_in(&self, build: &Build) -> FetchLogin {
        match self.seen {
            None => build.fetches_as(),
            Some(_) => FetchLogin::Helper(GH_HELPER.to_owned()),
        }
    }

    /// The default branch of the push's repository, before anything is fetched. Refused on a copy of the store, and
    /// where the push would land on that branch, on one a ruleset or protection guards, or on one git keeps for itself.
    pub fn trunk(
        place: &Company<'_>,
        push: &PushRef,
        github: &impl GitHub,
    ) -> Result<String, Refusal> {
        if place.copy_folder().is_some() {
            return Err(Refusal::new(
                "a push reads the company's own store, never a CO_STORE folder.",
            ));
        }
        push.refusal(&System::default())?;
        ReadStore::is_not_on(&push.repo, &push.branch)?;
        let trunk = github.repo_default_branch(&push.repo)?;
        if push.branch == trunk || github.guarded(&push.repo, &push.branch)? {
            return Err(Refusal::new(format!(
                "{push}: a reviewed push never lands on the default branch or a guarded one."
            )));
        }
        Ok(trunk)
    }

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
/// run there, and git asks one helper alone for the password.
pub struct Pushing {
    folder: TempDir,
    env: Env,
    /// The repository's address.
    address: String,
}

impl Pushing {
    /// A new one for the repository at `address`, where `login` signs in.
    pub fn new(address: String, login: &FetchLogin) -> Result<Pushing, Refusal> {
        let folder = TempDir::new()
            .map_err(|e| Refusal::new(format!("no folder for the push: {e}")))?;
        let pushing = Pushing {
            folder,
            env: Env::current().real().without_tokens().own_git(),
            address,
        };
        pushing.git(&["init", "--quiet", "--bare"])?;
        if let FetchLogin::Helper(helper) = login {
            pushing.git(&["config", "credential.helper", helper])?;
            // The App's helper gives a token for one repository, which git names only with this.
            pushing.git(&["config", "credential.useHttpPath", "true"])?;
        }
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
        // Whole ids: git shortens them by the number of objects it holds, and the digest is of this text.
        let diff = [
            "diff",
            "--full-index",
            "--no-renames",
            "--text",
            "--no-ext-diff",
            "--no-textconv",
            &from_base,
            &to,
        ];
        // Each file a commit between touches, a merge's own resolutions among them, each commit's after its full name,
        // and each the whole diff changes: `--cc` leaves out a merge that keeps one side's older version. By the name
        // git keeps, unquoted; a file's name holds any sign but NUL.
        let between = format!("{from_base}..{to}");
        let full = self.git(&["log", "--format=%H", &between])?;
        let full: Vec<&str> = full.lines().collect();
        let listed = self.git(&[
            "log",
            "--no-renames",
            "--cc",
            "--name-only",
            "-z",
            "--format=%H",
            &between,
        ])?;
        let mut each: Vec<Vec<&str>> = Vec::new();
        for name in Pushing::names(&listed) {
            match (full.contains(&name), each.last_mut()) {
                (true, _) => each.push(Vec::new()),
                (false, Some(touched)) => touched.push(name),
                (false, None) => {}
            }
        }
        let changed =
            self.git(&["diff", "--no-renames", "--name-only", "-z", &from_base, &to])?;
        let mut names: Vec<String> = each
            .iter()
            .flatten()
            .chain(&Pushing::names(&changed))
            .map(|name| (*name).to_owned())
            .collect();
        names.sort();
        names.dedup();
        // The diff shows a file's last version alone: one that several commits touch below `.github/` is shown in each.
        let retouched: Vec<&str> = names
            .iter()
            .map(String::as_str)
            .filter(|name| name.starts_with(".github/"))
            .filter(|name| {
                each.iter().filter(|touched| touched.contains(name)).count() > 1
            })
            .collect();
        let between_diffs = match retouched.is_empty() {
            true => String::new(),
            false => {
                let mut log = vec![
                    "log",
                    "--patch",
                    "--full-index",
                    "--no-renames",
                    "--cc",
                    "--text",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--format=commit %h %s",
                    &between,
                    "--",
                ];
                log.extend(&retouched);
                self.git(&log)?
            }
        };
        let commits = self.git(&["log", "--format=%h %s", &between])?;
        Ok(Some(Shown {
            diff: self.git(&diff)?,
            commits: commits.lines().map(str::to_owned).collect(),
            between: between_diffs,
            names,
            base,
            head: sha.clone(),
        }))
    }

    /// The names in `listed`, as `-z` separates them.
    fn names(listed: &str) -> Vec<&str> {
        listed
            .split('\0')
            .map(|name| name.trim_start_matches('\n'))
            .filter(|name| !name.is_empty())
            .collect()
    }

    /// Pushes `sha`, which [`Pushing::show`] fetched, onto `branch` without force, then reads the branch back.
    pub fn push(&self, branch: &str, sha: &Sha) -> Result<(), Refusal> {
        self.git(&[
            "push",
            "--quiet",
            &self.address,
            &format!("{sha}:refs/heads/{branch}"),
        ])?;
        match self.here().tip(&self.address, branch)? {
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
        self.fetch_from(folder, branch)
    }

    /// The commit that `refs/heads/<branch>` of the repository at `address` holds, fetched here.
    fn fetch_from(&self, address: &str, branch: &str) -> Result<Sha, Refusal> {
        let branch = format!("refs/heads/{branch}");
        self.git(&["fetch", "--quiet", "--no-tags", "--", address, &branch])?;
        self.here().commit("FETCH_HEAD")
    }

    /// Where the change starts: the commit `branch` holds at the address, which `sha` has to hold, or where `sha`
    /// leaves `trunk` for a new branch.
    fn base(&self, branch: &str, trunk: &str, sha: &Sha) -> Result<Sha, Refusal> {
        if let Some(tip) = self.here().tip(&self.address, branch)? {
            return match self.here().holds(sha.as_str(), tip.as_str())? {
                Holds::Yes => Ok(tip),
                Holds::No | Holds::NotHere => Err(Refusal::new(format!(
                    "{sha} does not hold {tip}, where {branch} stands: it lands only as a fast-forward."
                ))),
            };
        }
        // The author's branch holds the trunk only as it stood where the branch was made.
        let main = self.fetch_from(&self.address, trunk)?;
        match self.here().fork(main.as_str(), sha.as_str())? {
            Fork::At(base) => self.here().commit(&base),
            Fork::Apart | Fork::NotHere => Err(Refusal::new(format!(
                "{sha} shares no commit with {trunk} of {}.",
                self.address
            ))),
        }
    }

    /// What git prints here, refused where it fails.
    fn git(&self, args: &[&str]) -> Result<String, Refusal> {
        self.here().git(args)
    }

    /// git in the repository.
    fn here(&self) -> GitIn<'_> {
        GitIn::of(self.folder.path(), &self.env).within(CALL)
    }
}
