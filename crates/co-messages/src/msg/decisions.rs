//! `msg.decisions`: the owner's decisions that hold for a member's open rows, and new ones that hold wider than for one
//! task. A new one reaches the member once, as a notice of the watcher's, and a line of the message log keeps how far it was told.

use std::{
    collections::{
        BTreeSet,
        HashMap,
    },
    fmt,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    Clock,
    CompanySession,
    FileStamp,
    HookRoom,
    Refusal,
    TaskId,
    Whole as _,
    company::OWNER,
    daemon::Route,
};
use co_ledger::{
    Projects,
    decisions::{
        Heard,
        Held,
        KeptLedger,
        Ledger,
        Level,
        Line,
        Moment,
        OwnRows,
        ReadLedger,
        RowName,
        WORDS_DECIDE,
        Work,
    },
};
use co_store::{
    Plan,
    action::Action,
    log::LogRow as _,
    settings::Settings,
    stamp::UtcDay as _,
    store::{
        CURRENT,
        ReadStore,
    },
    task::Tasks as _,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    answer::{
        Answer,
        Asking,
    },
    members::{
        KeptStaff,
        Staff as _,
    },
    messages::{
        WatcherNotice,
        mailroom::Mailroom,
        record::{
            Record,
            Wake,
        },
        room::Room,
        shown::DecisionsShown,
    },
};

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
    /// All that hold for the rows that go on, for a conversation that holds none of them, within the room of its text; those
    /// without room there follow as messages.
    InForce(HookRoom),
    /// The rows that a stop holds, for a conversation that goes on: what came since it was told comes as a message.
    GoesOn(HookRoom),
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
    /// The text of all that hold for those of `member`'s open rows that no stop of the owner's holds, within `room`,
    /// recorded as shown, and the names of the stopped ones; none when there is neither. Where they have no room, it counts
    /// them, and they come as messages.
    fn in_force(
        &self,
        member: &CompanySession,
        room: HookRoom,
    ) -> Result<Option<String>, Refusal>;
    /// The names of `member`'s open rows that a stop of the owner's holds, within `room`; none where none is held. It records
    /// nothing, so that [`Decisions::tell`] brings each decision that came since.
    fn stopped(
        &self,
        member: &CompanySession,
        room: HookRoom,
    ) -> Result<Option<String>, Refusal>;
}

/// The decisions of the company's store, their log and each plan read again only once it changed.
pub struct StoreDecisions {
    /// The store, for the log and the plans.
    store: Arc<ReadStore>,
    /// The tasks each member is on.
    staff: Arc<KeptStaff>,
    /// Which project each repository is part of, and whose chats go from piece to piece.
    settings: Settings,
    /// The daemon's mailroom, which keeps how far each member was shown them.
    room: Arc<Room>,
    clock: Arc<dyn Clock + Send + Sync>,
    ledger: KeptLedger,
    /// Each member's last look for new ones.
    looked: Mutex<HashMap<CompanySession, Looked>>,
}

/// A look that told a member all there was.
struct Looked {
    /// The store's journal before it.
    journal: FileStamp,
    /// All that its chat ran.
    runs: Vec<Action>,
    log: Option<LogEnd>,
}

/// The plan of each open task a member is on.
type Plans = Vec<(TaskId, Arc<Plan>)>;

/// How often a start looks again where another look of the same chat came first.
const LOOKS: usize = 3;

/// What a member is shown now, and the line that records it.
struct Look {
    ledger: Arc<Ledger>,
    log: Option<LogEnd>,
    /// The line of the last time; none for a member nothing was ever shown to.
    last: Option<DecisionsShown>,
    /// How far the conversation that its chat runs holds those wider than for one task: none of them where no line tells it. A
    /// chat that keeps one conversation for all has them as far as the member was shown them, and none where it never was.
    wide: Option<u64>,
    /// The last line of that conversation; for a chat that keeps one for all, the member's.
    mark: Option<DecisionsShown>,
    /// Those of its open rows that the conversation works on: all of them where the chat keeps one for all.
    own: OwnRows,
    shown: DecisionsShown,
    /// All that its chat runs.
    runs: Vec<Action>,
    /// Its open rows that a stop of the owner's holds, whose decisions wait.
    stopped: OwnRows,
    plans: Plans,
}

impl Look {
    /// The line that names the rows a stop holds, taking its room with the sentence before it; none without either.
    fn stopped_within(&self, room: &mut HookRoom) -> Option<String> {
        (!self.stopped.is_empty())
            .then(|| format!("Stopped, so do no work on them: {}.", self.stopped))
            .filter(|stopped| room.take(&format!("{}\n{stopped}", *WORDS_DECIDE)))
    }
}

impl StoreDecisions {
    /// Those of `store`, for the members `staff` keeps, shown as `room` records.
    pub fn of(
        store: Arc<ReadStore>,
        staff: Arc<KeptStaff>,
        settings: Settings,
        room: Arc<Room>,
        clock: Arc<dyn Clock + Send + Sync>,
    ) -> StoreDecisions {
        StoreDecisions {
            ledger: KeptLedger::of(Arc::clone(&store)),
            store,
            staff,
            settings,
            room,
            clock,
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
        FileStamp::of(&file).map_err(|error| {
            Refusal::new(format!("the store's journal does not read: {error}"))
        })
    }

    /// The plan rows of each open task `member` is on, and the open ones it owns. A plan that does not read has none.
    fn rows(&self, member: &CompanySession) -> Result<(OwnRows, Plans), Refusal> {
        let named: Vec<(TaskId, String)> = self.staff.read(|index, _| {
            let named = index.open().filter_map(|task| {
                Some((
                    task.id.parse().ok()?,
                    task.names.get(member.as_str())?.clone(),
                ))
            });
            named.collect()
        })?;
        let (mut own, mut plans) = (OwnRows::default(), Vec::new());
        for (task, name) in named {
            match self.plan(&task) {
                Ok(plan) => {
                    own.add(&task, plan.every(), &name);
                    plans.push((task, plan));
                }
                Err(error) => {
                    tracing::warn!(%task, %error, "co daemon: a plan does not read; its decisions wait")
                }
            }
        }
        Ok((own, plans))
    }

    /// `task`'s plan; refused where its file is missing or empty.
    fn plan(&self, task: &TaskId) -> Result<Arc<Plan>, Refusal> {
        let plan = self.store.plan(task.as_str())?;
        match plan.text().is_empty() {
            true => Err(Refusal::new(format!(
                "the plan of {task} is missing or empty"
            ))),
            false => Ok(plan),
        }
    }

    /// `member`'s look at `now`.
    fn look(&self, member: &CompanySession, now: Timestamp) -> Result<Look, Refusal> {
        let (ledger, log) = self.ledger()?;
        let exchanged = self.is_exchanged(member)?;
        let roster = self.store.roster()?;
        let session = member.as_str();
        let running = roster.running.get(session).filter(|_| exchanged);
        let known = running.map(|one| roster.known_to(session, &one.conversation));
        let keeper = known.and_then(Action::keeper);
        let began = running.and_then(|one| roster.conversation_began(&one.conversation));
        let (last, runs, mark) = self.room.read(|mailroom| {
            let last = mailroom.decisions_shown(session).cloned();
            let runs: Vec<Action> = mailroom.run_by(session).cloned().collect();
            let mark = match keeper {
                Some(keeper) => mailroom.decisions_shown_in(session, (keeper, began)),
                None => last.clone(),
            };
            (last, runs, mark)
        });
        let wide = mark.as_ref().and_then(|mark| mark.wide);
        let wide = wide.or(keeper.map(|_| 0));
        let (mut rows, plans) = self.rows(member)?;
        let stopped = match &roster.hold {
            Some(hold) => {
                rows.take_held(|task, row| hold.holds(task.as_str(), &row.to_string()))
            }
            None => OwnRows::default(),
        };
        let works_on = |task: &TaskId, row: &RowName| {
            let mut rows = known.into_iter().flatten().filter_map(|one| one.act.row());
            rows.any(|one| one.task == *task && one.row == row.to_string())
        };
        let own = match keeper {
            Some(_) => rows.clone().take_held(works_on),
            None => rows.clone(),
        };
        let shown = DecisionsShown {
            member: member.as_str().to_owned(),
            up_to: ledger.lines(),
            rows,
            here: None,
            wide: Some(ledger.lines()),
            kept_by: keeper.cloned(),
            began,
            at: At::exact(now),
        };
        Ok(Look {
            ledger,
            log,
            last,
            wide,
            mark,
            own,
            shown,
            runs,
            stopped,
            plans,
        })
    }

    /// Whether the chat of `member`, which goes from piece to piece, runs none now. Any other one would wait for good.
    fn is_between_pieces(&self, member: &CompanySession) -> Result<bool, Refusal> {
        let runs_nothing = |mailroom: &Mailroom| {
            mailroom.knows_runners() && mailroom.run_by(member.as_str()).next().is_none()
        };
        if !self.room.read(runs_nothing) {
            return Ok(false);
        }
        self.is_exchanged(member)
    }

    /// Whether the chat of `member` goes on with its next piece in the conversation of that piece.
    fn is_exchanged(&self, member: &CompanySession) -> Result<bool, Refusal> {
        let exchanged = self.staff.exchanged(&self.settings.now())?;
        Ok(exchanged.contains(member.as_str()))
    }

    /// Of `look`'s decisions those that are new at `now`: for a row that the conversation works on what that one does not hold,
    /// and for another row what the member was shown nowhere.
    fn new<'l>(&self, look: &'l Look, now: Timestamp) -> Vec<Held<'l>> {
        let moment = self.moment(look, now);
        let mark = look.mark.as_ref().map(DecisionsShown::since_here);
        let mut new = look.ledger.unseen(&look.own, mark, &moment);
        let last = look.last.as_ref().map(DecisionsShown::since);
        let others = look.ledger.unseen(&look.shown.rows, last, &moment);
        new.extend(
            others
                .into_iter()
                .filter(|held| !look.own.under(held.reach.level())),
        );
        new.sort_by(|one, other| one.decision.id.cmp(&other.decision.id));
        new
    }

    /// `now`, with the plans `look` read.
    fn moment(&self, look: &Look, now: Timestamp) -> Moment<'_, ReadStore> {
        look.plans.iter().fold(
            Moment::at(&*self.store, now.utc_day()),
            |moment, (task, plan)| moment.open(task, Arc::clone(plan)),
        )
    }

    /// Of `look`'s decisions those that hold for `member` wider than for one task and came since the conversation that
    /// its chat runs last had such ones; none for a member that never did, whose start tells how many there are.
    fn wide<'l>(
        &self,
        member: &CompanySession,
        look: &'l Look,
        now: Timestamp,
    ) -> Result<Vec<Held<'l>>, Refusal> {
        let Some(up_to) = look.wide.filter(|up_to| *up_to < look.ledger.lines()) else {
            return Ok(Vec::new());
        };
        let projects = Projects::of(&self.settings.now().build)?;
        let work = self.staff.read(|index, _| {
            Work::of(
                index
                    .open()
                    .filter(|task| task.names.contains_key(member.as_str())),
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

    /// Logs `shown`, and with it a notice of each of `texts`, unless another look recorded one since `last` or the member's chat
    /// went on to something else than `runs` since; whether it did. The notice lies at the first of `runs`, so that conversation
    /// holds it, and with the member while it runs nothing.
    fn record(
        &self,
        shown: DecisionsShown,
        runs: &[Action],
        last: Option<&DecisionsShown>,
        texts: Vec<String>,
    ) -> Result<bool, Refusal> {
        self.room
            .append(
                |mailroom| {
                    if mailroom.decisions_shown(&shown.member) != last
                        || !mailroom.run_by(&shown.member).eq(runs)
                    {
                        return Ok::<_, Refusal>((Vec::new(), false));
                    }
                    let notice = |text| {
                        let notice = WatcherNotice::to_member(
                            &shown.member,
                            text,
                            shown.at,
                            Wake::Ride,
                        );
                        match runs.first() {
                            Some(action) => notice.at_piece(action),
                            None => notice,
                        }
                    };
                    let mut records: Vec<Record> =
                        mailroom.numbered(texts.into_iter().map(notice));
                    records.push(Record::DecisionsShown(shown));
                    Ok((records, true))
                },
                |_, recorded| recorded,
            )
            .map_err(|unappended| unappended.or(Refusal::from))
    }

    /// The text of all that hold for `member`'s open rows, within `room`; none where another look recorded one since this one read,
    /// so that nothing is sent of what the text says to follow.
    fn told_in_force(
        &self,
        member: &CompanySession,
        mut room: HookRoom,
    ) -> Result<Option<Option<String>>, Refusal> {
        let now = self.clock.now();
        let mut look = self.look(member, now)?;
        // This text has none of the wider ones, so those that came since still come as a message.
        look.shown.wide = look.wide.or(look.shown.wide);
        let held = look
            .ledger
            .unseen(&look.shown.rows, None, &self.moment(&look, now));
        let list = List {
            which: Which::InForce,
            held: &held,
        };
        let stopped = look.stopped_within(&mut room);
        let is_whole = room.clone().take(&list.to_string());
        let parts = match is_whole {
            true => Vec::new(),
            false => list.parts(),
        };
        let decided = match parts.len() {
            0 => list.within(room),
            count => {
                let messages = match count {
                    1 => "one message".to_owned(),
                    count => format!("{count} messages"),
                };
                let follows = format!(
                    "{}. They follow whole with your next calls, in {messages}.",
                    list.heading()
                );
                room.take(&follows).then_some(follows)
            }
        };
        // Decisions that found no room beside the stopped rows come as a message.
        let all_told = held.is_empty() || decided.is_some();
        let text = match (decided, stopped) {
            (Some(decided), Some(stopped)) => Some(format!("{decided}\n{stopped}")),
            (None, Some(stopped)) => Some(format!("{}\n{stopped}", *WORDS_DECIDE)),
            (decided, None) => decided,
        };
        let is_told = text.is_none()
            || !all_told
            || self.record(look.shown, &look.runs, look.last.as_ref(), parts)?;
        Ok(is_told.then_some(text))
    }
}

impl Decisions for StoreDecisions {
    /// Of two looks at one moment only one sends the notice. While the store's journal stands and the member's
    /// chat runs the same as at its last look, as at most commands it runs, nothing else is read. A store without a journal is
    /// read each time.
    fn tell(&self, member: &CompanySession) -> Result<Option<LogEnd>, Refusal> {
        let journal = self.journal()?;
        let runs: Vec<Action> = self
            .room
            .read(|mailroom| mailroom.run_by(member.as_str()).cloned().collect());
        let looked = self.looked.lock().whole();
        if let Some(looked) = looked
            .get(member)
            .filter(|last| Some(last.journal) == journal && last.runs == runs)
        {
            return Ok(looked.log.clone());
        }
        drop(looked);
        // They are laid in once its chat goes on with a piece; till then nothing records them as shown.
        if self.is_between_pieces(member)? {
            return Ok(self.ledger()?.1);
        }
        let now = self.clock.now();
        let mut look = self.look(member, now)?;
        look.shown.here = (look.own != look.shown.rows).then(|| look.own.clone());
        let look = look;
        let held = self.new(&look, now);
        let wide = self.wide(member, &look, now)?;
        let lists = [(Which::New, &held), (Which::Wide, &wide)]
            .map(|(which, held)| List { which, held });
        let [new, wide] = &lists;
        let mut texts = new.parts();
        texts.extend(wide.within(HookRoom::hook().half()));
        // A row given up is no news, but a row that comes back to its owner is.
        let kept = look
            .mark
            .as_ref()
            .is_some_and(|mark| mark.wide.is_some() && mark.rows == look.shown.rows);
        let news = !texts.is_empty() || !kept;
        // Where another look came first, which may have read less, the next post looks again.
        let told =
            !news || self.record(look.shown, &look.runs, look.last.as_ref(), texts)?;
        if let Some(journal) = journal.filter(|_| told) {
            let looked = Looked {
                journal,
                runs: look.runs,
                log: look.log.clone(),
            };
            self.looked.lock().whole().insert(member.clone(), looked);
        }
        Ok(look.log)
    }

    fn in_force(
        &self,
        member: &CompanySession,
        room: HookRoom,
    ) -> Result<Option<String>, Refusal> {
        for _ in 0..LOOKS {
            if let Some(text) = self.told_in_force(member, room)? {
                return Ok(text);
            }
        }
        Err(Refusal::new(
            "another look of the same chat came between each time",
        ))
    }

    fn stopped(
        &self,
        member: &CompanySession,
        mut room: HookRoom,
    ) -> Result<Option<String>, Refusal> {
        let look = self.look(member, self.clock.now())?;
        let stopped = look.stopped_within(&mut room);
        Ok(stopped.map(|stopped| format!("{}\n{stopped}", *WORDS_DECIDE)))
    }
}

impl<D: Decisions + ?Sized> Answer<DecisionsRoute> for Arc<D> {
    fn answer(
        &self,
        asking: &Asking,
        ask: DecisionsAsk,
    ) -> Result<Option<String>, Refusal> {
        match ask {
            DecisionsAsk::New => self.tell(&asking.member).map(|_| None),
            DecisionsAsk::InForce(room) => self.in_force(&asking.member, room),
            DecisionsAsk::GoesOn(room) => self.stopped(&asking.member, room),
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
    /// The characters of a hook's text that a message leaves to what stands around it.
    const AROUND: usize = 2_000;

    /// All of it in texts that a hook can each bring as a message, those for rows before those for whole tasks; none when there
    /// is none.
    fn parts(&self) -> Vec<String> {
        let is_for_rows = |held: &&Held<'_>| matches!(held.reach.level(), Level::Task { rows, .. } if !rows.is_empty());
        let (for_rows, others): (Vec<&Held<'_>>, Vec<&Held<'_>>) =
            self.held.iter().partition(is_for_rows);
        let full = HookRoom::hook().less(List::AROUND);
        let mut room = full;
        let mut parts: Vec<String> = Vec::new();
        for held in for_rows.into_iter().chain(others) {
            let line = format!("\n- {}", held.line());
            match parts.last_mut().filter(|_| room.take(&line)) {
                Some(part) => part.push_str(&line),
                None => {
                    room = full;
                    room.take(&line);
                    parts.push(line);
                }
            }
        }
        let count = parts.len();
        let headed = (1..).zip(parts).map(|(nth, part)| {
            let which = match count {
                1 => String::new(),
                _ => format!(", part {nth} of {count}"),
            };
            format!("{}{which}. {}{part}", self.heading(), *WORDS_DECIDE)
        });
        headed.collect()
    }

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
            Which::Wide => {
                "the company, or a project or a repository of yours, not told in this conversation before"
            }
            Which::InForce => "your open rows",
        };
        format!(
            "{} of {OWNER}'s decisions that hold for {whom}",
            self.held.len()
        )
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
        self.held
            .iter()
            .try_for_each(|held| write!(f, "\n- {}", held.line()))
    }
}
