//! git in one folder, as the commands run it there: the main checkout, a checkout or a history that an update makes, or
//! the repository of a push.

use std::{
    path::Path,
    time::Duration,
};

use co_core::{
    Ancestry,
    Command,
    CommandRunner as _,
    Done,
    Env,
    GitDir,
    Refusal,
    Repo,
    RunError,
    Sha,
    System,
    company::{
        ORIGIN_MAIN,
        main_fetched,
        main_ref,
        remote,
    },
};
use co_github::FetchesMain as _;
use co_store::origin::Origin;

/// How long one call of git may take.
const CALL: Duration = Duration::from_secs(60);
/// How long a push whose commit is checked first is waited for. The checks go on after it.
pub(crate) const CHECKED: Duration = Duration::from_secs(2 * 60 * 60);

/// git in one folder.
pub(crate) struct GitIn<'a> {
    /// The folder.
    pub(crate) folder: &'a Path,
    /// The environment git runs with.
    pub(crate) env: &'a Env,
    /// How long one call may take.
    within: Duration,
}

impl<'a> GitIn<'a> {
    /// git in `folder`, run with `env`.
    pub(crate) fn of(folder: &'a Path, env: &'a Env) -> GitIn<'a> {
        GitIn {
            folder,
            env,
            within: CALL,
        }
    }

    /// The same, each call given up on past `within`.
    pub(crate) fn within(self, within: Duration) -> GitIn<'a> {
        GitIn { within, ..self }
    }

    /// The repository that the folder's origin names.
    pub(crate) fn repository(&self) -> Result<Repo, Refusal> {
        let ours = GitDir::of(self.folder).and_then(|git| git.github_origin());
        ours.ok_or_else(|| {
            Refusal::new("the main checkout's origin is no repository on GitHub")
        })
    }

    /// The commit of origin's main after a fetch now, from the company's address; in a company without a remote that of the
    /// folder's own main.
    pub(crate) fn fetched(&self) -> Result<Sha, Refusal> {
        if !remote() {
            return self.commit(main_ref());
        }
        let address = self.address()?;
        let fetch = ["fetch", "--quiet", &address, &main_fetched()];
        self.folder.fetches_main(|| self.git(&fetch).map(drop))?;
        self.commit(&ORIGIN_MAIN)
    }

    /// The commit that `rev` names in the folder.
    pub(crate) fn commit(&self, rev: &str) -> Result<Sha, Refusal> {
        let told = self.git(&["rev-parse", "--verify", &format!("{rev}^{{commit}}")])?;
        told.trim()
            .parse()
            .map_err(|e| Refusal::new(format!("{rev}: {e}")))
    }

    /// The commit at the end of `branch` of `remote` now; none without that branch.
    pub(crate) fn tip(&self, remote: &str, branch: &str) -> Result<Option<Sha>, Refusal> {
        let told = self.git(&["ls-remote", remote, &format!("refs/heads/{branch}")])?;
        let tip = told.split_whitespace().next();
        tip.map(|tip| {
            tip.parse()
                .map_err(|e| Refusal::new(format!("{remote}, {branch}: {e}")))
        })
        .transpose()
    }

    /// Where the folder's pushes and fetches go: the company's address, where its `origin` names the same repository and
    /// none of git's settings sends the address elsewhere. Refused in a company without a remote.
    pub(crate) fn address(&self) -> Result<String, Refusal> {
        let company = Origin::company(self.env).ok_or_else(|| {
            Refusal::new(
                "the company's settings name no repository on GitHub, so nothing is fetched or pushed",
            )
        })?;
        let address = company.of_checkout(|args| self.ended(args, ""))?;
        Ok(address.to_owned())
    }

    /// What git prints for `args`, refused where it fails.
    pub(crate) fn git(&self, args: &[&str]) -> Result<String, Refusal> {
        self.fed(args, "")
    }

    /// The same, given `input`.
    pub(crate) fn fed(&self, args: &[&str], input: &str) -> Result<String, Refusal> {
        let failed = |why: String| Refusal::new(format!("git {}: {why}", args.join(" ")));
        let done = self
            .ended(args, input)?
            .checked()
            .map_err(|e| failed(e.to_string()))?;
        String::from_utf8(done.stdout).map_err(|e| failed(e.to_string()))
    }

    /// git with `args` and `input`, ended however it ended.
    pub(crate) fn ended(&self, args: &[&str], input: &str) -> Result<Done, Refusal> {
        self.runs(args, input)
            .map_err(|e| Refusal::new(format!("git {}: {e}", args.join(" "))))
    }

    fn runs(&self, args: &[&str], input: &str) -> Result<Done, RunError> {
        let git = Command::git(args, self.within)
            .cwd(self.folder)
            .env(self.env.clone())
            .input(input);
        System::default().run(&git)
    }
}

impl Ancestry for GitIn<'_> {
    fn ran(&self, args: &[&str]) -> Result<Done, RunError> {
        self.runs(args, "")
    }
}
