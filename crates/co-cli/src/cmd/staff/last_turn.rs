//! The last turn of a member about to rest. The end of a command that its chat runs in the background would wake it, so
//! it is asked to end each first.

use std::fmt;

use co_core::{
    Home,
    Refusal,
};
use co_messages::envelope::{
    AnsweredBy,
    Kind,
};
use co_store::roster::{
    Change,
    Roster,
};

use crate::{
    Company,
    cmd::hook::longrun::LongRuns,
};

/// A member about to rest whose chat runs commands in its background.
pub(super) struct LastTurn {
    name: String,
    session: String,
    /// Each command as a text names it.
    commands: Vec<String>,
    /// Whether it rests already: an ask would wait for the end of that rest.
    rests: bool,
}

impl LastTurn {
    /// Those whom `lines` puts to rest, as `roster` stands before them; none whose chat runs no command.
    pub(super) fn before(
        lines: &[Change],
        roster: &Roster,
        company: &Company<'_>,
    ) -> Result<Vec<LastTurn>, Refusal> {
        let home = company.records_home()?;
        let mut last_turns = Vec::new();
        for line in lines {
            let Change::Rest(rest) = line else {
                continue;
            };
            let member = roster.on_staff(&rest.name)?;
            let commands = LastTurn::commands(&member.session, &home, company)?;
            if !commands.is_empty() {
                last_turns.push(LastTurn {
                    name: member.name.clone(),
                    session: member.session.clone(),
                    commands,
                    rests: roster.rest_of(&member.name).is_some(),
                });
            }
        }
        Ok(last_turns)
    }

    /// What the chat of `session` runs in its background.
    fn commands(
        session: &str,
        home: &Home,
        company: &Company<'_>,
    ) -> Result<Vec<String>, Refusal> {
        let running = LongRuns::of_chat(home, session)?;
        let named = running.iter().map(|behind| {
            // The whole line is read: of a credential that the cut leaves in part nothing would tell.
            match company.loggable(&behind.command, "the command holds") {
                Ok(()) => format!("`{}`", behind.named()),
                Err(_) => {
                    let start = behind.start.strftime("%H:%MZ");
                    format!("one that holds a credential, started at {start}")
                }
            }
        });
        Ok(named.collect())
    }

    /// Asks the member to end them. Sent before its rest is written, the ask is of what the member still ends.
    pub(super) fn ask(&self, company: &Company<'_>) -> Result<(), Refusal> {
        if self.rests {
            return Ok(());
        }
        let text = format!(
            "**You rest once your work in hand is done, and what your chat runs in its background would wake you.** End each \
             of these now with TaskStop, and start no other, no Monitor either:\n{}\nIf somebody needs what one waits for, \
             say so in your answer.",
            self.list()
        );
        company.tell(&self.session, text, Kind::Ask(AnsweredBy::Words))?;
        Ok(())
    }

    /// The commands, a line each.
    fn list(&self) -> String {
        let lines: Vec<String> =
            self.commands.iter().map(|one| format!("- {one}")).collect();
        lines.join("\n")
    }
}

impl fmt::Display for LastTurn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let LastTurn { name, rests, .. } = self;
        let told = match rests {
            true => format!(
                "it rests already and was not asked to end them: `co staff rest {name} --end`, then put it to rest again"
            ),
            false => "it is asked to end them first".to_owned(),
        };
        writeln!(
            f,
            "the chat of {name} runs commands in its background, and the end of each wakes it; {told}:\n{}",
            self.list()
        )
    }
}
