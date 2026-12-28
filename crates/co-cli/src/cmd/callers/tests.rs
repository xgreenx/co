//! `co callers tests`: the tests that a change can affect.

use std::fmt;

use clap::Args;
use co_callers::{
    Affected,
    Asked,
    Picked,
};
use co_core::{
    Refusal,
    ShortSha as _,
    System,
};

use super::Here;
use crate::Context;

/// `co callers tests [<head>]`
#[derive(Debug, Args)]
pub struct TestsArgs {
    /// The change's last commit.
    #[arg(default_value = "HEAD")]
    head: String,
}

impl TestsArgs {
    pub(crate) fn text(&self, ctx: &Context<'_>) -> Result<String, Refusal> {
        let here = Here::now()?;
        let (base, head) = here.ends(&self.head, None)?;
        let asked = Asked {
            clone: &here.clone,
            base,
            head,
        };
        for shelf in here.shelves(ctx)? {
            if let Some(affected) = shelf.affected(&asked, &System::default())? {
                return Ok(Told(&affected).to_string());
            }
        }
        Err(here.no_index(&asked.head, ctx)?)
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
                    affected.all
                )?;
            }
            Picked::Some { tests, whole } => {
                writeln!(
                    f,
                    "{} of {} tests, {head} against {since}.",
                    tests.len(),
                    affected.all
                )?;
                whole.iter().try_for_each(|why| writeln!(f, "{why}"))?;
                for test in tests {
                    writeln!(f, "{} {}", test.program, test.name)?;
                }
            }
        }
        for (file, name) in &affected.left_out {
            writeln!(
                f,
                "Not known, since it is not compiled where the index was made: {name}, {file}."
            )?;
        }
        Ok(())
    }
}
