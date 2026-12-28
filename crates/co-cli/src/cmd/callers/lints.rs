//! `co callers lints`: what the lints find in what a change adds.

use clap::Args;
use co_core::{
    Ancestry as _,
    Refusal,
};
use co_watch::lints::HeadBuild;

use super::followed::{
    Change,
    Waits,
};
use crate::{
    Context,
    cmd::lints::Sought,
};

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
        let followed = self.of.followed(self.since.as_deref(), ctx)?;
        let clone = &followed.here.clone;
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
        let sought = Sought {
            asked: followed.asked(),
            touched: paths.collect(),
        };
        let rules = ctx.company.lint_rules()?;
        if !rules.ask() {
            return Ok("No lint is on: `build/lints.toml` turns them on.\n".to_owned());
        }
        if !sought.is_read(&rules) {
            return Ok("No lint reads a file that it changes.\n".to_owned());
        }
        let (shelf, waits) = followed.compared(ctx)?;
        let built = match waits {
            None => HeadBuild::Never,
            Some(Waits::Soon) => HeadBuild::Soon,
            Some(Waits::UnderWay) => HeadBuild::Pointed,
            Some(waits @ (Waits::Ended(_) | Waits::NoDaemon)) => {
                HeadBuild::Not(waits.to_string())
            }
        };
        let linted = sought.linted(&shelf, &rules, built).map_err(|why| {
            Refusal::new(format!(
                "co callers: the lints did not read {}: {why}",
                clone.display()
            ))
        })?;
        Ok(match linted.to_string() {
            says if says.is_empty() => {
                "The lints find nothing in what it adds.\n".to_owned()
            }
            says => says,
        })
    }
}
