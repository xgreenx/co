//! What the sessions of members started before the lock that stands: each keeps the lock it began under until it ends.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::Path,
};

use co_core::{
    Pid,
    Proc,
    Refusal,
    SessionRecords,
};
use co_store::roster::Directory;
use jiff::Timestamp;

use crate::Company;

/// The folder of the shell's settings that Claude Code reads into each command of a session, and into nothing else it starts.
const SNAPSHOTS: &str = "/shell-snapshots/";
/// What stands before a command's own words there.
const OWN_WORDS: &str = "eval ";

/// A running claude, and the member whose session it is.
#[derive(Clone, Debug)]
pub struct Seat {
    /// The member's name.
    pub member: String,
    /// The claude.
    pub claude: Pid,
}

/// What runs since before a lock was laid.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Older {
    /// Each member's commands: the first word and the start of each, the oldest first.
    commands: BTreeMap<String, BTreeSet<(Timestamp, String)>>,
    /// The programs of the helpers.
    helpers: BTreeSet<String>,
}

impl Older {
    /// What of `processes` stands right below a claude of `seats` and began up to `laid`, a start being told to the second.
    /// Nothing of `own`, the command that asks and what it runs in: it ends by itself.
    pub fn of(seats: &[Seat], processes: &[Proc], laid: Timestamp, own: &[Pid]) -> Older {
        let mut older = Older::default();
        let began = processes.iter().filter(|process| {
            process.since <= laid.as_second() && !own.contains(&process.pid)
        });
        for process in began {
            let Some(seat) = seats.iter().find(|seat| seat.claude == process.ppid) else {
                continue;
            };
            let command = process.argv.iter().find(|word| word.contains(SNAPSHOTS));
            match (command, Timestamp::from_second(process.since)) {
                (Some(command), Ok(since)) => {
                    let commands = older.commands.entry(seat.member.clone()).or_default();
                    commands.insert((since, Older::first_word(command)));
                }
                _ => {
                    let program = process.argv.first().unwrap_or(&process.exe);
                    let name = Path::new(program).file_name().unwrap_or_default();
                    older.helpers.insert(name.to_string_lossy().into_owned());
                }
            }
        }
        older
    }

    /// The first word of what a member typed. Of `NAME=value` the name alone: a value may be a secret.
    fn first_word(command: &str) -> String {
        let own = command
            .split_once(OWN_WORDS)
            .map_or(command, |(_, own)| own);
        own.trim_start_matches(|c: char| {
            c.is_whitespace() || matches!(c, '\'' | '"' | '(' | '{')
        })
        .chars()
        .take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.' | '/' | '~'))
        .collect()
    }

    /// The lines that say so, with each member and its commands where `named` says so, else how many members there are;
    /// none where nothing older runs.
    pub fn lines(&self, named: bool) -> Vec<String> {
        let mut lines = Vec::new();
        if !self.commands.is_empty() {
            let members = self.commands.len();
            lines.push(match named {
                true => "these commands began before this lock and keep the one they began under; each member ends its own \
                         and starts it anew:"
                    .to_owned(),
                false => format!(
                    "commands of {members} members began before this lock and keep the one they began under"
                ),
            });
        }
        if named {
            lines.extend(self.commands.iter().map(|(member, commands)| {
                let each = commands
                    .iter()
                    .map(|(since, word)| format!("`{word}` since {since}"));
                format!("- {member}: {}", each.collect::<Vec<_>>().join(", "))
            }));
        }
        if !self.helpers.is_empty() {
            let helpers: Vec<&str> = self.helpers.iter().map(String::as_str).collect();
            lines.push(format!(
                "older too, and no command of a member's: helpers that the app or a plugin started ({}); each goes with its \
                 session alone",
                helpers.join(", ")
            ));
        }
        lines
    }
}

impl Company<'_> {
    /// The lines on what the sessions of the staff run since before `laid`: with names for whoever may see what the lock
    /// leaves open, else a count. None in a company without a store, which has no members.
    pub(crate) fn older(&self, laid: Timestamp) -> Vec<String> {
        let store = self
            .reader()
            .inspect_err(|error| tracing::debug!(%error, "co: no store names a member"));
        let Ok(store) = store else {
            return Vec::new();
        };
        let told = Directory::load(store)
            .map_err(Refusal::of)
            .and_then(|staff| {
                let records = SessionRecords(self.home()?.claude_sessions());
                Ok((staff, records.all().map_err(Refusal::of)?))
            });
        let (staff, records) = match told {
            Ok(told) => told,
            Err(error) => {
                return vec![format!(
                    "whose commands began before this lock is not told: {error}"
                )];
            }
        };
        let processes = Proc::every();
        let mut seats = Vec::new();
        for process in &processes {
            let record = records.0.iter().find(|record| {
                record.pid == Some(process.pid.0) && record.started_at(process.since)
            });
            let member = record.and_then(|record| {
                staff.staff.keys().find(|member| record.runs_for(member))
            });
            if let Some(member) = member {
                seats.push(Seat {
                    member: staff.names.get(member).unwrap_or(member).clone(),
                    claude: process.pid,
                });
            }
        }
        let own: Vec<Pid> = Pid::own()
            .ancestors()
            .iter()
            .map(|process| process.pid)
            .collect();
        let named = self.is_lead_or_terminal().unwrap_or(false);
        Older::of(&seats, &processes, laid, &own).lines(named)
    }
}
