//! `co slack`: the company's application in Slack.

use std::{
    fmt::Display,
    fs,
    io,
    path::PathBuf,
    process::ExitCode,
};

use clap::{
    Args,
    Subcommand,
};
use co_core::{
    Refusal,
    System,
};
use co_messages::queue::QueueCheck;
use co_reader::{
    Server,
    Shelf,
    ShelfLooks,
};

use self::{
    application::Application,
    key::SlackKeys,
    members::{
        Drops,
        Finishes,
        Forgets,
        Say,
        Threads,
    },
    try_answers::TriesAnswers,
};
use crate::{
    Checked,
    Command,
    Context,
    cmd::update::Job,
};

pub mod answer;
pub mod application;
pub mod context;
pub mod handed;
pub mod key;
pub mod members;
pub mod merged;
pub mod news;
pub mod posted;
pub mod questions;
pub mod released;
pub mod shelf;
pub mod site;
pub mod tasks;
pub mod try_answers;

/// `co slack`.
#[derive(Debug, Args)]
#[command(args_conflicts_with_subcommands = true, arg_required_else_help = true)]
pub struct SlackArgs {
    /// Run the application, which reaches the team through this socket alone: launchd starts it.
    #[arg(long, value_name = "SOCKET")]
    door: Option<PathBuf>,
    /// What a member or the owner does; without one, it runs the application.
    #[command(subcommand)]
    act: Option<SlackCommand>,
}

/// `co slack`'s subcommands.
#[derive(Debug, Subcommand)]
pub enum SlackCommand {
    /// Serve an answer's look-ups on standard input and output, as its session's tool server.
    #[command(hide = true)]
    Look(SlackLook),
    /// Take the application's two tokens and its API key from the owner, who types them in a terminal; nothing shows them.
    Key,
    /// Put the questions of a file to the application's answerer, as somebody in a channel would, and print what it says. It
    /// answers from what serves now, on your own sign-in to Claude. Slack, the team and the record hear nothing of it.
    #[command(name = "ask")]
    TriesAnswers(TriesAnswers),
    /// Say something in the thread of a task that came from Slack: its team lead or the manager. Or answer a question from
    /// Slack: the manager, who first sees who will read it.
    Say(Say),
    /// End a task from Slack that is done and was never opened, and tell its thread: the manager.
    #[command(name = "done")]
    Finishes(Finishes),
    /// Turn down a task from Slack that is not open yet, or a question, and tell its thread: the manager.
    #[command(name = "drop")]
    Drops(Drops),
    /// Print what was said before a task or a question from Slack. The words of whom the settings leave out are counted, and
    /// an assistant reads them too, with each file of the message and the place where it lies.
    #[command(name = "thread")]
    Threads(Threads),
    /// Delete a message's record and the application's answer to it: the manager. What was said before a later message goes
    /// too: in its own thread where that is known, else in each of the conversation that had begun by then, and for a day in
    /// new ones. A copy that a later message passed on goes where Slack named its source, and what was said of it stays;
    /// any other copy goes only when that later message is forgotten too.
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

impl Command for SlackArgs {
    /// The application waits on no one's queue: launchd starts it.
    fn queue(&self) -> QueueCheck {
        match self.act {
            None
            | Some(
                SlackCommand::Look(_)
                | SlackCommand::Key
                | SlackCommand::TriesAnswers(_)
                | SlackCommand::Threads(_),
            ) => QueueCheck::Read,
            Some(
                SlackCommand::Say(_)
                | SlackCommand::Finishes(_)
                | SlackCommand::Drops(_)
                | SlackCommand::Forgets(_),
            ) => QueueCheck::Resolve,
        }
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        match (self.act, self.door) {
            (Some(SlackCommand::Look(look)), _) => look.run(ctx),
            (Some(SlackCommand::Key), _) => SlackKeys::renew(ctx),
            (Some(SlackCommand::TriesAnswers(tries)), _) => tries.run(ctx),
            (Some(SlackCommand::Say(say)), _) => say.run(ctx),
            (Some(SlackCommand::Finishes(finishes)), _) => finishes.run(ctx),
            (Some(SlackCommand::Drops(drops)), _) => drops.run(ctx),
            (Some(SlackCommand::Threads(threads)), _) => threads.run(ctx),
            (Some(SlackCommand::Forgets(forgets)), _) => forgets.run(ctx),
            (None, Some(door)) => {
                Job::Slack.begin(ctx.company.build());
                Err(Application::of(ctx)?.run(door))
            }
            (None, None) => Err(Refusal::new(
                "co slack: --door names the socket of the team's door",
            )),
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
        let refused =
            |why: &dyn Display| Refusal::new(format!("{}: {why}", self.shelf.display()));
        let text = fs::read(&self.shelf).map_err(|e| refused(&e))?;
        serde_json::from_slice(&text).map_err(|e| refused(&e))
    }
}
