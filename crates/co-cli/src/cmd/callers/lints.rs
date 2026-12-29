//! `co callers lints`: what the lints find in what a change adds.

use std::{
    collections::BTreeSet,
    env,
};

use clap::Args;
use co_core::{
    Ancestry as _,
    PullRequestRef,
    Refusal,
};
use co_github::GitHub as _;
use co_lints::{
    Lint,
    LintRules,
    Linted,
};
use co_watch::lints::{
    HeadBuild,
    LintAsk,
    Linter,
};

use super::followed::{
    Change,
    Waits,
};
use crate::Context;

/// `co callers lints [<head or link>] [--since <base>]`
#[derive(Debug, Args)]
pub struct LintsArgs {
    /// The change's last commit, or the link of a pull request, which is read in any folder.
    #[arg(default_value = "HEAD")]
    of: Change,
    /// The commit it starts from, in place of where it left origin's main, or the base of the request.
    #[arg(long)]
    since: Option<String>,
}

impl LintsArgs {
    pub(crate) fn text(&self, ctx: &Context<'_>) -> Result<String, Refusal> {
        let rules = ctx.company.lint_rules()?;
        if !rules.ask() {
            return Ok("No lint is on: `build/lints.toml` turns them on.\n".to_owned());
        }
        let linted = match &self.of {
            Change::Commit(_) => self.in_clone(&rules, ctx)?,
            Change::Request(pr) => self.of_request(pr, ctx)?,
        };
        if linted.looks.is_empty() && linted.by_hand.is_empty() {
            return Ok("No lint reads a file that it changes.\n".to_owned());
        }
        let by_hand = linted.by_hand().unwrap_or_default();
        Ok(match format!("{linted}{by_hand}") {
            says if says.is_empty() => {
                "The lints find nothing in what it adds.\n".to_owned()
            }
            says => says,
        })
    }

    /// What the daemon says of `pr`, whose texts it reads itself. One from outside it reads from its own base alone.
    fn of_request(
        &self,
        pr: &PullRequestRef,
        ctx: &Context<'_>,
    ) -> Result<Linted, Refusal> {
        let from = Change::since(self.since.as_deref(), pr)?;
        let cwd = env::current_dir()
            .map_err(|error| Refusal::new(format!("co callers: {error}")))?;
        let github = ctx.company.github()?.with_reserve();
        let pull = github.pull_request(Some(&pr.to_string()), None, &cwd)?;
        let base = from.clone().or_else(|| pull.base_sha.clone());
        let linted = ctx.company.linted_at(&LintAsk {
            repo: pr.repo.clone(),
            base: base.ok_or_else(|| Change::no_start(pr))?,
            head: pull.head_sha,
            pr: Some(pr.clone()),
        })?;
        if !linted.origin.is_ours() && from.is_some() {
            return Err(Refusal::new(format!(
                "co callers: {pr} is not known to be ours, and the lints read such a request from its own base alone: ask \
                 without `--since`"
            )));
        }
        Ok(linted)
    }

    /// What the compiler's lints of `rules` find in the change of the reader's clone.
    fn in_clone(&self, rules: &LintRules, ctx: &Context<'_>) -> Result<Linted, Refusal> {
        let followed = self.of.followed(self.since.as_deref(), ctx)?;
        let ends = [followed.base.as_str(), followed.head.as_str()];
        let list = [
            "diff",
            "--name-only",
            "--no-renames",
            "-z",
            ends[0],
            ends[1],
            "--",
        ];
        let changed = followed.here.ran(&list)?.checked()?.stdout;
        let changed = String::from_utf8_lossy(&changed);
        let paths = changed.split('\0').filter(|path| !path.is_empty());
        let touched: BTreeSet<&str> = paths.collect();
        let reads = |lint: &Lint| touched.iter().any(|path| lint.reads_compiled(path));
        let is_built = rules.compiled().any(reads);
        let (shelf, waits) = match is_built {
            true => followed.compared(ctx)?,
            false => (followed.knowing(&followed.head)?.clone(), None),
        };
        let built = match waits {
            None => HeadBuild::Never,
            Some(Waits::Soon) => HeadBuild::Soon,
            Some(Waits::UnderWay) => HeadBuild::Pointed,
            Some(waits @ (Waits::Ended(_) | Waits::NoDaemon)) => {
                HeadBuild::Not(waits.to_string())
            }
        };
        let of = (&shelf, rules, &built);
        Ok(Linter::in_clone(of, &followed.asked(), &touched))
    }
}
