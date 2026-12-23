//! `msg.decisions`: the owner's decisions that hold for a member's open rows, each shown to it once, and the line of
//! the message log that keeps how far it was shown them.

use std::collections::BTreeSet;
use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::os::unix::fs::MetadataExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};

use co_core::company::OWNER;
use co_core::daemon::Route;
use co_core::{At, Clock, CompanySession, HookRoom, Plan, Refusal, TaskId};
use co_ledger::decisions::{Held, LOG, Ledger, Level, Moment, OwnRows, WORDS_DECIDE};
use co_store::store::{CURRENT, Store};
use co_store::task::{TaskFile, Tasks};
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::answer::{Answer, Asking};
use crate::members::KeptStaff;
use crate::messages::record::Record;
use crate::messages::room::Room;
use crate::messages::shown::DecisionsShown;

/// `msg.decisions`: the text of the decisions that hold for the caller's open rows, which counts as shown; none when
/// there is none to show.
pub struct DecisionsRoute;

impl Route for DecisionsRoute {
    const NAME: &'static str = "msg.decisions";
    type Ask = DecisionsAsk;
    type Answer = Option<String>;
}

/// What `msg.decisions` is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DecisionsAsk {
    /// Which of them.
    pub which: Which,
    /// The room left for them in the caller's text.
    pub room: HookRoom,
}

/// Which decisions a member is shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Which {
    /// Those it was not shown. A member nothing was ever shown to starts at the end of the log.
    New,
    /// All that hold, for a session that starts without its earlier context.
    InForce,
}

/// The decisions one look found for a member.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Found {
    /// Their text; none when there is none to show.
    pub text: Option<String>,
    /// Whether some did not fit the room and wait for the next look.
    pub left: bool,
    /// The log they were read from; none while there is none.
    pub log: Option<LogEnd>,
}

/// A log file and how much of it was read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogEnd {
    /// The file.
    pub file: PathBuf,
    /// The bytes read.
    pub end: u64,
}

/// Where the daemon finds the decisions for its members.
pub trait Decisions: Send + Sync {
    /// What `member` is shown now, recorded as shown.
    fn show(&self, member: &CompanySession, ask: DecisionsAsk) -> Result<Found, Refusal>;
}

/// The decisions of the company's store, their log read again only once it changed.
pub struct StoreDecisions {
    /// The store, for the log and the plans.
    store: Arc<Store>,
    /// The tasks each member is on.
    staff: Arc<KeptStaff>,
    /// The daemon's mailroom, which keeps how far each member was shown them.
    room: Arc<Room>,
    clock: Arc<dyn Clock + Send + Sync>,
    read: Mutex<Option<Read>>,
}

/// The log as one read found it.
struct Read {
    stamp: Stamp,
    ledger: Arc<Ledger>,
}

/// A log file's identity and length: every line grows it, and another file is another log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Stamp {
    device: u64,
    inode: u64,
    length: u64,
}

impl StoreDecisions {
    /// Those of `store`, for the members `staff` keeps, shown as `room` records.
    pub fn of(
        store: Arc<Store>,
        staff: Arc<KeptStaff>,
        room: Arc<Room>,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> StoreDecisions {
        StoreDecisions {
            store,
            staff,
            room,
            clock,
            read: Mutex::default(),
        }
    }

    /// The decisions as the log holds them now, and where it ends; empty without a log. The file is stamped before it
    /// is read, so a line written meanwhile has the next look read it again.
    fn ledger(&self) -> Result<(Arc<Ledger>, Option<LogEnd>), Refusal> {
        let file = self.store.root().join(LOG.folder).join(CURRENT);
        let meta = match fs::metadata(&file) {
            Ok(meta) => meta,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok((Arc::default(), None)),
            Err(error) => return Err(Refusal::new(format!("the decisions log does not read: {error}"))),
        };
        let stamp = Stamp {
            device: meta.dev(),
            inode: meta.ino(),
            length: meta.len(),
        };
        let end = Some(LogEnd {
            file,
            end: stamp.length,
        });
        let mut read = self.read.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(read) = read.as_ref().filter(|read| read.stamp == stamp) {
            return Ok((Arc::clone(&read.ledger), end));
        }
        let ledger = Arc::new(Ledger::of(&*self.store)?);
        *read = Some(Read {
            stamp,
            ledger: Arc::clone(&ledger),
        });
        Ok((ledger, end))
    }

    /// The open rows `member` owns in the plans of the open tasks. A plan that does not read has none.
    fn rows(&self, member: &CompanySession) -> Result<OwnRows, Refusal> {
        let named: Vec<(TaskId, String)> = self.staff.read(|index, _| {
            let named = index
                .open()
                .filter_map(|task| Some((task.id.parse().ok()?, task.names.get(member.as_str())?.clone())));
            named.collect()
        })?;
        let mut rows = OwnRows::default();
        for (task, name) in named {
            match self.store.text(task.as_str(), TaskFile::Plan) {
                Ok(text) => rows.add(&task, &Plan::from(text.as_str()), &name),
                Err(error) => tracing::warn!(%task, %error, "co daemon: a plan does not read; its decisions wait"),
            }
        }
        Ok(rows)
    }
}

impl Decisions for StoreDecisions {
    /// Of two looks at one moment only one shows what is new.
    fn show(&self, member: &CompanySession, DecisionsAsk { which, room }: DecisionsAsk) -> Result<Found, Refusal> {
        let (ledger, log) = self.ledger()?;
        let now = self.clock.now();
        let last = self
            .room
            .read(|mailroom| mailroom.decisions_shown(member.as_str()).cloned());
        let shown = DecisionsShown {
            member: member.as_str().to_owned(),
            up_to: ledger.lines(),
            rows: self.rows(member)?,
            at: At::exact(now),
        };
        let since = match which {
            Which::New => Some(last.as_ref().unwrap_or(&shown).since()),
            Which::InForce => None,
        };
        let moment = Moment::at(&*self.store, now.to_zoned(TimeZone::UTC).date());
        let held = ledger.unseen(&shown.rows, since, &moment);
        if held.is_empty() && last.is_some() {
            return Ok(Found {
                log,
                ..Found::default()
            });
        }
        let list = List { which, held: &held };
        let Some(text) = list.within(room) else {
            return Ok(Found {
                text: None,
                left: true,
                log,
            });
        };
        let first = self
            .room
            .append(
                |mailroom| {
                    let first = mailroom.decisions_shown(member.as_str()) == last.as_ref();
                    let records = first.then_some(Record::DecisionsShown(shown));
                    Ok::<_, Refusal>((records.into_iter().collect(), first))
                },
                |_, first| first,
            )
            .map_err(|unappended| unappended.or(|error| Refusal::new(error.to_string())))?;
        Ok(Found {
            text: Some(text).filter(|text| !text.is_empty() && (first || which == Which::InForce)),
            left: false,
            log,
        })
    }
}

impl<D: Decisions + ?Sized> Answer<DecisionsRoute> for Arc<D> {
    fn answer(&self, asking: &Asking, ask: DecisionsAsk) -> Result<Option<String>, Refusal> {
        Ok(self.show(&asking.member, ask)?.text)
    }
}

/// Decisions under their heading, a line each; empty when there is none.
struct List<'l> {
    which: Which,
    held: &'l [Held<'l>],
}

impl List<'_> {
    /// Its text whole where `room` takes it; else with those for the whole task counted, or all of them, each count
    /// with the commands that print them; none when no such text fits.
    fn within(&self, mut room: HookRoom) -> Option<String> {
        let whole = self.to_string();
        if room.take(&whole) {
            return Some(whole);
        }
        let for_rows: Vec<Held<'_>> = self
            .held
            .iter()
            .filter(|held| matches!(held.reach.level(), Level::Task { rows, .. } if !rows.is_empty()))
            .copied()
            .collect();
        let named = List {
            held: &for_rows,
            ..*self
        };
        let rest = self.held.len() - for_rows.len();
        let mixed = format!("{named}\n{rest} more for whole tasks: {}.", self.commands());
        if !for_rows.is_empty() && room.take(&mixed) {
            return Some(mixed);
        }
        let counted = format!("{}: {}.", self.heading(), self.commands());
        room.take(&counted).then_some(counted)
    }

    fn heading(&self) -> String {
        let new = match self.which {
            Which::New => ", not shown to you before",
            Which::InForce => "",
        };
        format!(
            "{} of {OWNER}'s decisions that hold for your open rows{new}",
            self.held.len()
        )
    }

    /// The commands that print all that holds for the tasks of its decisions.
    fn commands(&self) -> String {
        let tasks: BTreeSet<&TaskId> = self
            .held
            .iter()
            .filter_map(|held| match held.reach.level() {
                Level::Task { task, .. } => Some(task),
                Level::Repository(_) | Level::Project(_) | Level::Company => None,
            })
            .collect();
        let commands: Vec<String> = tasks
            .into_iter()
            .map(|task| format!("`co decision list {task}`"))
            .collect();
        commands.join(", ")
    }
}

impl fmt::Display for List<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.held.is_empty() {
            return Ok(());
        }
        write!(f, "{}. {}", self.heading(), *WORDS_DECIDE)?;
        self.held.iter().try_for_each(|held| write!(f, "\n- {}", held.line()))
    }
}
