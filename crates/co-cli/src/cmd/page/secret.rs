//! `co page secret`: the page's secret at a provider goes from the owner's hand into its file.

use std::{
    fmt::Display,
    io::{
        self,
        IsTerminal as _,
        Write,
    },
    path::PathBuf,
    process::ExitCode,
};

use clap::Args;
use co_core::{
    Home,
    ProviderId,
    Refusal,
};
use co_messages::door::PageSecret;
use rustix::termios::{
    LocalModes,
    OptionalActions,
    tcgetattr,
    tcsetattr,
};

use crate::cmd::msg::Print as _;

/// `co page secret`.
#[derive(Debug, Args)]
pub struct PageSecretAt {
    /// The provider's name in `page.toml`.
    pub provider: ProviderId,
}

impl PageSecretAt {
    /// The page's secret at each provider that vouches for the owner's accounts, in a file of the provider's name.
    pub(crate) fn folder(home: &Home) -> PathBuf {
        home.path().join(".config/co/page")
    }

    /// Asks for the secret at the terminal and keeps it, in place of an earlier one.
    pub(crate) fn keep(
        &self,
        home: &Home,
        out: &mut dyn Write,
    ) -> Result<ExitCode, Refusal> {
        let refused =
            |error: &dyn Display| Refusal::new(format!("co page secret: {error}"));
        let provider = self.provider.as_str();
        let secret: PageSecret =
            typed(&format_args!("The page's secret at {provider}"), out)
                .map_err(|error| refused(&error))?
                .parse()
                .map_err(|error| refused(&error))?;
        secret
            .keep(&PageSecretAt::folder(home), &self.provider)
            .map_err(|error| refused(&error))?;
        out.print(format_args!(
            "kept: the page shows it to {provider} alone\n"
        ))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// The secret somebody types at the terminal when asked for `what`; nothing shows it.
pub(crate) fn typed(what: &dyn Display, out: &mut dyn Write) -> Result<String, Refusal> {
    if !io::stdin().is_terminal() {
        return Err(Refusal::new(
            "type it in a terminal: what a program hands on stands in more places",
        ));
    }
    out.print(format_args!(
        "{what}, which does not show as you paste it: "
    ))?;
    let line =
        unshown().map_err(|error| Refusal::new(format!("the terminal: {error}")))?;
    out.print("\n")?;
    Ok(line)
}

/// A line typed at the terminal, which does not show it.
fn unshown() -> io::Result<String> {
    let stdin = io::stdin();
    let before = tcgetattr(&stdin)?;
    let mut quiet = before.clone();
    quiet.local_modes.remove(LocalModes::ECHO);
    tcsetattr(&stdin, OptionalActions::Flush, &quiet)?;
    let mut line = String::new();
    let read = stdin.read_line(&mut line);
    tcsetattr(&stdin, OptionalActions::Flush, &before)?;
    read.map(|_| line)
}
