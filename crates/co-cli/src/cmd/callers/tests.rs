//! `co callers tests`: the tests that a change can affect.

use std::fmt;

use clap::Args;
use co_callers::{
    Affected,
    Picked,
};
use co_core::{
    Refusal,
    ShortSha as _,
    System,
};

use super::followed::Change;
use crate::Context;

/// `co callers tests [<head or link>]`
#[derive(Debug, Args)]
pub struct TestsArgs {
    /// The change's last commit, or the link of a pull request, which is read in any folder.
    #[arg(default_value = "HEAD")]
    of: Change,
}

impl TestsArgs {
    pub(crate) fn text(&self, ctx: &Context<'_>) -> Result<String, Refusal> {
        let followed = self.of.followed(None, ctx)?;
        let (clone, runner) = (&followed.here.clone, System::default());
        for shelf in &followed.shelves {
            let picked = shelf.picked(
                clone,
                (&followed.base, &followed.head),
                &followed.head,
                &runner,
            )?;
            if let Some(affected) = picked {
                return Ok(Told(&affected).to_string());
            }
        }
        Err(Refusal::new(format!(
            "co callers: no commit of main at or before {} has a list of its tests",
            followed.base.short_sha()
        )))
    }
}

/// The tests as a reader sees them.
struct Told<'a>(&'a Affected);

impl fmt::Display for Told<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Told(affected) = self;
        let (head, since) = (affected.head.short_sha(), affected.since.short_sha());
        match &affected.picked {
            Picked::All(why) => {
                writeln!(
                    f,
                    "All {} tests, {head} against {since}: {why}.",
                    affected.known.len()
                )?;
            }
            Picked::Unlisted(what) => {
                writeln!(
                    f,
                    "Not known, {head} against {since}: {what}, and only the list of {head} tells which tests that affects. \
                     None is made yet."
                )?;
            }
            Picked::Some { tests, whole } => {
                writeln!(
                    f,
                    "{} of {} tests, {head} against {since}.",
                    tests.len(),
                    affected.known.len()
                )?;
                if !affected.recorded {
                    writeln!(
                        f,
                        "What each test runs is not recorded there: these are all that its code can reach."
                    )?;
                }
                whole.iter().try_for_each(|why| writeln!(f, "{why}"))?;
                for test in tests {
                    writeln!(f, "{} {}", test.program, test.name)?;
                }
            }
        }
        if !affected.unread.is_empty() {
            writeln!(
                f,
                "No code names these files, so a test that puts the path of one together as it runs is not among them: {}.",
                affected.unread.join(", ")
            )?;
        }
        for (file, name) in affected.left_out.keys() {
            writeln!(
                f,
                "Not known, since it is not compiled where the index was made: {name}, {file}."
            )?;
        }
        Ok(())
    }
}
