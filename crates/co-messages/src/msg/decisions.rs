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
        Since,
        WORDS_DECIDE,
        Work,
    },
};
use co_store::{
    Plan,
    action::Action,
    log::LogRow as _,
    roster::Roster,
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
    /// All that hold for the rows that go on, for a session that starts without its earlier context, within the room of
    /// its text.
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
    /// The text of all that hold for those of `member`'s open rows that no stop of the owner's holds, within `room`,
    /// recorded as shown, and the names of the stopped ones; none when there is neither.
    fn in_force(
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

/// What a member is shown now, and the line that records it.
struct Look {
    ledger: Arc<Ledger>,
    log: Option<LogEnd>,
    /// The line of the last time; none for a member nothing was ever shown to.
    last: Option<DecisionsShown>,
    /// How far the conversation that its chat runs holds those wider than for one task ([`StoreDecisions::mark_of`]). Where no
    /// line tells it, or the chat keeps one conversation for all, as far as the member was shown them anywhere. None where it never
    /// was.
    wide: Option<u64>,
    /// Whether a line tells it of that conversation.
    is_marked: bool,
    shown: DecisionsShown,
    /// All that its chat runs, each of which the line is recorded for.
    runs: Vec<Action>,
    /// Its open rows that a stop of the owner's holds, whose decisions wait.
    stopped: OwnRows,
    plans: Plans,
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
        let (last, runs, kept_by, (told, is_marked)) = self.room.read(|mailroom| {
            let last = mailroom.decisions_shown(member.as_str()).cloned();
            let runs: Vec<Action> = mailroom.run_by(member.as_str()).cloned().collect();
            if !exchanged || runs.is_empty() {
                let wide = last.as_ref().and_then(|last| last.wide);
                return (last, runs, None, (wide, wide.is_some()));
            }
            let known = StoreDecisions::known(&roster, member);
            // The mailroom may still stand where the chat ran another conversation.
            let keeper = Action::keeper(known)
                .filter(|_| runs.iter().all(|action| known.contains(action)));
            let mark =
                StoreDecisions::mark_of(mailroom, (known, keeper), (member, &runs));
            (last, runs, keeper.cloned(), mark)
        });
        let wide = told.or_else(|| last.as_ref()?.wide);
        let (mut rows, plans) = self.rows(member)?;
        let stopped = match &roster.hold {
            Some(hold) => {
                rows.take_held(|task, row| hold.holds(task.as_str(), &row.to_string()))
            }
            None => OwnRows::default(),
        };
        let shown = DecisionsShown {
            member: member.as_str().to_owned(),
            up_to: ledger.lines(),
            rows,
            wide: Some(ledger.lines()),
            action: None,
            kept_by,
            at: At::exact(now),
        };
        Ok(Look {
            ledger,
            log,
            last,
            wide,
            is_marked,
            shown,
            runs,
            stopped,
            plans,
        })
    }

    /// All that the conversation knows which the chat of `member` runs.
    fn known<'r>(roster: &'r Roster, member: &CompanySession) -> &'r [Action] {
        let session = member.as_str();
        let running = roster.running.get(session);
        let known = running.map(|one| roster.known_to(session, &one.conversation));
        known.unwrap_or_default()
    }

    /// How far the conversation in which the chat of `member` runs `runs`, which has all this `known` and is kept by `keeper`,
    /// holds the decisions wider than for one task, and whether a line tells it of that conversation. Where none does, the least
    /// that the lines tell of `runs` counts, for they may have been told in another one; where one of those has no line, the
    /// newest of what ended in this conversation counts too.
    fn mark_of(
        mailroom: &Mailroom,
        (known, keeper): (&[Action], Option<&Action>),
        (member, runs): (&CompanySession, &[Action]),
    ) -> (Option<u64>, bool) {
        let session = member.as_str();
        let told = keeper.and_then(|keeper| mailroom.wide_shown_in(session, keeper));
        if let Some(told) = told {
            return (Some(told.up_to), true);
        }
        let mark = |action: &Action| mailroom.wide_shown_at(session, action, keeper);
        let marks: Vec<_> = runs.iter().map(mark).collect();
        let has_all = marks.iter().all(Option::is_some);
        let ended = known
            .iter()
            .filter(|action| !has_all && !runs.contains(action))
            .filter_map(mark)
            .max_by_key(|mark| mark.line);
        let all = marks.into_iter().flatten().chain(ended);
        let least = all.map(|mark| mark.up_to).min();
        (least, has_all && keeper.is_none())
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

    /// Of `look`'s decisions those that hold at `now` and were not shown by `since`.
    fn held<'l>(
        &self,
        look: &'l Look,
        since: Option<Since<'_>>,
        now: Timestamp,
    ) -> Vec<Held<'l>> {
        look.ledger
            .unseen(&look.shown.rows, since, &self.moment(look, now))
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

    /// Logs `shown` for each of `runs`, which its chat runs, and with it a notice of each of `texts`, unless another look recorded
    /// one since `last` or the member's chat went on to something else since; whether it did. The notice lies at the first of
    /// `runs`, so that conversation holds it, and with the member while it runs nothing.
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
                    let of_run = |action: &Action| DecisionsShown {
                        action: Some(action.clone()),
                        ..shown.clone()
                    };
                    let lines: Vec<DecisionsShown> = match runs {
                        [] => vec![shown],
                        runs => runs.iter().map(of_run).collect(),
                    };
                    records.extend(lines.into_iter().map(Record::DecisionsShown));
                    Ok((records, true))
                },
                |_, recorded| recorded,
            )
            .map_err(|unappended| unappended.or(Refusal::from))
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
        let look = self.look(member, now)?;
        let held = self.held(&look, look.last.as_ref().map(DecisionsShown::since), now);
        let wide = self.wide(member, &look, now)?;
        let lists = [(Which::New, &held), (Which::Wide, &wide)]
            .map(|(which, held)| List { which, held });
        let texts = lists
            .iter()
            .filter_map(|list| list.within(HookRoom::hook().half()));
        let texts: Vec<String> = texts.collect();
        // A row given up is no news, but a row that comes back to its owner is.
        let last = look.last.as_ref();
        let kept =
            look.is_marked && last.is_some_and(|last| last.rows == look.shown.rows);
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
        mut room: HookRoom,
    ) -> Result<Option<String>, Refusal> {
        let now = self.clock.now();
        let mut look = self.look(member, now)?;
        // This text has none of the wider ones, so those that came since still come as a message.
        look.shown.wide = look.wide.or(look.shown.wide);
        let held = self.held(&look, None, now);
        let list = List {
            which: Which::InForce,
            held: &held,
        };
        let stopped = (!look.stopped.is_empty())
            .then(|| format!("Stopped, so do no work on them: {}.", look.stopped))
            .filter(|stopped| room.take(&format!("{}\n{stopped}", *WORDS_DECIDE)));
        let decided = list.within(room);
        // Decisions that found no room beside the stopped rows come as a message.
        let all_told = held.is_empty() || decided.is_some();
        let text = match (decided, stopped) {
            (Some(decided), Some(stopped)) => Some(format!("{decided}\n{stopped}")),
            (None, Some(stopped)) => Some(format!("{}\n{stopped}", *WORDS_DECIDE)),
            (decided, None) => decided,
        };
        if text.is_some() && all_told {
            self.record(look.shown, &look.runs, look.last.as_ref(), Vec::new())?;
        }
        Ok(text)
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
            Which::Wide => {
                "the company, or a project or a repository of yours, new since you last heard"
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
