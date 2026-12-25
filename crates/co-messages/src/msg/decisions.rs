//! `msg.decisions`: the owner's decisions that hold for a member's open rows, and new ones that hold wider than for one
//! task. A new one reaches the member once, as a notice of the watcher's, and a line of the message log keeps how far it was told.

use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use co_core::company::OWNER;
use co_core::daemon::Route;
use co_core::{At, Build, Clock, CompanySession, FileStamp, HookRoom, Refusal, TaskId, Whole as _};
use co_ledger::Projects;
use co_ledger::decisions::{
    Heard, Held, KeptLedger, Ledger, Level, Line, Moment, OwnRows, ReadLedger, Since, WORDS_DECIDE, Work,
};
use co_store::log::LogRow as _;
use co_store::store::{CURRENT, ReadStore};
use co_store::task::{TaskFile, Tasks};
use co_store::{Plan, Row};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::{Deserialize, Serialize};

use crate::answer::{Answer, Asking};
use crate::members::{KeptStaff, Staff as _};
use crate::messages::WatcherNotice;
use crate::messages::record::{Record, Wake};
use crate::messages::room::Room;
use crate::messages::shown::DecisionsShown;

/// `msg.decisions`: the text of the decisions that hold for the caller's open rows, which counts as shown; none when
/// there is none, or for the new ones, which come as a message.
pub struct DecisionsRoute;

impl Route for DecisionsRoute {
    const NAME: &'static str = "msg.decisions";
    type Ask = DecisionsAsk;
    type Answer = Option<String>;
}

/// What `msg.decisions` is asked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DecisionsAsk {
    /// Those the caller was not shown: all that hold, for one that nothing was ever shown to. They come as a message.
    New,
    /// All that hold, for a session that starts without its earlier context, within the room of its text.
    InForce(HookRoom),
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
    /// Sends `member` a notice of those it was not shown, if there is any, recorded as shown with it; the decisions log
    /// as far as it was read, none while there is none.
    fn tell(&self, member: &CompanySession) -> Result<Option<LogEnd>, Refusal>;
    /// The text of all that hold for `member`'s open rows, within `room`, recorded as shown; none when there is none.
    fn in_force(&self, member: &CompanySession, room: HookRoom) -> Result<Option<String>, Refusal>;
}

/// The decisions of the company's store, their log and each plan read again only once it changed.
pub struct StoreDecisions {
    /// The store, for the log and the plans.
    store: Arc<ReadStore>,
    /// The tasks each member is on.
    staff: Arc<KeptStaff>,
    /// Which project each repository is part of.
    build: Build,
    /// The daemon's mailroom, which keeps how far each member was shown them.
    room: Arc<Room>,
    clock: Arc<dyn Clock + Send + Sync>,
    ledger: KeptLedger,
    /// The plans of the open tasks as last read.
    plans: Mutex<HashMap<TaskId, KeptPlan>>,
    /// Each member's last look for new ones.
    looked: Mutex<HashMap<CompanySession, Looked>>,
}

/// A look that told a member all there was.
struct Looked {
    /// The store's journal before it.
    journal: FileStamp,
    log: Option<LogEnd>,
}

/// A plan as one read found it.
struct KeptPlan {
    stamp: FileStamp,
    rows: Arc<[Row]>,
}

/// The plan rows of each open task a member is on.
type Plans = Vec<(TaskId, Arc<[Row]>)>;

/// What a member is shown now, and the line that records it.
struct Look {
    ledger: Arc<Ledger>,
    log: Option<LogEnd>,
    /// The line of the last time; none for a member nothing was ever shown to.
    last: Option<DecisionsShown>,
    shown: DecisionsShown,
    plans: Plans,
}

impl StoreDecisions {
    /// Those of `store`, for the members `staff` keeps, shown as `room` records.
    pub fn of(
        store: Arc<ReadStore>,
        staff: Arc<KeptStaff>,
        build: Build,
        room: Arc<Room>,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> StoreDecisions {
        StoreDecisions {
            ledger: KeptLedger::of(Arc::clone(&store)),
            store,
            staff,
            build,
            room,
            clock,
            plans: Mutex::default(),
            looked: Mutex::default(),
        }
    }

    /// The decisions as the log holds them now, and where it ends; empty without a log.
    fn ledger(&self) -> Result<(Arc<Ledger>, Option<LogEnd>), Refusal> {
        let ReadLedger { ledger, stamp } = self.ledger.read()?;
        let end = stamp.map(|stamp| LogEnd {
            file: self.store.root().join(Line::FOLDER).join(CURRENT),
            end: stamp.length,
        });
        Ok((ledger, end))
    }

    /// How the store's journal stands, which each write of a decision, a plan or the staff adds to; none without one.
    fn journal(&self) -> Result<Option<FileStamp>, Refusal> {
        let Some(file) = self.store.journal()? else {
            return Ok(None);
        };
        FileStamp::of(&file).map_err(|error| Refusal::new(format!("the store's journal does not read: {error}")))
    }

    /// The plan rows of each open task `member` is on, and the open ones it owns. A plan that does not read has none.
    fn rows(&self, member: &CompanySession) -> Result<(OwnRows, Plans), Refusal> {
        let named: Vec<(TaskId, String)> = self.staff.read(|index, _| {
            let named = index
                .open()
                .filter_map(|task| Some((task.id.parse().ok()?, task.names.get(member.as_str())?.clone())));
            named.collect()
        })?;
        let mut kept = self.plans.lock().whole();
        let (mut own, mut plans) = (OwnRows::default(), Vec::new());
        for (task, name) in named {
            match self.plan(&mut kept, &task) {
                Ok(rows) => {
                    own.add(&task, &rows, &name);
                    plans.push((task, rows));
                }
                Err(error) => tracing::warn!(%task, %error, "co daemon: a plan does not read; its decisions wait"),
            }
        }
        Ok((own, plans))
    }

    /// The rows of `task`'s plan, by its last read in `plans` while its file stands as it stood. The file is stamped
    /// before it is read, so one written meanwhile is read again.
    fn plan(&self, plans: &mut HashMap<TaskId, KeptPlan>, task: &TaskId) -> Result<Arc<[Row]>, Refusal> {
        let file = self.store.root().join(task.as_str()).join(TaskFile::Plan.name());
        let stamp = FileStamp::of(&file)
            .map_err(|error| Refusal::new(format!("{}: {error}", file.display())))?
            .ok_or_else(|| Refusal::new(format!("{} is missing", file.display())))?;
        if let Some(kept) = plans.get(task).filter(|kept| kept.stamp == stamp) {
            return Ok(Arc::clone(&kept.rows));
        }
        let plan = Plan::from(self.store.text(task.as_str(), TaskFile::Plan)?.as_str());
        let rows: Arc<[Row]> = plan.rows().into();
        let kept = KeptPlan {
            stamp,
            rows: Arc::clone(&rows),
        };
        plans.insert(task.clone(), kept);
        Ok(rows)
    }

    /// `member`'s look at `now`.
    fn look(&self, member: &CompanySession, now: Timestamp) -> Result<Look, Refusal> {
        let (ledger, log) = self.ledger()?;
        let last = self
            .room
            .read(|mailroom| mailroom.decisions_shown(member.as_str()).cloned());
        let (rows, plans) = self.rows(member)?;
        let shown = DecisionsShown {
            member: member.as_str().to_owned(),
            up_to: ledger.lines(),
            rows,
            wide: Some(ledger.lines()),
            at: At::exact(now),
        };
        Ok(Look {
            ledger,
            log,
            last,
            shown,
            plans,
        })
    }

    /// Of `look`'s decisions those that hold at `now` and were not shown by `since`.
    fn held<'l>(&self, look: &'l Look, since: Option<Since<'_>>, now: Timestamp) -> Vec<Held<'l>> {
        look.ledger.unseen(&look.shown.rows, since, &self.moment(look, now))
    }

    /// `now`, with the plans `look` read.
    fn moment(&self, look: &Look, now: Timestamp) -> Moment<'_, ReadStore> {
        look.plans.iter().fold(
            Moment::at(&*self.store, now.to_zoned(TimeZone::UTC).date()),
            |moment, (task, rows)| moment.open(task, Arc::clone(rows)),
        )
    }

    /// Of `look`'s decisions those that hold for `member` wider than for one task and came since it last heard of such
    /// ones; none for a member that never did, whose start tells how many there are.
    fn wide<'l>(&self, member: &CompanySession, look: &'l Look, now: Timestamp) -> Result<Vec<Held<'l>>, Refusal> {
        let last = look.last.as_ref().and_then(|last| last.wide);
        let Some(up_to) = last.filter(|up_to| *up_to < look.ledger.lines()) else {
            return Ok(Vec::new());
        };
        let projects = Projects::of(&self.build).map_err(|error| Refusal::new(error.to_string()))?;
        let work = self.staff.read(|index, _| {
            Work::of(
                index.open().filter(|task| task.names.contains_key(member.as_str())),
                &projects,
            )
        })?;
        let directory = self.staff.reach()?.directory;
        let heard = Heard {
            name: directory.label(member.as_str()),
            up_to,
        };
        Ok(look.ledger.unheard(&work, heard, &self.moment(look, now)))
    }

    /// Logs `shown`, and with it a notice of each of `texts`, unless another look recorded one since `last`; whether it did.
    fn record(
        &self,
        shown: DecisionsShown,
        last: Option<&DecisionsShown>,
        texts: Vec<String>,
    ) -> Result<bool, Refusal> {
        self.room
            .append(
                |mailroom| {
                    if mailroom.decisions_shown(&shown.member) != last {
                        return Ok::<_, Refusal>((Vec::new(), false));
                    }
                    let notice = |text| WatcherNotice::to_member(&shown.member, text, shown.at, Wake::Ride);
                    let mut records: Vec<Record> = mailroom.numbered(texts.into_iter().map(notice));
                    records.push(Record::DecisionsShown(shown));
                    Ok((records, true))
                },
                |_, recorded| recorded,
            )
            .map_err(|unappended| unappended.or(Refusal::from))
    }
}

impl Decisions for StoreDecisions {
    /// Of two looks at one moment only one sends the notice. While the store's journal stands as at the member's
    /// last look, as at most commands it runs, nothing else is read. A store without a journal is read each time.
    fn tell(&self, member: &CompanySession) -> Result<Option<LogEnd>, Refusal> {
        let journal = self.journal()?;
        let looked = self.looked.lock().whole();
        if let Some(looked) = looked.get(member).filter(|last| Some(last.journal) == journal) {
            return Ok(looked.log.clone());
        }
        drop(looked);
        let now = self.clock.now();
        let look = self.look(member, now)?;
        let held = self.held(&look, look.last.as_ref().map(DecisionsShown::since), now);
        let wide = self.wide(member, &look, now)?;
        let lists = [(Which::New, &held), (Which::Wide, &wide)].map(|(which, held)| List { which, held });
        let texts = lists.iter().filter_map(|list| list.within(HookRoom::hook().half()));
        let texts: Vec<String> = texts.collect();
        // A row given up is no news, but a row that comes back to its owner is.
        let last = look.last.as_ref();
        let kept = last.is_some_and(|last| last.rows == look.shown.rows && last.wide.is_some());
        let news = !texts.is_empty() || !kept;
        // Where another look came first, which may have read less, the next post looks again.
        let told = !news || self.record(look.shown, look.last.as_ref(), texts)?;
        if let Some(journal) = journal.filter(|_| told) {
            let looked = Looked {
                journal,
                log: look.log.clone(),
            };
            self.looked.lock().whole().insert(member.clone(), looked);
        }
        Ok(look.log)
    }

    fn in_force(&self, member: &CompanySession, room: HookRoom) -> Result<Option<String>, Refusal> {
        let now = self.clock.now();
        let mut look = self.look(member, now)?;
        // This text has none of the wider ones, so those that came since still come as a message.
        if let Some(last) = &look.last {
            look.shown.wide = last.wide.or(look.shown.wide);
        }
        let held = self.held(&look, None, now);
        let list = List {
            which: Which::InForce,
            held: &held,
        };
        let text = list.within(room);
        if text.is_some() {
            self.record(look.shown, look.last.as_ref(), Vec::new())?;
        }
        Ok(text)
    }
}

impl<D: Decisions + ?Sized> Answer<DecisionsRoute> for Arc<D> {
    fn answer(&self, asking: &Asking, ask: DecisionsAsk) -> Result<Option<String>, Refusal> {
        match ask {
            DecisionsAsk::New => self.tell(&asking.member).map(|_| None),
            DecisionsAsk::InForce(room) => self.in_force(&asking.member, room),
        }
    }
}

/// Which decisions a list holds.
#[derive(Clone, Copy)]
enum Which {
    New,
    /// New ones for the company, a project or a repository.
    Wide,
    InForce,
}

/// Decisions under their heading, a line each.
struct List<'l> {
    which: Which,
    held: &'l [Held<'l>],
}

impl List<'_> {
    /// Its text whole where `room` takes it; else with those for the whole task counted, or all of them, each count
    /// with the commands that print them; none when there is none, or no such text fits.
    fn within(&self, mut room: HookRoom) -> Option<String> {
        if self.held.is_empty() {
            return None;
        }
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
        let whom = match self.which {
            Which::New => "your open rows, not shown to you before",
            Which::Wide => "the company, or a project or a repository of yours, new since you last heard",
            Which::InForce => "your open rows",
        };
        format!("{} of {OWNER}'s decisions that hold for {whom}", self.held.len())
    }

    /// The commands that print all that holds for the tasks and the wider levels of its decisions.
    fn commands(&self) -> String {
        let commands = self.held.iter().map(|held| match held.reach.level() {
            Level::Task { task, .. } => format!("`co decision list {task}`"),
            Level::Repository(repo) => format!("`co decision list --for {repo}`"),
            Level::Project(project) => format!("`co decision list --for {project}`"),
            Level::Company => "`co decision list --for company`".to_owned(),
        });
        let commands: BTreeSet<String> = commands.collect();
        commands.into_iter().collect::<Vec<String>>().join(", ")
    }
}

impl fmt::Display for List<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}. {}", self.heading(), *WORDS_DECIDE)?;
        self.held.iter().try_for_each(|held| write!(f, "\n- {}", held.line()))
    }
}
