//! The main checkout as the commands that bring a version or a page live read and write it: with git, and against the
//! company's own address.

use std::path::Path;
use std::time::Duration;

use co_core::{Command, CommandRunner as _, Done, Env, GitDir, ORIGIN_MAIN, Refusal, Repo, Sha, System};
use co_github::FetchesMain as _;

use crate::main_head::MainHead;

/// How long one call of git may take.
const CALL: Duration = Duration::from_secs(60);

/// The main checkout.
pub(crate) struct MainGit<'a> {
    /// Its folder.
    pub(crate) main: &'a Path,
    /// The environment git runs with.
    pub(crate) env: &'a Env,
}

impl MainGit<'_> {
    /// The repository that its origin names.
    pub(crate) fn repository(&self) -> Result<Repo, Refusal> {
        let ours = GitDir::of(self.main).and_then(|git| git.origin());
        ours.ok_or_else(|| Refusal::new("the main checkout's origin is no repository on GitHub"))
    }

    /// The commit of origin's main after a fetch now.
    pub(crate) fn fetched(&self) -> Result<Sha, Refusal> {
        let address = self.address()?;
        let fetch = [
            "fetch",
            "--quiet",
            &address,
            "+refs/heads/main:refs/remotes/origin/main",
        ];
        self.main.fetches_main(|| self.git(&fetch).map(drop))?;
        self.commit(ORIGIN_MAIN)
    }

    /// The commit that `rev` names in the main checkout.
    pub(crate) fn commit(&self, rev: &str) -> Result<Sha, Refusal> {
        let told = self.git(&["rev-parse", "--verify", &format!("{rev}^{{commit}}")])?;
        told.trim().parse().map_err(|e| Refusal::new(format!("{rev}: {e}")))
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

    /// Where the main checkout's pushes and fetches go: the company's address, checked against its settings.
    pub(crate) fn address(&self) -> Result<String, Refusal> {
        MainHead::address(self.main, self.env)
    }

    pub(crate) fn git(&self, args: &[&str]) -> Result<String, Refusal> {
        self.fed(args, "")
    }

    /// What git prints in the main checkout, given `input`.
    pub(crate) fn fed(&self, args: &[&str], input: &str) -> Result<String, Refusal> {
        let git = Command::git(args, CALL)
            .cwd(self.main)
            .env(self.env.clone())
            .input(input);
        let failed = |why: String| Refusal::new(format!("git {}: {why}", args.join(" ")));
        let done = System::default().run(&git).and_then(Done::checked);
        String::from_utf8(done.map_err(|e| failed(e.to_string()))?.stdout).map_err(|e| failed(e.to_string()))
    }
}
