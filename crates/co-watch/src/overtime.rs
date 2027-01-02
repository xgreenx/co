//! The time of the rows in work: a member whose row has used half of it with no request open, or all of it, is asked once
//! what holds the row up, beside what `co` saw itself. An ask has the time of one point, from its first read or the end of its
//! park, and its member is asked once at the end of it. One at rest is asked nothing, and its rest is no time used.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
    io,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    Build,
    MANAGER,
    TEAM_LEAD,
    TaskId,
    TimePart,
};
use co_ledger::{
    decisions::OrderWords,
    gripes::Minutes,
    stages::TimeParts,
    times::Times,
};
use co_messages::{
    messages::{
        mailroom::Mailroom,
        record::{
            MessageId,
            Wake,
        },
        room::Room,
    },
    msg::notices::WatcherSends,
};
use co_store::{
    OwnerCell,
    Points,
    Row,
    Waits,
    order::Subtask,
    raised::{
        Stands,
        TaskQuestions,
        TellsQuestions as _,
    },
    roster::{
        Absent,
        Roster,
    },
    store::{
        ReadStore,
        StoreError,
    },
    task::{
        Clock,
        Helped,
        Of,
        Task,
        Tasks as _,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    duty::{
        Duty,
        News,
        PassError,
        Tell,
        To,
        news::CountNews,
    },
    placeline::PlaceLine,
    rowruns::RowRuns,
    taken::{
        Rests,
        Taken,
    },
};

/// How often the duty looks: often enough beside the least time that points give. An answer has it look at once.
const PACE: Duration = Duration::from_secs(5 * 60);

/// The duty: a pass over the taken rows of the open tasks.
pub struct Overtime {
    /// The tasks, their plans and the roster.
    pub store: Arc<ReadStore>,
    /// The open questions, for which a row waits.
    pub room: Arc<Room>,
    /// When the runs of each row waited and went.
    pub runs: Arc<RowRuns>,
    /// When its finished change waited for a place.
    pub line: Arc<PlaceLine>,
    /// The settings, whose table of times each pass reads.
    pub build: Build,
    /// Takes a question at the end of a time back once it is over.
    pub sends: WatcherSends,
}

/// How much of its time a row has used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Gone {
    /// Half, with no request open.
    Half,
    /// All.
    All,
}

/// What the duty keeps between passes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OvertimeTold {
    /// The takes in work whose member was asked, by task, moment and rows, each with how much of the time was gone. None before the
    /// first pass, which asks nobody about the time that went before it.
    #[serde(default)]
    asked: Option<BTreeMap<String, Gone>>,
    /// The asks whose member was asked, each until it leaves the member's hands. None before the first pass with them, which
    /// asks nobody.
    #[serde(default)]
    asks: Option<BTreeSet<MessageId>>,
    /// The questions at the end of a time whose answer the row's talk does not hold yet, by take.
    #[serde(default)]
    unanswered: BTreeMap<String, Unanswered>,
}

/// A question at the end of a take's time that waits for its answer in the talk of one of its rows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Unanswered {
    task: String,
    rows: Vec<String>,
    /// The member asked.
    member: String,
    /// The question, by which it is taken back.
    text: String,
    at: Timestamp,
    /// Whether the task's lead heard that it waits.
    lead: bool,
}

/// How long a question at the end of a time waits for its answer before the task's lead hears of it.
const ANSWER_WITHIN: SignedDuration = SignedDuration::from_mins(10);

/// What one take gave, against its time.
struct Used {
    /// Its rows that are in work, in the plan's order.
    rows: Vec<Subtask>,
    given: Minutes,
    clock: Clock,
    gone: Gone,
}

/// The question to its member.
impl fmt::Display for Used {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Used {
            rows,
            given,
            clock,
            gone,
        } = self;
        let Some(row) = rows.first() else {
            return Ok(());
        };
        let names = rows
            .iter()
            .map(Subtask::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let used = Minutes::from(clock.used());
        match gone {
            Gone::Half => write!(
                f,
                "The time of {names} is half over: {used} used of {given}, and no request is open. What holds it up, and is there a \
                 quicker way?"
            )?,
            Gone::All => write!(
                f,
                "The time of {names} is over: {used} used of {given}. What held it up? Answer in the row's talk: `co \
                 tell {row} --part <work|reviews|queues> --body-file -`; until then this stands, and in ten \
                 minutes the task's lead hears of it."
            )?,
        }
        let parts = TimeParts::of(clock);
        let most = parts
            .most_work()
            .filter(|_| parts.longest() == TimePart::Work);
        write!(
            f,
            " Most of it went to {}{}: `co` saw {} in reviews and {} in queues. Name each other blocker: `co gripe \"<one line>\" --lost 20m --row \
             {row}`, so that it is mended for everybody. Leave out no review and no test for the time.",
            parts.longest(),
            most.map_or(String::new(), |most| format!(", {most}")),
            Minutes::from(clock.reviews),
            Minutes::from(clock.queue)
        )
    }
}

/// An ask that used up its time.
struct Late {
    ask: MessageId,
    from: String,
    used: Minutes,
}

/// The question to the member that has `late` in hands, of asks that have `given` each.
struct AsksOver<'l> {
    late: &'l [Late],
    given: Minutes,
}

impl fmt::Display for AsksOver<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "The time of these asks is over, {} each. What holds them up?",
            self.given
        )?;
        for Late { ask, from, used } in self.late {
            write!(f, "\n- {ask} from {from}, {used} with you")?;
        }
        f.write_str(
            "\nAnswer each now, hand it on, or park it until what it waits for: `co msg park M-… --until <cause> --reason \
             <why>`. Work that is larger gets a row of a plan, and the ask an answer that names it.",
        )
    }
}

/// What a pass reads once for all rows.
struct Look {
    roster: Arc<Roster>,
    waits: Waits,
    questions: TaskQuestions,
}

impl Look {
    /// Whether the unfinished `row` of `task` is in its member's hands: no rest of the member, no hold of the owner's, no wait, no question of its member that
    /// nobody has answered, and no merged request that waits to be seen live.
    fn in_hands(&self, task: &Task, row: &Row) -> bool {
        let taker = match row.cell() {
            Some(OwnerCell::Took { by, .. }) => {
                task.names.iter().find(|(_, name)| *name == by)
            }
            _ => None,
        };
        let taker = taker.filter(|(_, name)| self.roster.rest_of(name).is_none());
        let Some((session, _)) = taker else {
            return false;
        };
        let hold = self.roster.hold.as_ref();
        let held = hold.is_some_and(|hold| hold.stops(task, row));
        let waits = self.waits.wait(&task.id, row).is_some();
        let asks = |stands: &Stands| matches!(stands, Stands::Open { asker, .. } if asker == session);
        let asks = self
            .questions
            .asked(&task.id)
            .any(|raised| asks(&raised.stands));
        let merged = task.merged_rows(None).contains_key(row.id())
            && task.open_requests_of(row.id(), Of::Work).next().is_none();
        task.paused.is_none() && !(held || waits || asks || merged)
    }
}

/// The answers in the rows' talks to why a time ran out: each new one ends the question to its member.
struct AnswerNews {
    /// The changes of the store.
    changes: Box<dyn News>,
    store: Arc<ReadStore>,
    /// How many there were at the last look; none before the first.
    seen: Option<usize>,
}

impl AnswerNews {
    fn count(&self) -> Result<usize, StoreError> {
        let tasks = self.store.tasks()?.tasks;
        let open = tasks.iter().filter(|task| task.open());
        let late = |task: &Arc<Task>| {
            let answers = task.notes().filter(|note| note.told.late.is_some());
            answers.count()
        };
        Ok(open.map(late).sum())
    }
}

impl News for AnswerNews {
    fn wait(&mut self) -> io::Result<()> {
        loop {
            self.changes.wait()?;
            // An error here would end the news for good; the pace still brings a pass.
            let now = self.count().inspect_err(
                |error| tracing::warn!(%error, "co_watch::overtime: whether a member answered did not read"),
            );
            let Ok(now) = now else { continue };
            if self.seen.replace(now) != Some(now) {
                return Ok(());
            }
        }
    }
}

impl Duty for Overtime {
    const NAME: &'static str = "overtime";
    const EVERY: Duration = PACE;
    type Told = OvertimeTold;
    type Error = PassError;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(Some(Box::new(AnswerNews {
            changes: Box::new(CountNews::of_the_store(&self.room)),
            store: Arc::clone(&self.store),
            seen: None,
        })))
    }

    fn pass(
        &mut self,
        told: &mut OvertimeTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let Some(times) = Times::of(&self.build)? else {
            return Ok(Vec::new());
        };
        let all = self.store.tasks()?.tasks;
        let open: Vec<&Arc<Task>> = all.iter().filter(|task| task.open()).collect();
        let ids: Vec<TaskId> = open
            .iter()
            .filter_map(|task| task.id.parse().ok())
            .collect();
        let questions = self.room.of(&ids)?;
        let set = self.sends.settings.now();
        let word = OrderWords::read(
            set.config.routing.asks_word,
            &set.build,
            &*self.store,
            now,
        )?;
        let waits = Waits::of(&all, |id| self.store.plan(id), &questions, &word)?;
        let look = Look {
            roster: self.store.roster()?,
            waits,
            questions,
        };

        let takes = open.iter().flat_map(|task| task.row_takes.values());
        let first = takes.map(|take| Timestamp::from(take.at)).min();
        let helped = Helped::of(all.iter().map(Arc::as_ref), first.unwrap_or(now));
        let places = self.line.all_waits(now);
        let rests = Rests {
            roster: &look.roster,
            helped: &helped,
            runs: &self.runs,
            places: &places,
        };
        let mut asked = BTreeMap::new();
        let mut tells = Vec::new();
        for task in open {
            let Ok(id) = task.id.parse::<TaskId>() else {
                continue;
            };
            let rows = look.waits.rows(&task.id);
            // Rows taken together have one time, and one question.
            let mut takes: BTreeMap<Vec<&str>, Vec<&Row>> = BTreeMap::new();
            for row in rows.iter().filter(|row| row.open()) {
                takes
                    .entry(task.taken_with(row.id()))
                    .or_default()
                    .push(row);
            }
            for (together, mut own) in takes {
                let Some(taken) = together.iter().find_map(|row| Taken::of(task, row))
                else {
                    continue;
                };
                let take = taken.take;
                // Whoever takes them next has a time of their own.
                let key = format!("{id} {} {}", take.at, together.join(","));
                let last = told
                    .asked
                    .as_ref()
                    .and_then(|asked| asked.get(&key))
                    .copied();
                // A question that its member's rest takes back is asked again once that ended.
                let is_taken_back = look.roster.rest_of(&take.name).is_some()
                    && told.unanswered.contains_key(&key);
                let last = last.filter(|_| !is_taken_back);
                // A mark outlasts a wait of its rows.
                asked.extend(last.map(|gone| (key.clone(), gone)));
                own.retain(|row| look.in_hands(task, row));
                let Some(given) = taken.given(&times, rows) else {
                    continue;
                };
                let whole = SignedDuration::from_mins(i64::from(given.0));
                // The one that waited least tells how long its member could work.
                let clocks = own.iter().map(|row| taken.clock(row, rests, now));
                let Some(clock) = clocks.max_by_key(Clock::used) else {
                    continue;
                };
                let used = clock.used();
                let gone = if used >= whole {
                    Gone::All
                } else if used + used >= whole
                    && !own.iter().any(|row| {
                        task.open_requests_of(row.id(), Of::Work).next().is_some()
                    })
                {
                    Gone::Half
                } else {
                    continue;
                };
                if last.is_some_and(|last| last >= gone) {
                    continue;
                }
                let name = |row: &&Row| Subtask {
                    task: id.clone(),
                    row: row.id().to_owned(),
                };
                // Its member works on something else, and is asked once it goes on.
                let is_left = |mailroom: &Mailroom| {
                    own.iter().all(|row| mailroom.is_left(&name(row)))
                };
                if self.room.read(is_left) {
                    continue;
                }
                asked.insert(key.clone(), gone);
                if told.asked.is_none() {
                    continue;
                }
                let used = Used {
                    rows: own.iter().map(name).collect(),
                    given,
                    clock,
                    gone,
                };
                let text = used.to_string();
                // Rows taken together are one piece, which goes under its first one.
                let to = To::piece(&take.name, own.first().map(name));
                tells.push(match gone {
                    Gone::Half => Tell::notice(to, text, Wake::Ride),
                    Gone::All => {
                        told.unanswered.insert(
                            key,
                            Unanswered {
                                task: task.id.clone(),
                                rows: own.iter().map(|row| row.id().to_owned()).collect(),
                                member: take.name.clone(),
                                text: text.clone(),
                                at: now,
                                lead: false,
                            },
                        );
                        Tell::owed(to, text, Wake::Now)
                    }
                });
            }
        }
        told.asked = Some(asked);
        let gone = look.roster.gone(&self.sends.settings.now().limits);
        let staff = (&*look.roster, &gone);
        let (lead, over) = Overtime::unanswered(&mut told.unanswered, &all, staff, now);
        tells.extend(lead);
        for text in over {
            self.sends.take_back(&text)?;
        }
        let stopped = look
            .roster
            .hold
            .as_ref()
            .is_some_and(|hold| hold.except.is_empty());
        if let Some(given) = times.time(Points::ONE).filter(|_| !stopped) {
            tells.extend(self.late(&mut told.asks, &look.roster, given, now));
        }
        Ok(tells)
    }
}

impl Overtime {
    /// Tells the lead of each of `unanswered` that waits [`ANSWER_WITHIN`] at `now`, once, and forgets each that is over: a
    /// row's talk in `tasks` answers it, its task closed, its member rests, or none of its rows is its member's any more. It
    /// gives the words to the leads and the questions that are over, to take back.
    fn unanswered(
        unanswered: &mut BTreeMap<String, Unanswered>,
        tasks: &[Arc<Task>],
        staff: (&Roster, &Absent),
        now: Timestamp,
    ) -> (Vec<Tell>, Vec<String>) {
        let mut tells = Vec::new();
        let mut over = Vec::new();
        unanswered.retain(|_, waits| {
            let waiting = Overtime::waits(waits, tasks, staff, now, &mut tells);
            if !waiting {
                over.push(std::mem::take(&mut waits.text));
            }
            waiting
        });
        (tells, over)
    }

    /// Whether `waits` still waits for its answer, telling its lead of it once in `tells`.
    fn waits(
        waits: &mut Unanswered,
        tasks: &[Arc<Task>],
        (roster, gone): (&Roster, &Absent),
        now: Timestamp,
        tells: &mut Vec<Tell>,
    ) -> bool {
        if roster.rest_of(&waits.member).is_some() {
            return false;
        }
        let Some(task) = tasks
            .iter()
            .find(|task| task.id == waits.task && task.open())
        else {
            return false;
        };
        let held = |row: &String| {
            let take = task.row_takes.get(row.as_str());
            take.is_some_and(|take| take.name == waits.member)
        };
        if !waits.rows.iter().any(held) {
            return false;
        }
        let answered = waits.rows.iter().filter_map(|row| task.late_answer(row));
        if answered
            .into_iter()
            .any(|note| Timestamp::from(note.at) >= waits.at)
        {
            return false;
        }
        if !waits.lead && now.duration_since(waits.at) >= ANSWER_WITHIN {
            waits.lead = true;
            let lead = task.lead(gone).unwrap_or(MANAGER);
            let rows = waits.rows.join(", ");
            let text = format!(
                "co asked {} at {} why {rows} of {} ran over its time, and the row's talk holds no answer yet.",
                waits.member,
                At::from(waits.at),
                waits.task
            );
            tells.push(Tell::notice(lead, text, Wake::Now));
        }
        true
    }

    /// The question to each lead and manager whose asks had `given` and are in their hands still at `now`, but for those `told`
    /// and while they rest. Nobody else is asked anything by name.
    fn late(
        &self,
        told: &mut Option<BTreeSet<MessageId>>,
        roster: &Roster,
        given: Minutes,
        now: Timestamp,
    ) -> Vec<Tell> {
        let whole = SignedDuration::from_mins(i64::from(given.0));
        let mut late: BTreeMap<String, Vec<Late>> = BTreeMap::new();
        let was_told =
            |ask: &MessageId| told.as_ref().is_some_and(|told| told.contains(ask));
        self.room.read(|mailroom| {
            let leads = |member: &str| {
                let member = roster.by_session(member);
                member.filter(|one| [MANAGER, TEAM_LEAD].contains(&&*one.role))
            };
            for (member, sent, since) in mailroom.in_hands() {
                // One at a piece goes with it, and its time is that of the piece.
                let Some(lead) = leads(member).filter(|_| sent.action().is_none()) else {
                    continue;
                };
                let since = Timestamp::from(since);
                let rests = roster.rest_times(&lead.name).into_iter();
                let rested: SignedDuration = rests
                    .map(|rest| rest.end.min(now).duration_since(rest.start.max(since)))
                    .filter(SignedDuration::is_positive)
                    .sum();
                let used = now.duration_since(since) - rested;
                let rests = roster.rest_of(&lead.name).is_some();
                if used >= whole && (!rests || was_told(&sent.id)) {
                    late.entry(member.to_owned()).or_default().push(Late {
                        ask: sent.id,
                        from: sent.name.clone(),
                        used: used.into(),
                    });
                }
            }
        });
        let over = late.values().flatten().map(|one| one.ask).collect();
        let before = told.replace(over);
        let Some(before) = before else {
            return Vec::new();
        };
        late.values_mut()
            .for_each(|asks| asks.retain(|one| !before.contains(&one.ask)));
        let asks = late.into_iter().filter(|(_, late)| !late.is_empty());
        asks.map(|(member, late)| {
            Tell::notice(
                member,
                AsksOver { late: &late, given }.to_string(),
                Wake::Ride,
            )
        })
        .collect()
    }
}
