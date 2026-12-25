//! Members stuck at a question: a call that needs a person's yes, or a question to one, stands in the window of a
//! member's session and holds its turn up until somebody answers it there. Once it stood five minutes, who runs the
//! member's open rows and the manager hear of it, once for each question, with the known programs the call runs and no
//! other word of it.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::io;
use std::sync::Arc;
use std::time::{Duration, Instant};

use co_core::{At, MANAGER, Minute, Presence, Refusal, StaffRow};
use co_messages::messages::record::Wake;
use co_messages::messages::room::{Part, Room};
use co_session::call::Call;
use co_usage::shell::Ran;
use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use crate::duty::{Duty, News, Tell};
use crate::safeguards::Staffed;
use crate::unbegun::Attendance;

/// How long a question stands before anybody hears of it: a person at the window answers most within that.
pub const LONG: SignedDuration = SignedDuration::from_mins(5);
/// How long the duty sleeps while no question stands: a session's change wakes it.
const IDLE: Duration = Duration::from_secs(24 * 60 * 60);
/// The most programs of a call a note names.
const MOST: usize = 5;
/// The programs a note names. Where a line holds a list or a pattern in parentheses, a word of it stands where a program
/// would, so any other word is left out.
const KNOWN: &[&str] = &[
    "awk",
    "aws",
    "bash",
    "brew",
    "bun",
    "cargo",
    "cat",
    "chmod",
    "claude",
    "co",
    "cp",
    "curl",
    "defaults",
    "deno",
    "docker",
    "find",
    "forge",
    "gh",
    "git",
    "go",
    "grep",
    "helm",
    "jq",
    "kill",
    "kubectl",
    "launchctl",
    "ln",
    "ls",
    "make",
    "mkdir",
    "mv",
    "node",
    "npm",
    "npx",
    "open",
    "osascript",
    "perl",
    "pip",
    "pkill",
    "pnpm",
    "psql",
    "python",
    "python3",
    "rg",
    "rm",
    "rsync",
    "ruby",
    "rustup",
    "scp",
    "security",
    "sed",
    "sh",
    "sqlite3",
    "ssh",
    "sudo",
    "tar",
    "tee",
    "terraform",
    "touch",
    "uv",
    "wget",
    "xargs",
    "yarn",
    "zsh",
];

/// The duty over the members `attendance` lists.
pub struct Stuck<A, S> {
    /// What each member does now, and since when.
    pub attendance: A,
    /// The members' transcripts and rows.
    pub staff: S,
    /// The room that counts each change of a session.
    pub room: Arc<Room>,
    /// When the next question will have stood [`LONG`], as the last pass found.
    pub due: Option<Timestamp>,
}

/// The questions told: each stuck member's session, with the moment its question came, where its record says.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StuckTold(BTreeMap<String, Option<At>>);

impl<A: Attendance, S: Staffed> Stuck<A, S> {
    /// What `member`'s transcript says of the call that waits; none where it does not read or no call is open.
    fn call(&self, member: &str) -> Option<Call> {
        let (_, transcript) = self.staff.transcripts().into_iter().find(|(name, _)| name == member)?;
        transcript
            .open_call()
            .inspect_err(|error| tracing::warn!(%error, %member, "co daemon: a stuck member's call does not read"))
            .ok()
            .flatten()
    }

    /// The notes of `row`'s question: one to each lead of its open rows but the member itself, and one to the manager.
    fn notes(&self, row: &StaffRow) -> Vec<Tell> {
        let member = &row.name;
        let since = row
            .since
            .map(|at| format!(" since {} UTC", Minute::from(at)))
            .unwrap_or_default();
        let call = self
            .call(member)
            .map(|call| format!(" It holds up {}.", Named(&call)))
            .unwrap_or_default();
        let unread = match row.unread {
            0 => String::new(),
            unread => format!(" Unread there: {unread}."),
        };
        let text = format!(
            "**{member} is stuck at a question in its own window{since}** and goes on only once a person answers it \
             there.{call}{unread}"
        );
        let rows = self.staff.rows(member);
        let mut to: BTreeSet<&str> = rows.iter().map(|row| row.lead.as_str()).collect();
        to.remove(member.as_str());
        to.insert(MANAGER);
        to.into_iter()
            .map(|address| Tell::notice(address, text.clone(), Wake::Now))
            .collect()
    }
}

/// A call as a note names it: its tool, and the [`KNOWN`] programs its command line runs.
struct Named<'a>(&'a Call);

impl fmt::Display for Named<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Named(Call { tool, command }) = self;
        write!(f, "a call of {tool}")?;
        let ran = command.as_deref().map(Ran::all).unwrap_or_default();
        let mut named: Vec<&str> = Vec::new();
        for program in ran.iter().map(|ran| ran.program.as_str()) {
            if named.len() < MOST && KNOWN.contains(&program) && !named.contains(&program) {
                named.push(program);
            }
        }
        match named.is_empty() {
            true => Ok(()),
            false => write!(f, " that runs `{}`", named.join("`, `")),
        }
    }
}

impl<A: Attendance, S: Staffed + Send + 'static> Duty for Stuck<A, S> {
    const NAME: &'static str = "stuck";
    type Told = StuckTold;
    type Error = Refusal;

    fn every(&self, now: Timestamp) -> Duration {
        self.due.map_or(IDLE, |due| now.duration_until(due).unsigned_abs())
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(Changes {
            seen: self.room.moves(Part::Staff),
            room: Arc::clone(&self.room),
        })))
    }

    /// A question whose record says no moment counts as one that stood long.
    fn pass(&mut self, told: &mut StuckTold, now: Timestamp) -> Result<Vec<Tell>, Refusal> {
        let mut stuck = self.attendance.rows()?;
        // While another session of a member runs a turn the member is at work, and its question may stand on. One without a
        // moment can't be told from the next, so it is forgotten there.
        told.0.retain(|session, since| {
            let row = stuck.iter().find(|row| row.session == *session);
            row.is_some_and(|row| match row.state {
                Presence::Stuck => row.since == *since,
                _ => since.is_some(),
            })
        });
        stuck.retain(|row| row.state == Presence::Stuck);
        stuck.retain(|row| !told.0.contains_key(&row.session));
        let ends = |row: &StaffRow| {
            row.since
                .map(|since| Timestamp::from(since) + LONG)
                .filter(|end| *end > now)
        };
        self.due = stuck.iter().filter_map(ends).min();
        let mut tells = Vec::new();
        for row in stuck.iter().filter(|row| ends(row).is_none()) {
            tells.extend(self.notes(row));
            told.0.insert(row.session.clone(), row.since);
        }
        Ok(tells)
    }
}

/// A change of a session, as the room counts them.
struct Changes {
    room: Arc<Room>,
    /// The count at the last look.
    seen: u64,
}

impl News for Changes {
    fn wait(&mut self) -> io::Result<()> {
        loop {
            let (room, seen) = (&self.room, self.seen);
            let moved = room.wait(Instant::now() + IDLE, |_| {
                Some(room.moves(Part::Staff)).filter(|now| *now != seen)
            });
            if let Some(moved) = moved {
                self.seen = moved;
                return Ok(());
            }
        }
    }
}
