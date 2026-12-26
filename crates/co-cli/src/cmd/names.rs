//! `names`: the search for the company in what strangers may read.

use std::{
    io::{
        self,
        Read as _,
    },
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
};

use clap::Subcommand;
use co_command::names::{
    Going,
    Names,
};
use co_core::Refusal;
use co_messages::queue::QueueCheck;

use crate::{
    Checked,
    Command,
    Context,
};

/// `co names`: exits 0 when nothing is found, else prints where each name, id or credential stands.
#[derive(Debug, Subcommand)]
pub enum NamesArgs {
    /// What a push sends, from git's `pre-push` hook, whose lines come on standard input.
    Push {
        /// The remote, as git names it to its hook.
        remote: String,
    },
    /// A text on standard input, such as a pull request's title and body.
    Text,
    /// The files of a folder, but for a build's own.
    Tree {
        /// The folder.
        folder: PathBuf,
    },
}

impl Command for NamesArgs {
    /// git's hook and the gh shim run it on what they send, whoever sends it.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let company = &ctx.company;
        let names = Names::of(company.build(), company.home()?, company.env().clone())?;
        let input = || {
            let mut text = Vec::new();
            io::stdin().read_to_end(&mut text).map_err(|e| {
                Refusal::new(format!("nothing was searched: standard input: {e}"))
            })?;
            Ok::<_, Refusal>(String::from_utf8_lossy(&text).into_owned())
        };
        let (finds, going) = match &self {
            NamesArgs::Push { remote } => (
                names.push(Path::new("."), remote, &input()?)?,
                Going::Pushed,
            ),
            NamesArgs::Text => (names.text(&input()?), Going::Said),
            NamesArgs::Tree { folder } => (names.tree(folder)?, Going::Kept),
        };
        match finds.is_empty() {
            true => Ok(ExitCode::SUCCESS),
            false => Err(Refusal::new(names.told(&finds, going))),
        }
    }
}
