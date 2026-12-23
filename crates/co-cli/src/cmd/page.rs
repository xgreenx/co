//! `co page`: the server of the owner's page.

use std::fmt;
use std::process::ExitCode;

use clap::Args;
use co_core::Refusal;
use co_messages::queue::QueueCheck;
use co_web::Server;

use super::listening::Listening;
use crate::{Checked, Command, Company, Context};

/// `co page`.
#[derive(Debug, Args)]
pub struct PageArgs {}

impl Command for PageArgs {
    fn queue(&self) -> QueueCheck {
        // A server launchd starts, which waits on no one's queue.
        QueueCheck::Read
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        ctx.company.page()
    }
}

impl Company<'_> {
    /// Serves the owner's page until accepting fails, on a socket beside the daemon's.
    fn page(&self) -> Result<ExitCode, Refusal> {
        let refused = |why: &dyn fmt::Display| Refusal::new(format!("co page: {why}"));
        let site = self
            .build()
            .site()
            .map_err(|e| refused(&e))?
            .ok_or_else(|| refused(&"page.toml has no [site], so nobody is the page's owner"))?;
        let listening = Listening {
            command: "co page",
            another: "another server",
            socket: self.page_socket()?,
        };
        let listener = listening.bind_private()?;
        tracing::info!(host = %site.host, socket = %listening.socket.display(), "co page: listening");
        let stopped = Server::new(site, self.socket()?.clone()).serve(&listener);
        Err(refused(&format!("{}: {stopped}", listening.socket.display())))
    }
}
