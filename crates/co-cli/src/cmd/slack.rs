//! `co slack`: the company's application in Slack.

use std::fmt::Display;
use std::fs;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use co_core::{Refusal, System};
use co_messages::queue::QueueCheck;
use co_reader::{Server, Shelf, ShelfLooks};

use crate::{Checked, Command, Context};

pub mod handed;
pub mod merged;
pub mod news;
pub mod shelf;
pub mod tasks;

/// `co slack`'s subcommands.
#[derive(Debug, Subcommand)]
pub enum SlackCommand {
    /// Serve an answer's look-ups on standard input and output, as its session's tool server.
    #[command(hide = true)]
    Look(SlackLook),
}

/// `co slack look`.
#[derive(Debug, Args)]
pub struct SlackLook {
    /// The git program that reads the sources.
    #[arg(long, value_name = "PROGRAM")]
    git: PathBuf,
    /// The file that says what the answer may draw on.
    shelf: PathBuf,
}

impl Command for SlackCommand {
    fn queue(&self) -> QueueCheck {
        match self {
            SlackCommand::Look(_) => QueueCheck::Read,
        }
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let SlackCommand::Look(look) = self;
        let shelf = look.opened()?;
        let looks = ShelfLooks {
            shelf: &shelf,
            approvals: &ctx.company.config()?.approvals,
            runner: &System::default(),
            git: look.git,
            env: ctx.company.env().clone(),
            folder: look.shelf.parent().map(PathBuf::from).unwrap_or_default(),
        };
        Server::new(&looks)
            .serve(io::stdin().lock(), io::stdout().lock())
            .map_err(|e| Refusal::new(format!("the look-ups: {e}")))?;
        Ok(ExitCode::SUCCESS)
    }
}

impl SlackLook {
    fn opened(&self) -> Result<Shelf, Refusal> {
        let refused = |why: &dyn Display| Refusal::new(format!("{}: {why}", self.shelf.display()));
        let text = fs::read(&self.shelf).map_err(|e| refused(&e))?;
        serde_json::from_slice(&text).map_err(|e| refused(&e))
    }
}
