//! `co word`: the owner's words from the page, looked up by their number.

use std::{
    fmt,
    io::Write,
    process::ExitCode,
};

use clap::{
    Args,
    Subcommand,
};
use co_core::{
    EveryLine,
    Refusal,
    WordId,
    WrittenOut,
    daemon::{
        Daemon,
        ask,
    },
};
use co_messages::{
    files::Described,
    queue::QueueCheck,
    word::{
        Said,
        ShowRoute,
    },
};

use super::msg::{
    ANSWER,
    Print as _,
};
use crate::{
    Checked,
    Command,
    Context,
};

/// `co word`'s subcommands.
#[derive(Debug, Subcommand)]
pub enum WordCommand {
    /// Print the owner's word of a number, from this Mac's own log. A number it doesn't hold is no word of the owner's.
    Show(WordShow),
}

/// `co word show`.
#[derive(Debug, Args)]
pub struct WordShow {
    /// The word, `W-…`.
    pub id: WordId,
}

impl Command for WordCommand {
    fn queue(&self) -> QueueCheck {
        match self {
            WordCommand::Show(_) => QueueCheck::Read,
        }
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        self.answer(ctx.company.daemon()?, ctx.out)
    }
}

impl WordCommand {
    /// Asks `daemon` and prints what it answers on `out`.
    pub fn answer(
        self,
        daemon: &dyn Daemon,
        out: &mut dyn Write,
    ) -> Result<ExitCode, Refusal> {
        let WordCommand::Show(WordShow { id }) = self;
        out.print(Shown(&ask::<ShowRoute>(daemon, &id, ANSWER)?))?;
        Ok(ExitCode::SUCCESS)
    }
}

/// A word as it prints: its number, moment and browser, its sentence, and which part of it the owner typed.
struct Shown<'a>(&'a Said);

impl fmt::Display for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Shown(said) = self;
        writeln!(
            f,
            "{} at {} from {}",
            said.id,
            said.at,
            WrittenOut(&said.browser)
        )?;
        for file in &said.files {
            writeln!(f, "with {}, sum {}", Described(file), file.sum)?;
        }
        let sentence = said.way.tell(&said.sentence);
        match said.typed() {
            Some(typed) => {
                write!(
                    f,
                    "{}typed by the owner:\n{}",
                    Quoted(&sentence),
                    Quoted(typed)
                )?;
                return Ok(());
            }
            None if said.word.is_none() => {
                writeln!(f, "with a form this co does not know:")?
            }
            None => writeln!(f, "pressed by the owner, in the program's words:")?,
        }
        write!(f, "{}", Quoted(&sentence))
    }
}

/// A text with `> ` before each line and each character a reader does not see written out.
pub(crate) struct Quoted<'a>(pub(crate) &'a str);

impl fmt::Display for Quoted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0
            .every_line()
            .into_iter()
            .try_for_each(|line| writeln!(f, "> {}", WrittenOut(line)))
    }
}
