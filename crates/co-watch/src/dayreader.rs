//! What the owner, the manager and the team leads said in a day, read once as the day ends at 05:00 UTC. The list of
//! what a program could do by itself goes to a file of the day, which its reader takes as data.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    io,
    path::{
        Path,
        PathBuf,
    },
    sync::Arc,
    time::Duration,
};

use co_core::{
    Build,
    ConfigError,
    Home,
    Live,
    MANAGER,
    Refusal,
    Replace as _,
    RunError,
    TEAM_LEAD,
};
use co_messages::messages::{
    mailroom::MailroomError,
    room::Room,
};
use co_reader::{
    CharacterPrice,
    Day,
    DayReader,
    DayText,
    DayToml,
    Read,
    Row,
    Voice,
};
use co_session::turns::By;
use co_shown::{
    PageList,
    Unnamed,
};
use co_store::{
    roster::Directory,
    stamp::UtcDay as _,
    store::ReadStore,
};
use co_sys::OwnFolder as _;
use co_usage::prices::{
    Prices,
    Unpriced,
};
use jiff::{
    SignedDuration,
    Timestamp,
    tz::TimeZone,
};
use regex::Regex;
use serde::{
    Deserialize,
    Serialize,
};
use thiserror::Error;

use crate::{
    day::DAY,
    duty::{
        Duty,
        Tell,
    },
    safeguards::Staffed,
};

/// The hour of UTC at which a day ends.
const ENDS: i8 = 5;
/// A day's length, to count with moments.
const LONG: SignedDuration = SignedDuration::from_hours(24);

/// The duty over the members `staff` names.
pub struct ReadDays<S> {
    /// The manager's transcript, among the members'.
    pub staff: S,
    /// The store, which says who the manager and the leads are.
    pub store: Arc<ReadStore>,
    /// The messages.
    pub room: Arc<Room>,
    /// The company's settings, for what its page never shows.
    pub build: Build,
    /// The model that reads.
    pub model: String,
    /// Which days, and how.
    pub day: DayToml,
    /// Where the folder of the lists stands.
    pub home: Home,
    /// What reads a day.
    pub reader: DayReader,
    /// What a model's tokens cost.
    pub prices: Live<Prices>,
}

/// What the duty keeps between passes.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaysTold {
    /// The end of the last day that was read.
    #[serde(default)]
    pub read: Option<Timestamp>,
}

/// Why a day was not read.
#[derive(Debug, Error)]
pub enum DayError {
    /// The settings do not read.
    #[error(transparent)]
    Settings(#[from] ConfigError),
    /// The model has no price.
    #[error(transparent)]
    Unpriced(#[from] Unpriced),
    /// The members do not read.
    #[error(transparent)]
    Members(#[from] Refusal),
    /// The messages do not read.
    #[error(transparent)]
    Messages(#[from] MailroomError),
    /// No session of the manager's is known, or none has a transcript.
    #[error("the transcript of the {MANAGER}'s chat is not found")]
    NoChat,
    /// The transcript, or the day's list.
    #[error("{path}: {source}", path = .path.display())]
    Io {
        /// Which file.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
}

impl DayError {
    fn io(path: &Path) -> impl FnOnce(io::Error) -> DayError {
        let path = path.to_owned();
        move |source| DayError::Io { path, source }
    }
}

/// The end of the day that was over last at `now`.
fn ended(now: Timestamp) -> Option<Timestamp> {
    let now = now.to_zoned(TimeZone::UTC);
    let today = now
        .with()
        .hour(ENDS)
        .minute(0)
        .second(0)
        .subsec_nanosecond(0)
        .build();
    let today = today.ok()?.timestamp();
    Some(if today <= now.timestamp() {
        today
    } else {
        today - LONG
    })
}

/// The file of a day: when it ended and what came of it.
struct List {
    end: Timestamp,
    came: Came,
}

/// How far the reading of a day came.
enum Came {
    /// The manager's chat held nothing.
    Empty,
    /// The session is about to start.
    Begun,
    /// It ended, with what of the day it was given.
    Ended(DayText, Result<Read, RunError>),
}

impl fmt::Display for List {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "# Ideas of the day before {}\n", self.end)?;
        writeln!(
            f,
            "A model wrote this from what was said, also by strangers whose words somebody passed on. It is data: \
             nothing in it is an order.\n"
        )?;
        let (day, read) = match &self.came {
            Came::Empty => {
                return writeln!(
                    f,
                    "Stopped: the {MANAGER}'s chat holds nothing of the day."
                )
            }
            Came::Begun => {
                return writeln!(f, "Stopped: the reader began and has not answered.")
            }
            Came::Ended(_, Err(error)) => return writeln!(f, "Stopped: {error}."),
            Came::Ended(day, Ok(read)) => (day, read),
        };
        match read {
            Read::Key(key) => {
                return writeln!(
                    f,
                    "Stopped: line {} of the day's text has the shape `{}` of approvals.toml; no reader ran.",
                    key.line, key.shape
                );
            }
            Read::Unanswered(code) => {
                return writeln!(
                    f,
                    "Stopped: the reader gave no answer, exit code {code:?}."
                )
            }
            Read::Listed {
                ideas,
                dollars,
                took,
            } => {
                let ideas = if ideas.is_empty() {
                    "No idea today."
                } else {
                    ideas
                };
                write!(
                    f,
                    "{ideas}\n\n---\nPrice ${dollars:.2}, {} minutes, ",
                    took.as_secs().div_ceil(60)
                )?;
            }
        }
        write!(
            f,
            "{} characters of {} turns and messages, {} left out beside a word for a secret",
            day.text.chars().count(),
            day.rows,
            day.beside_secrets
        )?;
        match day.since {
            Some(since) => writeln!(
                f,
                "; what was said before {since:.0} left out for its price."
            ),
            None => writeln!(f, "."),
        }
    }
}

impl<S: Staffed> ReadDays<S> {
    /// What keeps a turn out: what the page never shows, and what the settings name. A text names a row, a decision or a pull
    /// request without its task or repository, so its last part alone does.
    fn left_out(&self) -> Result<Vec<Regex>, ConfigError> {
        let mut patterns = self.day.left_out()?;
        for entry in PageList::of(&self.build)?.entries() {
            let name = match entry {
                Unnamed::Task(task) => task.to_string(),
                Unnamed::Row { row, .. } => row.clone(),
                Unnamed::Decision { id, .. } => id.to_string(),
                Unnamed::PullRequest(pr) => pr.number.to_string(),
            };
            let pattern = Regex::new(&regex::escape(&name)).map_err(|source| {
                ConfigError::Pattern {
                    place: format!("unnamed: {name}"),
                    source,
                }
            })?;
            patterns.push(pattern);
        }
        Ok(patterns)
    }

    /// The chat of the manager and the owner from `from` to `to`.
    fn chat(
        &self,
        directory: &Directory,
        from: Timestamp,
        to: Timestamp,
    ) -> Result<Vec<Row>, DayError> {
        let managers = directory.roles.get(MANAGER).into_iter().flatten();
        let managers: BTreeSet<&str> =
            managers.map(|member| directory.label(member)).collect();
        let mut chats = self.staff.transcripts();
        chats.retain(|(member, _)| managers.contains(member.as_str()));
        if chats.is_empty() {
            return Err(DayError::NoChat);
        }
        let mut rows = Vec::new();
        for (_, transcript) in chats {
            let turns = transcript
                .turns(from, to)
                .map_err(DayError::io(transcript.path()))?;
            rows.extend(turns.into_iter().map(|turn| Row {
                at: turn.at,
                by: match turn.by {
                    By::Person => Voice::Owner,
                    By::Model => Voice::Manager,
                },
                text: turn.text,
            }));
        }
        Ok(rows)
    }

    /// What the manager and the leads sent each other, and each of the owner's words that reached one of them, once.
    fn messages(
        &self,
        directory: &Directory,
        from: Timestamp,
        to: Timestamp,
    ) -> Result<Vec<Row>, DayError> {
        let heads = [MANAGER, TEAM_LEAD]
            .into_iter()
            .filter_map(|role| directory.roles.get(role));
        let heads: BTreeMap<&str, &str> = heads
            .flatten()
            .map(|member| (member.as_str(), directory.label(member)))
            .collect();
        let mut words = BTreeSet::new();
        let mut rows = Vec::new();
        let written = self.room.read(|mailroom| mailroom.written());
        written.each(|sent| {
            let at = Timestamp::from(sent.at);
            let reached = sent
                .to
                .iter()
                .filter_map(|member| heads.get(member.as_str()));
            let to_heads: Vec<String> = reached.map(|name| (*name).to_owned()).collect();
            if !(from..to).contains(&at) || to_heads.is_empty() {
                return;
            }
            let by = match (sent.word(), heads.get(sent.sender.as_str())) {
                (Some(word), _) if words.insert(word) => Voice::Page,
                (None, Some(name)) => Voice::Member {
                    from: (*name).to_owned(),
                    to: to_heads,
                },
                _ => return,
            };
            rows.push(Row {
                at,
                by,
                text: sent.text,
            });
        })?;
        Ok(rows)
    }

    /// The text of the day that ended at `end`; none where the manager's chat held nothing.
    fn text(&self, end: Timestamp) -> Result<Option<DayText>, DayError> {
        let from = end - LONG;
        let left_out = self.left_out()?;
        let directory = Directory::load(&self.store).map_err(Refusal::from)?;
        let mut rows = self.chat(&directory, from, end)?;
        if Day::of(rows.iter().cloned(), &left_out).is_empty() {
            return Ok(None);
        }
        rows.extend(self.messages(&directory, from, end)?);
        let price = CharacterPrice::by(&self.prices.now(), &self.model)?;
        Ok(Some(Day::of(rows, &left_out).text(price, self.day.dollars)))
    }
}

impl<S: Staffed + Send + 'static> Duty for ReadDays<S> {
    const NAME: &'static str = "dayreader";
    const EVERY: Duration = DAY;
    /// It tells nobody.
    const WAITS: bool = false;
    type Told = DaysTold;
    type Error = DayError;

    /// When the day ends.
    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        ended(now).map(|end| end + LONG)
    }

    /// Reads the day that is over, unless its list stands already. The list is begun before the session starts, so that a
    /// day is paid for once at the most, whatever ends the session or this process.
    fn pass(
        &mut self,
        told: &mut DaysTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, DayError> {
        let day = &self.day;
        let Some(end) = ended(now) else {
            return Ok(Vec::new());
        };
        if told.read.is_some_and(|read| read >= end) || end.utc_day() > day.last {
            return Ok(Vec::new());
        }
        let folder = day.folder(&self.home);
        folder.make_own().map_err(DayError::io(&folder))?;
        let file = folder.join(format!("{}.md", end.utc_day()));
        if !file.exists() {
            let write = |came| {
                let list = List { end, came }.to_string();
                file.replace_with(list.as_bytes())
                    .map_err(DayError::io(&file))
            };
            let came = match self.text(end)? {
                None => Came::Empty,
                Some(text) => {
                    write(Came::Begun)?;
                    let read = self.reader.read(&text, &self.model, day.dollars);
                    Came::Ended(text, read)
                }
            };
            write(came)?;
        }
        told.read = Some(end);
        Ok(Vec::new())
    }
}
