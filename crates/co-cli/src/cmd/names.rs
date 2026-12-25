//! `names`: the search for the company in what strangers may read.

use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::Subcommand;
use co_command::names::Names;
use co_core::Refusal;
use co_messages::queue::QueueCheck;

use crate::{Checked, Command, Context};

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

impl NamesArgs {
    /// What to do where something is found.
    fn way(&self) -> &'static str {
        match self {
            NamesArgs::Push { .. } => {
                "nothing was sent: what is pushed there is public. Change the commit itself, a later one does not hide it"
            }
            NamesArgs::Text => "this text would be public. Say it without the word, the id or the credential",
            NamesArgs::Tree { .. } => "a word or an id above belongs in the company's own settings or records",
        }
    }
}

impl Command for NamesArgs {
    /// git's hook and the gh shim run it on what they send, whoever sends it.
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(self, ctx: &mut Context<'_>, _checked: Checked<Self>) -> Result<ExitCode, Refusal> {
        let company = &ctx.company;
        let names = Names::of(company.build(), company.home()?, company.env().clone())?;
        let input = || {
            let mut text = Vec::new();
            io::stdin()
                .read_to_end(&mut text)
                .map_err(|e| Refusal::new(format!("nothing was searched: standard input: {e}")))?;
            Ok::<_, Refusal>(String::from_utf8_lossy(&text).into_owned())
        };
        let finds = match &self {
            NamesArgs::Push { remote } => names.push(Path::new("."), remote, &input()?)?,
            NamesArgs::Text => names.text(&input()?),
            NamesArgs::Tree { folder } => names.tree(folder)?,
        };
        if finds.is_empty() {
            return Ok(ExitCode::SUCCESS);
        }
        let mut said = format!("{}\n{finds}", self.way());
        for (word, instead) in names.instead(&finds) {
            said.push_str(&format!("In place of `{word}` write {instead}.\n"));
        }
        if finds.address() {
            said.push_str("A contributor's commit goes in by their own request, or is made anew here.\n");
        }
        Err(Refusal::new(said.trim_end()))
    }
}
