//! `co browser`: who is let onto the owner's page, asked of the store's daemon. A manager lets a browser in on the code
//! the owner typed, and takes one out.

use std::fmt;
use std::process::ExitCode;

use clap::{Args, Subcommand};
use co_core::Refusal;
use co_core::daemon::ask;
use co_messages::door::{
    AtTheDoor, BrowserIn, BrowserLabel, BrowserOut, DoorListRoute, EntryCode, LetIn, LetInRoute, PutOutRoute,
};
use co_messages::queue::QueueCheck;

use super::msg::{ANSWER, Print as _};
use crate::{Checked, Command, Context};

/// `co browser`'s subcommands.
#[derive(Debug, Subcommand)]
pub enum BrowserCommand {
    /// Print the browsers let onto the owner's page, and those that wait.
    List,
    /// Let in the browser that shows a code; the owner typed the code into your session.
    LetIn(BrowserLetIn),
    /// Take a browser out: it sees and presses nothing more.
    Out(BrowserPutOut),
}

/// `co browser let-in`.
#[derive(Debug, Args)]
pub struct BrowserLetIn {
    /// The code the browser shows, as `K7P4-Q2MX`.
    pub code: EntryCode,
    /// The name it gets, such as `Safari on the laptop`.
    #[arg(long)]
    pub name: BrowserLabel,
}

/// `co browser out`.
#[derive(Debug, Args)]
pub struct BrowserPutOut {
    /// The browser's name.
    pub name: BrowserLabel,
}

impl Command for BrowserCommand {
    fn queue(&self) -> QueueCheck {
        match self {
            BrowserCommand::LetIn(_) | BrowserCommand::Out(_) => QueueCheck::Resolve,
            BrowserCommand::List => QueueCheck::Read,
        }
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let daemon = ctx.company.daemon()?;
        match self {
            BrowserCommand::List => {
                let door = ask::<DoorListRoute>(daemon, &(), ANSWER)?;
                ctx.out.print(Door(&door))?;
            }
            BrowserCommand::LetIn(BrowserLetIn { code, name }) => {
                let browser = ask::<LetInRoute>(daemon, &LetIn { code, name }, ANSWER)?;
                ctx.out.print(format_args!(
                    "let in: {}\ntell the owner now, with what it says of itself and when it asked\n",
                    Inside(&browser)
                ))?;
            }
            BrowserCommand::Out(BrowserPutOut { name }) => {
                let browser = ask::<PutOutRoute>(daemon, &name, ANSWER)?;
                ctx.out.print(format_args!("out: {}\n", Inside(&browser)))?;
            }
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// The door as `co browser list` prints it.
struct Door<'a>(&'a AtTheDoor);

impl fmt::Display for Door<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let AtTheDoor { inside, waiting } = self.0;
        if inside.is_empty() && waiting.is_empty() {
            return writeln!(f, "no browser is let in, and none waits");
        }
        for browser in inside {
            writeln!(f, "- {}", Inside(browser))?;
        }
        for BrowserOut { knock, since } in waiting {
            writeln!(
                f,
                "- waits since {since}: says it is {} at {}; it comes in on the code the owner types",
                knock.browser, knock.device
            )?;
        }
        Ok(())
    }
}

/// A browser that is let in, on one line.
struct Inside<'a>(&'a BrowserIn);

impl fmt::Display for Inside<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let BrowserIn {
            name,
            knock,
            knocked,
            since,
            used,
        } = self.0;
        write!(
            f,
            "{name}, since {since}, last used {used}; it said it is {} at {}, and asked at {knocked}",
            knock.browser, knock.device
        )
    }
}
