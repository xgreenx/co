//! The last turn of a member about to rest. The end of a command that its chat runs in the background would wake it, so
//! it is asked to end each first.

use std::{
    fmt,
    sync::Arc,
};

use co_core::Refusal;
use co_messages::{
    envelope::{
        AnsweredBy,
        Kind,
    },
    members::KeptStaff,
};
use co_store::{
    roster::{
        Change,
        Roster,
    },
    store::Store,
};

use crate::{
    Company,
    cmd::{
        daemon::{
            exchanging::ChatProcesses,
            hearing::StoreHearing,
        },
        hook::longrun::InBackground,
    },
};

/// A member about to rest whose chat runs commands in its background.
pub(crate) struct LastTurn {
    name: String,
    session: String,
    commands: Vec<InBackground>,
    /// Whether it rests already: an ask would wait for the end of that rest.
    rests: bool,
}

impl LastTurn {
    /// Those whom `lines` puts to rest, as `roster` stands before them; none whose chat runs no command.
    pub(crate) fn before(
        lines: &[Change],
        roster: &Roster,
        company: &Company<'_>,
        store: &Store,
    ) -> Result<Vec<LastTurn>, Refusal> {
        let home = company.records_home()?;
        let staff = Arc::new(KeptStaff::of(Arc::clone(store.reading())));
        let chats = ChatProcesses {
            hearing: Arc::new(StoreHearing::of(&home, staff, company.clock())),
            home,
        };
        let mut last_turns = Vec::new();
        for line in lines {
            let Change::Rest(rest) = line else {
                continue;
            };
            let member = roster.on_staff(&rest.name)?;
            // A chat whose process does not say what it runs names nothing to end.
            let commands = chats.behind(&member.session)?.unwrap_or_default();
            if !commands.is_empty() {
                last_turns.push(LastTurn {
                    name: member.name.clone(),
                    session: member.session.clone(),
                    commands: commands
                        .into_iter()
                        .map(|one| LastTurn::loggable(one, company))
                        .collect(),
                    rests: roster.rest_of(&member.name).is_some(),
                });
            }
        }
        Ok(last_turns)
    }

    /// The same command, without its line where that holds a credential.
    fn loggable(one: InBackground, company: &Company<'_>) -> InBackground {
        // The whole line is read: of a credential that a cut leaves in part nothing would tell.
        match company.loggable(&one.command, "the command holds") {
            Ok(()) => one,
            Err(_) => InBackground {
                command: "one that holds a credential".to_owned(),
                ..one
            },
        }
    }

    /// Asks the member to end them. Sent before its rest is written, the ask is of what the member still ends.
    pub(crate) fn ask(&self, company: &Company<'_>) -> Result<(), Refusal> {
        if self.rests {
            return Ok(());
        }
        let text = format!(
            "**You rest once your work in hand is done, and what your chat runs in its background would wake you.** End each \
             of these now, and start no other:\n{}\nIf somebody needs what one waits for, \
             say so in your answer.",
            self.list()
        );
        company.tell(&self.session, text, Kind::Ask(AnsweredBy::Words))?;
        Ok(())
    }

    /// The commands, a line each.
    fn list(&self) -> String {
        let lines: Vec<String> =
            self.commands.iter().map(InBackground::to_string).collect();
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
