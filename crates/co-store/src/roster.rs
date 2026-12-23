//! The roster: members, their sessions, positions, marks and holds. Its log is `staff/events.jsonl` on the tasks
//! branch, one [`Change`] a line.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::fs;
use std::io;
use std::mem;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::SystemTime;

use co_core::company::OWNER;
use co_core::{
    At, Build, ConfigError, DEVELOPER, Home, MANAGER, PythonJson, REVIEWER, Refusal, Replace as _, StaffLimits,
    TEAM_LEAD, json_lines,
};
use co_session::place::Place;
use co_session::prompt::Prompted;
use jiff::Timestamp;
use serde::{Deserialize, Deserializer, Serialize};
use thiserror::Error;

use crate::store::{Store, StoreError};
use crate::task::{Staffing, Task};

mod directory;
mod seating;
mod session;

pub use directory::{Directory, DirectoryError};
pub use seating::{Seating, Sitter};
pub use session::{Session, SessionError};

/// The roster's folder outside every task.
pub const FOLDER: &str = "staff";
/// The version of the roster's lines.
pub const VERSION: u32 = 1;
/// The harness of a member in Claude Code; a member in any other runs under `co harness run`.
pub const CLAUDE: &str = "claude";
/// The watcher's revoke mark in its folder.
const REVOKES_READ: &str = "revokes-read";

/// One change to the roster: a line of its log.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Change {
    /// A member joined the staff.
    Hired {
        /// When.
        at: At,
        /// Its session id.
        session: String,
        /// Its name.
        name: String,
        /// Its role.
        role: String,
        /// The harness it runs in.
        #[serde(default = "claude", skip_serializing_if = "in_claude")]
        harness: String,
    },
    /// A member's persona, at its hire or revised.
    Persona {
        /// When.
        at: At,
        /// The member's name.
        name: String,
        /// Who wrote it.
        by: String,
        /// Why.
        reason: String,
        /// The persona.
        text: String,
    },
    /// A member left the staff.
    Fired {
        /// When.
        at: At,
        /// Its name.
        name: String,
    },
    /// A member its plan's usage limit stopped.
    Paused {
        /// When.
        at: At,
        /// Its name.
        name: String,
        /// When its plan's window refreshes.
        until: At,
        /// The limit and what the vendor said.
        reason: String,
        /// The messages the stopped turns were summoned for, by id.
        #[serde(default)]
        asking: Vec<String>,
    },
    /// A member's pause ended.
    Resumed {
        /// When.
        at: At,
        /// Its name.
        name: String,
    },
    /// The owner's stop of all work.
    Held {
        /// When.
        at: At,
        /// The prompt that says it.
        entry: String,
        /// Its words.
        words: String,
    },
    /// A revoke of the owner's the watcher read in a member's conversation.
    Revoked {
        /// When the owner typed it.
        at: At,
        /// The prompt.
        entry: String,
        /// Its words.
        words: String,
    },
    /// The owner's prompt that ended the hold or, with `stops`, the stops of some members.
    Lifted {
        /// When.
        at: At,
        /// The prompt.
        entry: String,
        /// Its words.
        words: String,
        /// The members whose stops it ended; none when it ended the hold.
        #[serde(flatten, deserialize_with = "Stops::of_line")]
        stops: Option<Stops>,
    },
    /// A kind this version does not know.
    #[serde(other)]
    Other,
}

/// The members a prompt of the owner's lifted the stops of, and when it was typed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stops {
    /// When the owner typed the prompt.
    pub said: At,
    /// The members' sessions.
    pub members: Vec<String>,
}

impl Stops {
    /// A lifted line's stops: none when it has no `members` key, which lifts the hold. A `members` that is no list of
    /// sessions, `null` included, or a `said` beside it that does not read refuses the line, so a broken stops line
    /// never lifts the hold.
    fn of_line<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Stops>, D::Error> {
        #[derive(Deserialize)]
        struct Line {
            #[serde(default, deserialize_with = "Stops::listed")]
            members: Option<Vec<String>>,
            said: Option<At>,
        }
        let line = Line::deserialize(deserializer)?;
        match (line.members, line.said) {
            (None, _) => Ok(None),
            (Some(members), Some(said)) => Ok(Some(Stops { said, members })),
            (Some(_), None) => Err(serde::de::Error::missing_field("said")),
        }
    }

    /// A `members` key's list; its absence is the default, so `null` reaches here and is refused.
    fn listed<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Vec<String>>, D::Error> {
        Vec::deserialize(deserializer).map(Some)
    }
}

/// A change as its line carries it: the version first.
#[derive(Serialize)]
struct Line<'c> {
    v: u32,
    #[serde(flatten)]
    change: &'c Change,
}

fn claude() -> String {
    CLAUDE.to_owned()
}

fn in_claude(harness: &str) -> bool {
    harness == CLAUDE
}

impl Change {
    /// The change as its line in the staff log's layout, without the line end: the members' changes escape every
    /// character past `~`, the owner's words and a pause's reason are written as typed.
    pub fn line(&self) -> Result<String, serde_json::Error> {
        let ascii = matches!(
            self,
            Change::Hired { .. } | Change::Persona { .. } | Change::Fired { .. } | Change::Resumed { .. }
        );
        PythonJson { ascii }.write(&Line {
            v: VERSION,
            change: self,
        })
    }
}

/// A standing member: its session, name, role, when it was hired, its persona and the harness it runs in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// Its session id.
    pub session: String,
    /// Its name.
    pub name: String,
    /// Its role.
    pub role: String,
    /// When it was hired.
    pub hired: At,
    /// Its persona; empty before its first.
    pub persona: String,
    /// The harness it runs in.
    pub harness: String,
}

/// A member its plan's usage limit stopped: nobody sends it work until it resumes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Pause {
    /// The member's name.
    pub name: String,
    /// The harness it runs in.
    pub harness: String,
    /// When its plan's window refreshes.
    pub until: At,
    /// The limit and what the vendor said.
    pub reason: String,
    /// The messages the stopped turns were summoned for, by id: a stopped turn may have read them, and the resume's
    /// prompt carries them again.
    pub asking: Vec<String>,
}

impl Pause {
    /// Why the member hears nothing: its pause and until when.
    pub fn deaf(&self) -> String {
        format!(
            "paused until {} UTC: its {} usage limit",
            Timestamp::from(self.until).strftime("%Y-%m-%d %H:%M"),
            self.harness
        )
    }
}

impl fmt::Display for Pause {
    /// What a sender reads instead of a delivery.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "held: {} {}", self.name, self.deaf())
    }
}

/// The owner's stop of all work: when the manager recorded it, and the prompt that says it with its words.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hold {
    /// When it was recorded.
    pub at: At,
    /// The prompt.
    pub entry: String,
    /// Its words.
    pub words: String,
}

impl From<Hold> for Change {
    /// The staff log's line that starts the hold.
    fn from(hold: Hold) -> Change {
        Change::Held {
            at: hold.at,
            entry: hold.entry,
            words: hold.words,
        }
    }
}

impl fmt::Display for Hold {
    /// What everybody reads first while it stands.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "held by {OWNER} since {} UTC: wait",
            Timestamp::from(self.at).strftime("%Y-%m-%d %H:%M")
        )
    }
}

/// A roster log that reads as no roster.
#[derive(Debug, Error)]
pub enum RosterError {
    /// A line is no change.
    #[error("{FOLDER}/events.jsonl line {line}: {source}")]
    Line {
        /// Its number, from 1.
        line: usize,
        /// Why.
        source: serde_json::Error,
    },
    /// The store could not read the log.
    #[error(transparent)]
    Store(#[from] StoreError),
}

/// A session that left the staff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Left<'r> {
    /// The session.
    pub session: &'r str,
    /// The name it was last hired under.
    pub name: &'r str,
    /// The standing session that has its name now.
    pub heir: Option<&'r str>,
}

impl Left<'_> {
    /// What the session itself reads when it asks or writes as a member.
    pub fn refusal(&self) -> Refusal {
        Refusal::new(format!("{self} Take no company work here."))
    }
}

impl fmt::Display for Left<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Left { session, name, heir } = self;
        match heir {
            Some(heir) => write!(f, "session {session} left the staff: {name} is session {heir} now."),
            None => write!(
                f,
                "session {session} left the staff, where it was {name}; no member has that name now."
            ),
        }
    }
}

/// Who is on the staff now: each hire, less each fire, in the order hired; the sessions that left it and were not hired
/// again; the name each session was last hired under; the hold that stands; the prompts
/// that lifted a hold or a stop; by
/// session, when the owner last said that its stop is lifted; when the latest hold began, lifted or not; by name, each
/// member's pause that stands, and when its last pause ended; and each revoke the watcher read in a member's
/// conversation.
#[derive(Clone, Default, PartialEq)]
pub struct Roster {
    members: Vec<Member>,
    /// The name each session was last hired under, on the staff still or not.
    names: BTreeMap<String, String>,
    /// The sessions fired, or replaced by the hire of another under their name, that hold no other place on the staff.
    pub fired: BTreeSet<String>,
    /// The hold that stands.
    pub hold: Option<Hold>,
    /// The prompts that lifted a hold or a stop.
    pub lifts: BTreeSet<String>,
    /// By session, when the owner last said that its stop is lifted.
    pub lifted: BTreeMap<String, At>,
    /// By name, each pause that stands, whether or not its window has refreshed.
    pub paused: BTreeMap<String, Pause>,
    /// By name, when its last pause ended.
    pub resumed: BTreeMap<String, At>,
    /// The owner's revokes, each prompt once, in the order first read.
    pub revokes: Vec<Prompted>,
    /// When the owner's latest hold began, lifted or not.
    last_held: Option<At>,
}

impl FromStr for Roster {
    type Err = RosterError;

    /// The roster its log `text` writes. A kind this version does not know is passed over.
    fn from_str(text: &str) -> Result<Roster, RosterError> {
        let mut roster = Roster::default();
        for (number, line) in json_lines(text).into_iter().enumerate() {
            if line.trim().is_empty() {
                continue;
            }
            let change = serde_json::from_str(line).map_err(|source| RosterError::Line {
                line: number + 1,
                source,
            })?;
            roster.apply(change);
        }
        Ok(roster)
    }
}

impl Roster {
    /// The roster of `store`.
    pub fn of(store: &Store) -> Result<Roster, RosterError> {
        store.read_log(FOLDER)?.parse()
    }

    fn apply(&mut self, change: Change) {
        match change {
            Change::Hired {
                at,
                session,
                name,
                role,
                harness,
            } => {
                self.fired.remove(&session);
                self.names.insert(session.clone(), name.clone());
                let member = Member {
                    session,
                    name,
                    role,
                    hired: at,
                    persona: String::new(),
                    harness,
                };
                match self.members.iter_mut().find(|m| m.name == member.name) {
                    Some(held) => {
                        let before = mem::replace(held, member);
                        self.leaves(before.session);
                    }
                    None => self.members.push(member),
                }
            }
            Change::Persona { name, text, .. } => {
                if let Some(member) = self.members.iter_mut().find(|m| m.name == name) {
                    member.persona = text;
                }
            }
            Change::Fired { name, .. } => {
                if let Some(at) = self.members.iter().position(|m| m.name == name) {
                    let gone = self.members.remove(at);
                    self.paused.remove(&gone.name);
                    self.leaves(gone.session);
                }
            }
            Change::Paused {
                name,
                until,
                reason,
                asking,
                ..
            } => {
                if let Some(member) = self.member(&name) {
                    let pause = Pause {
                        harness: member.harness.clone(),
                        name: name.clone(),
                        until,
                        reason,
                        asking,
                    };
                    self.paused.insert(name, pause);
                }
            }
            Change::Resumed { at, name } => {
                self.paused.remove(&name);
                self.resumed.insert(name, at);
            }
            Change::Held { at, entry, words } => {
                self.hold = Some(Hold { at, entry, words });
                self.last_held = Some(at);
            }
            Change::Revoked { at, entry, words } => {
                let revoke = Prompted {
                    uuid: entry,
                    at: SystemTime::from(Timestamp::from(at)),
                    person: true,
                    words,
                    cwd: String::new(),
                };
                match self.revokes.iter_mut().find(|r| r.uuid == revoke.uuid) {
                    Some(held) => *held = revoke,
                    None => self.revokes.push(revoke),
                }
            }
            Change::Lifted { entry, stops, .. } => {
                self.lifts.insert(entry);
                match stops {
                    Some(Stops { said, members }) => self.lifted.extend(members.into_iter().map(|m| (m, said))),
                    None => self.hold = None,
                }
            }
            Change::Other => {}
        }
    }

    /// Notes that `session` left a place on the staff: it is fired unless it holds another.
    fn leaves(&mut self, session: String) {
        if self.by_session(&session).is_none() {
            self.fired.insert(session);
        }
    }

    /// The review position a standing member's verdict counts for: the reviewer card reviews as the peer developer.
    pub fn position_of(role: &str) -> &str {
        if role == REVIEWER { DEVELOPER } else { role }
    }

    /// The members on the staff, in the order hired.
    pub fn members(&self) -> &[Member] {
        &self.members
    }

    /// The standing members as review seats fall to them, in the order hired, `limits` keeping each from the seats it
    /// never takes.
    pub fn seating(&self, limits: &StaffLimits) -> Seating {
        Seating {
            sitters: self
                .members
                .iter()
                .map(|member| Sitter {
                    session: member.session.clone(),
                    name: member.name.clone(),
                    position: Roster::position_of(&member.role).to_owned(),
                })
                .collect(),
            limits: limits.clone(),
        }
    }

    /// The member named `name`, if on the staff.
    pub fn member(&self, name: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.name == name)
    }

    /// `session`, when it left the staff.
    pub fn left(&self, session: &str) -> Option<Left<'_>> {
        let session = self.fired.get(session)?;
        let name = self.names.get(session)?;
        Some(Left {
            session,
            name,
            heir: self.member(name).map(|heir| heir.session.as_str()),
        })
    }

    /// The sessions that left the staff, each by the name it was last hired under.
    pub fn former(&self) -> impl Iterator<Item = (&str, &str)> {
        self.fired
            .iter()
            .filter_map(|session| Some((session.as_str(), self.names.get(session)?.as_str())))
    }

    /// The member whose session is `session`, if on the staff.
    pub fn by_session(&self, session: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.session == session)
    }

    /// The owner's hold of all work at `now`, on `words`: the whole of a prompt among `typed`, what a person typed into
    /// the manager's own session. A hold that stands refuses a second with its own line.
    pub fn hold(&self, words: &str, typed: &[Prompted], now: Timestamp) -> Result<Hold, Refusal> {
        if let Some(stands) = &self.hold {
            return Err(Refusal::new(stands.to_string()));
        }
        let said = Roster::said(words, typed.iter(), "")?;
        Ok(Hold {
            at: At::exact(now),
            entry: said.uuid.clone(),
            words: said.words.clone(),
        })
    }

    /// The hold's end at `now`, on `words`: the whole of a prompt typed after the hold began; each prompt lifts once.
    pub fn lift(&self, words: &str, typed: &[Prompted], now: Timestamp) -> Result<Change, Refusal> {
        let Some(hold) = &self.hold else {
            return Err(Refusal::new("no hold stands"));
        };
        let since = Timestamp::from(hold.at);
        let which = format!(" after {} UTC that lifted no hold", since.strftime("%Y-%m-%d %H:%M:%S"));
        let said = Roster::said(words, self.unlifted(typed, since), &which)?;
        Ok(Change::Lifted {
            at: At::exact(now),
            entry: said.uuid.clone(),
            words: said.words.clone(),
            stops: None,
        })
    }

    /// The end at `now` of the stops of members, each by its session with when it began, on `words`: the whole of a
    /// prompt typed after the newest; each prompt lifts once.
    pub fn lift_stops(
        &self,
        words: &str,
        typed: &[Prompted],
        stops: &BTreeMap<String, Timestamp>,
        now: Timestamp,
    ) -> Result<Change, Refusal> {
        let since = stops
            .values()
            .max()
            .copied()
            .ok_or_else(|| Refusal::new("no stop to lift"))?;
        let which = format!(
            " after {} UTC that lifted no hold or stop",
            since.strftime("%Y-%m-%d %H:%M:%S")
        );
        let said = Roster::said(words, self.unlifted(typed, since), &which)?;
        Ok(Change::Lifted {
            at: At::exact(now),
            entry: said.uuid.clone(),
            words: said.words.clone(),
            stops: Some(Stops {
                said: At::exact(Timestamp::try_from(said.at).map_err(|e| Refusal::new(e.to_string()))?),
                members: stops.keys().cloned().collect(),
            }),
        })
    }

    /// The newest prompt of `typed`, oldest first, whose words are `words` whole; `which` narrows the refusal's "your
    /// session".
    fn said<'t>(
        words: &str,
        typed: impl DoubleEndedIterator<Item = &'t Prompted>,
        which: &str,
    ) -> Result<&'t Prompted, Refusal> {
        typed.rev().find(|prompt| prompt.says(words)).ok_or_else(|| {
            Refusal::new(format!(
                "no prompt a person typed into your session{which} holds exactly these words: give the whole of \
                 {OWNER}'s message, without what the app put around it"
            ))
        })
    }

    /// The prompts of `typed` after `since` that lifted nothing yet.
    fn unlifted<'t>(&self, typed: &'t [Prompted], since: Timestamp) -> impl DoubleEndedIterator<Item = &'t Prompted> {
        let since = SystemTime::from(since);
        typed
            .iter()
            .filter(move |prompt| prompt.at > since && !self.lifts.contains(&prompt.uuid))
    }

    /// When the owner's latest hold began, lifted or not.
    pub fn last_held(&self) -> Option<At> {
        self.last_held
    }

    /// The sessions no work or notice goes to: the fired, and the members `limits` keep off.
    pub fn gone(&self, limits: &StaffLimits) -> BTreeSet<String> {
        let off = self.members.iter().filter(|member| limits.off(&member.name).is_some());
        self.fired
            .iter()
            .chain(off.map(|member| &member.session))
            .cloned()
            .collect()
    }

    /// Each pause that stands at `now`, by the paused member's session. A pause past its refresh time has ended for
    /// senders even when no launcher resumed it, as when the launcher died while the member was paused.
    pub fn pauses(&self, now: Timestamp) -> BTreeMap<&str, &Pause> {
        self.paused
            .values()
            .filter(|pause| Timestamp::from(pause.until) > now)
            .filter_map(|pause| Some((self.member(&pause.name)?.session.as_str(), pause)))
            .collect()
    }

    /// Whether `session` runs in Claude Code: every session but a standing member's in another harness.
    pub fn is_claude(&self, session: &str) -> bool {
        self.by_session(session).is_none_or(|m| m.harness == CLAUDE)
    }

    /// Who a task's moves skip: the fired.
    pub fn staffing(&self) -> Staffing<'_> {
        Staffing { gone: &self.fired }
    }

    /// The task's members who owe no answer on what they learned: everybody but its manager when it is quiet; else
    /// its standing team leads, assigned to run the rounds and merge, a member on a company brief (the red team, which
    /// gets its messages alone), and whoever was fired since. `build` says which roles are briefed.
    pub fn owe_none<'t>(&self, task: &'t Task, build: &Build) -> Result<BTreeSet<&'t str>, ConfigError> {
        if task.quiet() {
            let members = task.members.iter().filter(|(_, role)| *role != MANAGER);
            return Ok(members.map(|(member, _)| member.as_str()).collect());
        }
        let leads: BTreeSet<&str> = self
            .members
            .iter()
            .filter(|m| Roster::position_of(&m.role) == TEAM_LEAD)
            .map(|m| m.session.as_str())
            .collect();
        let mut none = BTreeSet::new();
        for (member, role) in &task.members {
            let lead = role == TEAM_LEAD && leads.contains(member.as_str());
            if self.fired.contains(member) || lead || build.briefed(role)? {
                none.insert(member.as_str());
            }
        }
        Ok(none)
    }
}

/// When the watcher's last revoke pass began, and where it stopped reading each member's conversation: every revoke
/// before those places is in the roster log, and a conversation with none is read whole. A mark with no places has its
/// reader take each conversation whole.
#[derive(Clone, PartialEq)]
pub struct Mark {
    /// When the pass began.
    pub at: At,
    /// Where it stopped in each conversation, by its transcript's path.
    pub places: Option<BTreeMap<PathBuf, Place>>,
}

/// The mark file as JSON.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Marked {
    at: At,
    places: Vec<Placed>,
}

/// A place as the mark file holds it, its seal in hex.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Placed {
    path: PathBuf,
    ino: u64,
    offset: u64,
    seal: String,
}

/// The file holding when the watcher last read the members' conversations for revokes, and how far.
pub struct RevokesMark(PathBuf);

impl RevokesMark {
    /// The watcher's mark under `home`.
    pub fn of(home: &Home) -> RevokesMark {
        RevokesMark(home.watcher().join(REVOKES_READ))
    }

    /// The file.
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// The last pass's mark; none before the first, or when the file reads as no mark.
    pub fn load(&self) -> Option<Mark> {
        let text = fs::read_to_string(&self.0).ok()?;
        let text = text.trim();
        if !text.starts_with('{') {
            return Some(Mark {
                at: text.parse().ok()?,
                places: None,
            });
        }
        let marked: Marked = serde_json::from_str(text).ok()?;
        let mut places = BTreeMap::new();
        for placed in marked.places {
            let seal = hex::decode(&placed.seal).ok()?;
            let place = Place {
                ino: placed.ino,
                offset: placed.offset,
                seal,
            };
            places.insert(placed.path, place);
        }
        Some(Mark {
            at: marked.at,
            places: Some(places),
        })
    }

    /// Records that every revoke typed before the mark's time, or before its place in a conversation it names, is in
    /// the roster log; replaced whole, so a reader never sees half.
    pub fn mark(&self, mark: &Mark) -> io::Result<()> {
        let text = match &mark.places {
            None => mark.at.to_string(),
            Some(places) => {
                let placed = places
                    .iter()
                    .map(|(path, place)| Placed {
                        path: path.clone(),
                        ino: place.ino,
                        offset: place.offset,
                        seal: hex::encode(&place.seal),
                    })
                    .collect();
                PythonJson { ascii: true }.write(&Marked {
                    at: mark.at,
                    places: placed,
                })?
            }
        };
        if let Some(folder) = self.0.parent() {
            fs::create_dir_all(folder)?;
        }
        self.0.replace_with(text.as_bytes())
    }
}
