//! The roster: members, their sessions, positions, marks and holds. Its log is `staff/events.jsonl` on the tasks
//! branch, one [`Change`] a line.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    mem,
    ops::{
        Not,
        Range,
    },
    str::FromStr,
    time::SystemTime,
};

use co_core::{
    At,
    Build,
    CompanyRoles,
    ConfigError,
    MANAGER,
    Minute,
    Proc,
    Refusal,
    Refuses,
    SessionRecords,
    StaffLimits,
    StoreJson,
    TEAM_LEAD,
    WordId,
    company::OWNER,
    json_lines,
};
use co_session::prompt::Prompted;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
    de::Error as SerdeError,
};
use thiserror::Error;

use crate::{
    action::Action,
    log::LogRow,
    raised::TaskQuestions,
    store::StoreError,
    task::{
        Task,
        Tasks,
    },
};
use holding::Holdings;
use proof::{
    Proven,
    Unlifted,
};
use seats::Seats;

mod callers;
mod directory;
mod hire;
mod holding;
mod in_hand;
mod proof;
mod rest;
mod seating;
mod seats;
mod session;
mod size;
mod started;
mod stop;

pub use callers::Callers;
pub use directory::{
    Directory,
    DirectoryError,
    Former,
};
pub use hire::Hire;
pub use holding::{
    Answers,
    Holding,
    Holds,
    TellsConversation,
};
pub use in_hand::{
    InHand,
    Nearness,
};
pub use proof::Proof;
pub use rest::{
    Rest,
    RestEnd,
};
pub use seating::{
    Seating,
    Sitter,
};
pub use seats::{
    Assigned,
    Released,
    SeatOf,
    Why,
};
pub use session::{
    Session,
    SessionError,
};
pub use size::{
    Every,
    Places,
    Resized,
    Resizing,
    Size,
    Sizes,
    Unmanaged,
};
pub use started::StartedPrograms;
pub use stop::{
    EndedHold,
    Except,
    Standing,
};

/// The roster's folder outside every task.
pub const FOLDER: &str = "staff";
/// The version of the roster's lines.
pub const VERSION: u32 = 1;
/// The harness of a member in Claude Code; a member in any other runs under `co harness run`.
pub const CLAUDE: &str = "claude";
/// The harness of a member whose program `co start` put in a terminal.
pub const STARTED: &str = "started";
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
    /// The owner's stop of all work, or of all but some rows.
    Held {
        /// When.
        at: At,
        /// The prompt that says it, or the number of the owner's word.
        entry: String,
        /// Its words.
        words: String,
        /// The rows and tasks that go on; none stops every turn. An older co reads such a hold as a full one, and one
        /// that knows rows alone holds the rows of a task named whole.
        #[serde(default, skip_serializing_if = "Except::is_empty")]
        except: Except,
    },
    /// Rows that go on beside those the standing hold excepts; an older co passes it over, and they stay held.
    LetGo(LetGo),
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
    /// This machine's builds were made slow, or fast again.
    Quiet(Quieted),
    /// A manager said yes to what one round of a research may cost.
    Agreed(Agreed),
    /// A member's session runs another conversation since.
    Began(Began),
    /// Which actions the conversation of a chat knows.
    Holds(Holds),
    /// Which questions the conversation of a chat answers beside what it knows.
    Answers(Answers),
    /// The daemon laid another conversation in the chat of a member, under the name of the one before.
    Laid(Laid),
    /// The daemon lent the chat of a member a conversation for the summaries of what it knows, or took it back.
    Lent(Lent),
    /// A lead or the manager put a member to rest. An older co passes it over and goes on offering it work.
    Rest(Rest),
    /// The rest of a member ended.
    #[serde(rename = "rest-end")]
    RestEnd(RestEnd),
    /// A member has a seat of a review or of a design.
    Assigned(Assigned),
    /// A member has a seat no more.
    Released(Released),
    /// A kind this version does not know.
    #[serde(other)]
    Other,
}

/// A conversation that a member's session began to run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Began {
    /// When.
    pub at: At,
    /// The member's session.
    pub session: String,
    /// The conversation.
    pub conversation: String,
    /// Whether it began with nothing said in it; else it was under way before `co` first heard of it.
    pub empty: bool,
}

impl From<Began> for Change {
    fn from(began: Began) -> Change {
        Change::Began(began)
    }
}

/// Another conversation that the daemon laid in a chat. The daemon alone writes it: a person's stop from before was given to
/// whoever ran the conversation then, and holds the chat no more.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Laid {
    /// When.
    pub at: At,
    /// The chat, by its member's session.
    pub session: String,
    /// The folder that the chat runs in, whichever one the conversation names: another member's may have been laid there.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub folder: Option<String>,
    /// Whether it began empty, where a stored one goes on otherwise.
    #[serde(default, skip_serializing_if = "Not::not")]
    pub anew: bool,
    /// When a stored one that goes on began empty: `Some(None)` where nobody knows it, none where the line does not say.
    #[serde(
        default,
        deserialize_with = "Laid::said",
        skip_serializing_if = "Option::is_none"
    )]
    pub began: Option<Option<At>>,
}

impl Laid {
    /// What a line says of the beginning: a `null` there says that nobody knows it.
    fn said<'de, D: Deserializer<'de>>(from: D) -> Result<Option<Option<At>>, D::Error> {
        Option::deserialize(from).map(Some)
    }
}

/// The conversation that lies in a chat for the summaries of its actions alone. The daemon alone writes it: it lets the member
/// write them, though others were given the actions. What the chat knows by the lines before counts still, as its own
/// conversation comes back.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lent {
    /// When.
    pub at: At,
    /// The chat, by its member's session.
    pub session: String,
    /// The folder that the chat runs in.
    pub folder: String,
    /// What the member sums up; none once the conversation went back.
    pub actions: Vec<Action>,
}

/// The conversation a member's session runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Running {
    /// The conversation.
    pub conversation: String,
    /// When the session last began an empty one, or when `co` first heard of one of its conversations: what the member
    /// ended since is in its memory still.
    pub since: At,
    /// The conversations it left for an empty one.
    pub ended: BTreeSet<String>,
}

impl Running {
    /// The conversation the session goes on in, `last` being the one it was seen in last: that one, unless the session
    /// left it for an empty one.
    pub fn after<'r>(&'r self, last: Option<&'r str>) -> &'r str {
        last.filter(|last| !self.ended.contains(*last))
            .unwrap_or(&self.conversation)
    }
}

/// How this machine's builds go since a moment: slowly, one at a time, or at full speed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quieted {
    /// When it was said.
    pub at: At,
    /// Whether they go slowly.
    pub on: bool,
    /// Who said it: the owner, or a manager's name.
    pub by: String,
    /// The owner's word that says so; none from a command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub word: Option<WordId>,
}

/// A manager's yes to one round of a research, up to a sum. The round after it asks anew.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agreed {
    /// When it was said.
    pub at: At,
    /// The research.
    pub research: String,
    /// The number of its round.
    pub round: usize,
    /// The most that is spent from then to the end of the round, in hundredths of a dollar at list price: judges of earlier
    /// answers may come before it.
    pub cents: u32,
    /// What the research had cost when it was said, the same way.
    pub spent: u32,
    /// The session of the manager who said it.
    pub by: String,
}

impl Agreed {
    /// What is left of the sum, in hundredths of a dollar, where the research cost `spent` so far.
    pub fn left(&self, spent: u32) -> u32 {
        self.cents.saturating_sub(spent.saturating_sub(self.spent))
    }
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
    fn of_line<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Stops>, D::Error> {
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
            (Some(_), None) => Err(SerdeError::missing_field("said")),
        }
    }

    /// A `members` key's list; its absence is the default, so `null` reaches here and is refused.
    fn listed<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Vec<String>>, D::Error> {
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

impl LogRow for Change {
    const FOLDER: &'static str = FOLDER;

    /// The members' changes escape every character past `~`, the owner's words are written as typed.
    fn line(&self) -> Result<String, serde_json::Error> {
        let ascii = matches!(
            self,
            Change::Hired { .. } | Change::Persona { .. } | Change::Fired { .. }
        );
        let line = Line {
            v: VERSION,
            change: self,
        };
        StoreJson { ascii }.write(&line)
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

impl Member {
    /// Whether it runs another vendor's program under a launcher of co.
    pub fn is_launched(&self) -> bool {
        ![CLAUDE, STARTED].contains(&self.harness.as_str())
    }

    /// Whether a person starts its program in a terminal, which no message does.
    pub fn is_started(&self) -> bool {
        self.harness == STARTED
    }
}

/// The owner's stop of all work, or of all but some rows: when it was recorded, the prompt that says it with its words,
/// and the rows that go on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hold {
    /// When it was recorded.
    pub at: At,
    /// The prompt, or the number of the owner's word.
    pub entry: String,
    /// Its words.
    pub words: String,
    /// The rows and tasks that go on; none stops every turn.
    pub except: Except,
}

/// Rows the owner let go on while a hold of his stands: when it was recorded, and what shows his words.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LetGo {
    /// When it was recorded.
    pub at: At,
    /// The prompt, or the number of the owner's word.
    pub entry: String,
    /// His words for it.
    pub words: String,
    /// The rows.
    pub rows: Except,
}

impl From<LetGo> for Change {
    fn from(let_go: LetGo) -> Change {
        Change::LetGo(let_go)
    }
}

impl From<Hold> for Change {
    /// The staff log's line that starts the hold.
    fn from(hold: Hold) -> Change {
        Change::Held {
            at: hold.at,
            entry: hold.entry,
            words: hold.words,
            except: hold.except,
        }
    }
}

impl Hold {
    /// What a session's start says of it: as its [`Display`](fmt::Display), but several rows named one by one are
    /// counted, with the command that names them.
    pub fn at_start(&self) -> String {
        let (rows, tasks): (Vec<&str>, Vec<&str>) =
            self.except.names().partition(|name| name.contains('/'));
        if rows.len() < 2 {
            return self.to_string();
        }
        let counted = format!("{} single rows, which `co next` names", rows.len());
        self.but_for(&match tasks.is_empty() {
            true => counted,
            false => format!("{} and {counted}", tasks.join(", ")),
        })
    }

    /// Its line, with `going` as what goes on.
    fn but_for(&self, going: &str) -> String {
        format!(
            "held by {OWNER} since {} UTC but for {going}: no other row is offered, taken, freed or merged, \
             but the review of a request from outside the company is",
            Minute::from(self.at)
        )
    }
}

impl fmt::Display for Hold {
    /// What everybody reads first while it stands.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.except.is_empty() {
            return write!(
                f,
                "held by {OWNER} since {} UTC: wait",
                Minute::from(self.at)
            );
        }
        f.write_str(&self.but_for(&self.except.names().collect::<Vec<&str>>().join(", ")))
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

impl Refuses for RosterError {}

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
        let Left {
            session,
            name,
            heir,
        } = self;
        match heir {
            Some(heir) => write!(
                f,
                "session {session} left the staff: {name} is session {heir} now."
            ),
            None => write!(
                f,
                "session {session} left the staff, where it was {name}; no member has that name now."
            ),
        }
    }
}

/// Who is on the staff now: each hire, less each fire, in the order hired; the sessions that left it and were not hired
/// again; the name each session was last hired under; the hold that stands; the prompts that lifted a hold or a stop; by
/// session, when the owner last said that its stop is lifted; when the latest hold began, lifted or not, and what each
/// was said with; how this machine's builds go; the conversation each session runs; which actions each conversation knows; and each revoke the watcher read in a member's conversation.
#[derive(Clone, Default, PartialEq)]
pub struct Roster {
    members: Vec<Member>,
    /// The name each session was last hired under, on the staff still or not.
    names: BTreeMap<String, String>,
    /// The harness each member was last hired in, by name, on the staff still or not.
    harnesses: BTreeMap<String, String>,
    /// The sessions fired, or replaced by the hire of another under their name, that hold no other place on the staff.
    pub fired: BTreeSet<String>,
    /// The members put to rest, by name.
    rests: BTreeMap<String, Rest>,
    /// The rests that ended, by the member's name.
    ended_rests: BTreeMap<String, Vec<Range<Timestamp>>>,
    /// The hold that stands, as the owner said it last.
    pub hold: Option<Hold>,
    /// The newest holds that no lift has ended.
    unlifted: Unlifted,
    /// Each word on how this machine's builds go, the last one the one that stands; empty before the first.
    pub quiet: Vec<Quieted>,
    /// By research and round, the manager's last yes to what it may cost.
    pub agreed: BTreeMap<(String, usize), Agreed>,
    /// By session, the conversation it runs; none for a session whose conversations `co` never heard of.
    pub running: BTreeMap<String, Running>,
    /// Which actions each conversation knows.
    holdings: Holdings,
    /// Who was given which seat.
    seats: Seats,
    /// By session, when the daemon last laid another conversation in its chat, one for its summary too.
    pub laid: BTreeMap<String, At>,
    /// By session, the folder that its chat ran in as the daemon last laid a conversation there.
    pub folders: BTreeMap<String, String>,
    /// By session, what its chat has for a summary now.
    pub lent: BTreeMap<String, Lent>,
    /// By action, each time that is over in which its conversation lay in a chat for a summary alone, with that chat's session.
    loans: BTreeMap<Action, Vec<(String, Range<Timestamp>)>>,
    /// The prompts that lifted a hold or a stop.
    pub lifts: BTreeSet<String>,
    /// The prompts and words that let rows go on under a hold: none of them lifts the hold itself.
    let_by: BTreeSet<String>,
    /// By session, when the owner last said that its stop is lifted.
    pub lifted: BTreeMap<String, At>,
    /// The owner's revokes, each prompt once, in the order first read.
    pub revokes: Vec<Prompted>,
    /// When the owner's latest hold began, lifted or not.
    last_held: Option<At>,
    /// Each stretch of a hold that ended, by a lift or by a hold said with other exceptions, oldest first.
    pub ended_holds: Vec<EndedHold>,
    /// When the stretch of the standing hold with its exceptions began.
    stretch: Option<At>,
    /// The prompts and the words that said a hold, lifted or not.
    holds: BTreeSet<String>,
}

/// The sessions that no work or notice goes to, as [`Roster::gone`] alone finds them: a member who is switched off runs
/// no task, as one who left the staff does. A session that a task names and the staff never held is not among them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Absent {
    gone: BTreeSet<String>,
    /// Those put to rest. What they have in hand stays theirs, and they run no task meanwhile.
    resting: BTreeSet<String>,
}

impl Absent {
    /// Whether nothing goes to `session`.
    pub fn has(&self, session: &str) -> bool {
        self.gone.contains(session)
    }

    /// Whether `session` runs no task now: it is gone or rests.
    pub fn runs_nothing(&self, session: &str) -> bool {
        self.has(session) || self.resting.contains(session)
    }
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
            let change =
                serde_json::from_str(line).map_err(|source| RosterError::Line {
                    line: number + 1,
                    source,
                })?;
            roster.apply(change);
        }
        Ok(roster)
    }
}

impl Roster {
    /// The roster the store's log records.
    pub fn of(tasks: &(impl Tasks + ?Sized)) -> Result<Roster, RosterError> {
        Change::log_text(tasks)?.parse()
    }

    /// The Claude conversation that the session above `chain`'s command runs, by `records` and by what this log says the
    /// session began last ([`SessionRecords::conversation`]).
    pub fn conversation(
        &self,
        records: &SessionRecords,
        chain: &[Proc],
    ) -> Option<String> {
        let (session, _) = records.claude_session(chain)?;
        let began = self
            .running
            .get(&session)
            .map(|running| running.conversation.as_str());
        records.conversation(chain, began)
    }

    /// The roster once `change` is written.
    pub fn after(&self, change: impl Into<Change>) -> Roster {
        let mut after = self.clone();
        after.apply(change.into());
        after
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
                self.ends_rest(&name, at);
                self.names.insert(session.clone(), name.clone());
                self.harnesses.insert(name.clone(), harness.clone());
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
            Change::Fired { at, name } => {
                self.ends_rest(&name, at);
                if let Some(at) = self.members.iter().position(|m| m.name == name) {
                    let gone = self.members.remove(at);
                    self.leaves(gone.session);
                }
            }
            Change::Held {
                at,
                entry,
                words,
                except,
            } => {
                self.holds.insert(entry.clone());
                match self.hold.take() {
                    None => {
                        self.last_held = Some(at);
                        self.stretch = Some(at);
                    }
                    Some(standing) => self.turns(standing.except, &except, at),
                }
                let hold = Hold {
                    at,
                    entry,
                    words,
                    except,
                };
                self.unlifted.add(&hold);
                self.hold = Some(hold);
            }
            Change::LetGo(LetGo {
                at, entry, rows, ..
            }) => {
                // A hold of every turn says that nothing goes on: no row loosens it.
                if let Some(mut hold) = self.hold.take() {
                    if !hold.of_every_turn() {
                        let except = hold.except.with(&rows);
                        let before = mem::replace(&mut hold.except, except);
                        self.turns(before, &hold.except, at);
                        self.let_by.insert(entry);
                    }
                    self.hold = Some(hold);
                }
            }
            Change::Quiet(quieted) => self.quiet.push(quieted),
            Change::Rest(rest) => {
                self.rests.insert(rest.name.clone(), rest);
            }
            Change::RestEnd(end) => self.ends_rest(&end.name, end.at),
            Change::Agreed(agreed) => {
                let round = (agreed.research.clone(), agreed.round);
                self.agreed.insert(round, agreed);
            }
            Change::Began(Began {
                at,
                session,
                conversation,
                empty,
            }) => {
                self.holdings.runs(&conversation, &session, at);
                let running = self.running.entry(session).or_insert_with(|| Running {
                    conversation: conversation.clone(),
                    since: at,
                    ended: BTreeSet::new(),
                });
                let before = mem::replace(&mut running.conversation, conversation);
                if empty {
                    running.since = at;
                    running.ended.insert(before);
                }
                running.ended.remove(&running.conversation);
            }
            Change::Holds(holds) => self.holdings.add(holds),
            Change::Answers(answers) => self.holdings.answers(answers),
            Change::Assigned(assigned) => self.seats.assign(assigned),
            Change::Released(released) => self.seats.release(released),
            Change::Laid(Laid {
                at,
                session,
                folder,
                anew,
                began,
            }) => {
                if let Some(running) = self.running.get(&session) {
                    self.holdings
                        .laid(&running.conversation, anew.then_some(Some(at)).or(began));
                }
                if let Some(folder) = folder {
                    self.folders.insert(session.clone(), folder);
                }
                self.laid.insert(session, at);
            }
            Change::Lent(lent) => {
                self.folders
                    .insert(lent.session.clone(), lent.folder.clone());
                // A person's stop came along with the conversation, given to whoever ran it then.
                if let Some(before) = self.lent.remove(&lent.session) {
                    let loan = Timestamp::from(before.at)..Timestamp::from(lent.at);
                    for action in before.actions {
                        let loan = (before.session.clone(), loan.clone());
                        self.loans.entry(action).or_default().push(loan);
                    }
                }
                if !lent.actions.is_empty() {
                    self.laid.insert(lent.session.clone(), lent.at);
                    self.lent.insert(lent.session.clone(), lent);
                }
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
            Change::Lifted {
                at, entry, stops, ..
            } => {
                self.lifts.insert(entry);
                match stops {
                    Some(Stops { said, members }) => {
                        self.lifted.extend(members.into_iter().map(|m| (m, said)))
                    }
                    None => {
                        let ended = self.hold.take().zip(self.stretch.take()).map(
                            |(hold, began)| EndedHold {
                                began,
                                ended: at,
                                except: hold.except,
                            },
                        );
                        self.ended_holds.extend(ended);
                        self.unlifted = Unlifted::default();
                    }
                }
            }
            Change::Other => {}
        }
    }

    /// Ends the stretch of the standing hold under `before` at `at`, where `after` names other rows and tasks.
    fn turns(&mut self, before: Except, after: &Except, at: At) {
        if before == *after {
            return;
        }
        let ended = self.stretch.map(|began| EndedHold {
            began,
            ended: at,
            except: before,
        });
        self.ended_holds.extend(ended);
        self.stretch = Some(at);
    }

    /// Notes that `session` left a place on the staff: it is fired unless it holds another.
    fn leaves(&mut self, session: String) {
        if self.by_session(&session).is_none() {
            self.fired.insert(session);
        }
    }

    /// The members on the staff, in the order hired.
    pub fn members(&self) -> &[Member] {
        &self.members
    }

    /// Whether one member is the whole staff, whom no other can review.
    pub fn is_of_one(&self) -> bool {
        self.members.len() == 1
    }

    /// The standing members as review seats fall to them, in the order hired, `limits` keeping each from the seats it
    /// never takes; none of a member put to rest.
    pub fn seating(&self, limits: &StaffLimits) -> Seating {
        Seating {
            sitters: self
                .members
                .iter()
                .filter(|member| self.rest_of(&member.name).is_none())
                .map(|member| Sitter {
                    session: member.session.clone(),
                    name: member.name.clone(),
                    position: CompanyRoles::position_of(&member.role).to_owned(),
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

    /// Each session that left the staff.
    pub fn former(&self) -> impl Iterator<Item = Left<'_>> {
        self.fired.iter().filter_map(|session| self.left(session))
    }

    /// The harness each member was last hired in, by name, those included who left the staff.
    pub fn harnesses(&self) -> impl Iterator<Item = (&str, &str)> {
        self.harnesses
            .iter()
            .map(|(name, harness)| (name.as_str(), harness.as_str()))
    }

    /// The member whose session is `session`, if on the staff.
    pub fn by_session(&self, session: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.session == session)
    }

    /// The owner's hold of all work at `now`, on `proof`, also while one stands, so that nothing the owner said before
    /// lifts it. A hold that stands refuses, with its own line, words that said a hold already.
    pub fn hold(
        &self,
        proof: &Proof<'_>,
        except: Except,
        now: Timestamp,
    ) -> Result<Hold, Refusal> {
        // Words that let a row go on which the standing hold stops lift a part of it: they come after it, as a lift's do.
        let loosens = self
            .hold
            .as_ref()
            .filter(|stands| !except.within(&stands.except));
        let Proven { entry, words, .. } = match loosens {
            Some(stands) => proof.after_hold(stands, &self.unlifted, &self.lifts)?,
            None => proof.any()?,
        };
        if let Some(stands) = self.hold.as_ref().filter(|_| self.held_by(&entry)) {
            return Err(Refusal::of(stands));
        }
        Ok(Hold {
            at: At::exact(now),
            entry,
            words,
            except,
        })
    }

    /// The `rows` that go on from `now` beside those the standing hold excepts, on `proof`, said after the words of that hold.
    /// One prompt or word may let several go.
    pub fn let_go(
        &self,
        proof: &Proof<'_>,
        rows: Except,
        now: Timestamp,
    ) -> Result<LetGo, Refusal> {
        let Some(hold) = &self.hold else {
            return Err(Refusal::new("no hold stands"));
        };
        if hold.of_every_turn() {
            return Err(Refusal::new(format!(
                "{hold}: it stops every turn, so no row goes on by its name. Say the hold again with --except"
            )));
        }
        if rows.within(&hold.except) {
            let named: Vec<&str> = rows.names().collect();
            return Err(Refusal::new(format!(
                "{} goes on already",
                named.join(", ")
            )));
        }
        let Proven { entry, words, .. } =
            proof.letting(hold, &self.unlifted, &self.lifts)?;
        Ok(LetGo {
            at: At::exact(now),
            entry,
            words,
            rows,
        })
    }

    /// The hold's end at `now`, on `proof`, said after the hold; each prompt or word lifts once.
    pub fn lift(&self, proof: &Proof<'_>, now: Timestamp) -> Result<Change, Refusal> {
        let Some(hold) = &self.hold else {
            return Err(Refusal::new("no hold stands"));
        };
        let used = self.lifts.union(&self.let_by).cloned().collect();
        let Proven { entry, words, .. } =
            proof.after_hold(hold, &self.unlifted, &used)?;
        Ok(Change::Lifted {
            at: At::exact(now),
            entry,
            words,
            stops: None,
        })
    }

    /// The end at `now` of the stops of members, each by its session with when it began, on `proof`, said after the
    /// newest; each prompt or word lifts once.
    pub fn lift_stops(
        &self,
        proof: &Proof<'_>,
        stops: &BTreeMap<String, Timestamp>,
        now: Timestamp,
    ) -> Result<Change, Refusal> {
        let since = stops
            .values()
            .max()
            .copied()
            .ok_or_else(|| Refusal::new("no stop to lift"))?;
        let Proven { entry, words, at } =
            proof.after(since, "hold or stop", &self.lifts)?;
        Ok(Change::Lifted {
            at: At::exact(now),
            entry,
            words,
            stops: Some(Stops {
                said: at,
                members: stops.keys().cloned().collect(),
            }),
        })
    }

    /// When the owner's latest hold began, lifted or not, however often it was said again since.
    pub fn last_held(&self) -> Option<At> {
        self.last_held
    }

    /// Whether the owner held all work at `at` or later, by a hold that was lifted again too.
    pub fn was_held_since(&self, at: At) -> bool {
        // A hold said again while the first one stood has a time of its own.
        let said = self.hold.as_ref().map(|hold| hold.at);
        self.last_held
            .into_iter()
            .chain(said)
            .any(|held| held >= at)
    }

    /// Whether the prompt or the word `entry` said a hold, lifted or not.
    pub fn held_by(&self, entry: &str) -> bool {
        self.holds.contains(entry)
    }

    /// The sessions no work or notice goes to: the fired, and the members `limits` keep off; and beside them those at rest.
    pub fn gone(&self, limits: &StaffLimits) -> Absent {
        let off = self
            .members
            .iter()
            .filter(|member| limits.off(&member.name).is_some());
        let gone = self.fired.iter().chain(off.map(|member| &member.session));
        Absent {
            gone: gone.cloned().collect(),
            resting: self.resting(),
        }
    }

    /// The standing managers neither among `gone` nor at rest, by session.
    pub fn managers_at_work(&self, gone: &Absent) -> impl Iterator<Item = &str> {
        let managers = self.members.iter().filter(|member| member.role == MANAGER);
        managers
            .map(|member| member.session.as_str())
            .filter(|session| !gone.runs_nothing(session))
    }

    /// Whether `session` runs in Claude Code: every session but a standing member's in another harness.
    pub fn is_claude(&self, session: &str) -> bool {
        self.by_session(session).is_none_or(|m| m.harness == CLAUDE)
    }

    /// The task's members who owe no answer on what they learned: everybody but its manager when it is quiet; else
    /// its standing team leads, assigned to run the rounds and merge, a member on a company brief (the red team, which
    /// gets its messages alone), and whoever was fired since. `build` says which roles are briefed.
    pub fn owe_none<'t>(
        &self,
        task: &'t Task,
        questions: &TaskQuestions,
        build: &Build,
    ) -> Result<BTreeSet<&'t str>, ConfigError> {
        if questions.quiet(task) {
            let members = task.members.iter().filter(|(_, role)| *role != MANAGER);
            return Ok(members.map(|(member, _)| member.as_str()).collect());
        }
        let leads: BTreeSet<&str> = self
            .members
            .iter()
            .filter(|m| CompanyRoles::position_of(&m.role) == TEAM_LEAD)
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
