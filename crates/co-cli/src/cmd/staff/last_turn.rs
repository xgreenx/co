//! The last turn of a member about to rest. The end of a command that its chat runs in the background would wake it, so
//! it is asked to end each first.

use std::fmt;

use co_core::{
    Refusal,
    SessionRecord,
    SessionRecords,
};
use co_messages::envelope::{
    AnsweredBy,
    Kind,
};
use co_store::{
    action::{
        Act,
        Action,
        Endings,
    },
    roster::{
        Change,
        Roster,
    },
};

use crate::{
    Company,
    cmd::hook::longrun::{
        InBackground,
        LongRuns,
    },
};

/// A member about to rest whose chat runs commands in its background.
pub(crate) struct LastTurn {
    name: String,
    /// Where its chat reads the ask.
    at: Option<Action>,
    /// None where they do not read.
    commands: Option<Vec<InBackground>>,
}

impl LastTurn {
    /// Those whom `lines` puts to rest, as `roster` stands before them; none whose chat runs no command. One whose commands do not
    /// read is among them, and rests all the same. One that rests already
    /// would read an ask at the end of its rest: the end of its next turn names its commands.
    pub(crate) fn before(
        lines: &[Change],
        roster: &Roster,
        company: &Company<'_>,
    ) -> Result<Vec<LastTurn>, Refusal> {
        let home = company.records_home()?;
        let records = SessionRecords(home.claude_sessions()).all()?.0;
        let mut last_turns = Vec::new();
        for line in lines {
            let Change::Rest(rest) = line else {
                continue;
            };
            let member = roster.on_staff(&rest.name)?;
            if roster.rest_of(&member.name).is_some() {
                continue;
            }
            let session = &member.session;
            let live: Vec<SessionRecord> = records
                .iter()
                .filter(|record| record.runs_for(session) && record.alive())
                .cloned()
                .collect();
            let left = roster.running.get(session);
            let left = left
                .map(|running| running.ended.clone())
                .unwrap_or_default();
            let commands = match LongRuns::of_chat(&home, (session, &live), &left) {
                // A chat whose process does not say what it runs names nothing to end.
                Ok(commands) => Some(commands.unwrap_or_default()),
                Err(error) => {
                    tracing::warn!(%error, member = member.name, "what runs in the background of a chat was not read");
                    None
                }
            };
            if commands
                .as_ref()
                .is_none_or(|commands| !commands.is_empty())
            {
                let loggable = |commands: Vec<InBackground>| {
                    let commands = commands.into_iter();
                    commands
                        .map(|one| LastTurn::loggable(one, company))
                        .collect()
                };
                last_turns.push(LastTurn {
                    name: member.name.clone(),
                    at: LastTurn::reads(session, roster, company)?,
                    commands: commands.map(loggable),
                });
            }
        }
        Ok(last_turns)
    }

    /// The open row or research that the chat of `session` was begun for, else the first open research that it answers beside
    /// other work, where a message reaches it; none for another action, whose place may be shut to messages by now, nor for a
    /// research that another member answers since, who reads what comes there.
    pub(crate) fn reads(
        session: &str,
        roster: &Roster,
        company: &Company<'_>,
    ) -> Result<Option<Action>, Refusal> {
        let own = roster.works_on(session).filter(|one| match one.act {
            Act::Work(_) => true,
            Act::Research(_) => roster.other_answers(one, session).is_none(),
            _ => false,
        });
        let mut endings = Endings::of(company.reader()?);
        for action in own {
            if !endings.is_over(action).map_err(Refusal::of)? {
                return Ok(Some(action.clone()));
            }
        }
        Ok(None)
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

    /// Asks the member to end them; nothing where they are not known. Sent before its rest is written, the ask is of what the member still ends.
    pub(crate) fn ask(&self, company: &Company<'_>) -> Result<(), Refusal> {
        let Some(commands) = &self.commands else {
            return Ok(());
        };
        let text = format!(
            "**You are put to rest.** Your rows wait until it ends. What your chat runs in its background would wake you: end \
             each of these now that no open request or owed answer of yours needs, and start no other:\n{}\nIf somebody needs what one waits for, say so in your answer.",
            LastTurn::list(commands)
        );
        match &self.at {
            Some(at) => company
                .tell(&at.to_string(), text, Kind::Ask(AnsweredBy::Words))
                .map(drop),
            None => Ok(()),
        }
    }

    /// The commands, a line each.
    fn list(commands: &[InBackground]) -> String {
        let lines: Vec<String> = commands.iter().map(InBackground::to_string).collect();
        lines.join("\n")
    }
}

impl fmt::Display for LastTurn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(commands) = &self.commands else {
            return writeln!(
                f,
                "what the chat of {} runs in its background is not known, as it does not read: the end of a command there wakes it",
                self.name
            );
        };
        let asked = match &self.at {
            Some(_) => "it is asked to end them first",
            None => "what it works on is not known, so nobody asked it to end them",
        };
        writeln!(
            f,
            "the chat of {} runs commands in its background, and the end of each wakes it; {asked}:\n{}",
            self.name,
            LastTurn::list(commands)
        )
    }
}
