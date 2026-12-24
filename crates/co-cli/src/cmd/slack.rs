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

use self::members::{Drops, Forgets, Say};
use crate::{Checked, Command, Context};

pub mod handed;
pub mod members;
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
    /// Say something in the thread of a task that came from Slack: its team lead or the manager.
    Say(Say),
    /// Turn down a task from Slack that is not open yet, and tell its thread: the manager.
    #[command(name = "drop")]
    Drops(Drops),
    /// Delete a message's record and the application's answer to it: the manager.
    #[command(name = "forget")]
    Forgets(Forgets),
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
            SlackCommand::Say(_) | SlackCommand::Drops(_) | SlackCommand::Forgets(_) => QueueCheck::Resolve,
        }
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        match self {
            SlackCommand::Look(look) => look.run(ctx),
            SlackCommand::Say(say) => say.run(ctx),
            SlackCommand::Drops(drops) => drops.run(ctx),
            SlackCommand::Forgets(forgets) => forgets.run(ctx),
        }
    }
}

impl SlackLook {
    fn run(self, ctx: &mut Context<'_>) -> Result<ExitCode, Refusal> {
        let shelf = self.opened()?;
        let looks = ShelfLooks {
            shelf: &shelf,
            approvals: &ctx.company.config()?.approvals,
            runner: &System::default(),
            git: self.git,
            env: ctx.company.env().clone(),
            folder: self.shelf.parent().map(PathBuf::from).unwrap_or_default(),
        };
        Server::new(&looks)
            .serve(io::stdin().lock(), io::stdout().lock())
            .map_err(|e| Refusal::new(format!("the look-ups: {e}")))?;
        Ok(ExitCode::SUCCESS)
    }

    fn opened(&self) -> Result<Shelf, Refusal> {
        let refused = |why: &dyn Display| Refusal::new(format!("{}: {why}", self.shelf.display()));
        let text = fs::read(&self.shelf).map_err(|e| refused(&e))?;
        serde_json::from_slice(&text).map_err(|e| refused(&e))
    }
}
