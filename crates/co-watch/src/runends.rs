//! The run ends duty: tells each member once that its hold of the machine's queue began, that a run of its own keeps
//! the short ones waiting for long or takes far longer than usual, and how each run of its own ended, with how many
//! tests ran and what failed, so nobody watches the queue or opens a log to learn that. What one pass finds for a
//! member is one message, and so are ends that come within a minute while another run of the member is open. The runs of
//! one commit in one clone, over the same files, are told once the last of them ended, however each ended. A message
//! wakes the member, but for passed runs while another run of its own is not over: that one's end wakes it. A team lead
//! hears once of a compiler's cache on the slow cores. A run whose record did not read is looked at again by the next
//! pass.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    Build,
    DEVELOPER,
    MANAGER,
    Refusal,
    Sha,
    TEAM_LEAD,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        record::{
            Matter,
            Wake,
        },
        room::{
            Part,
            Room,
        },
    },
};
use co_run::{
    End,
    Entry,
    Lane,
    Looked,
    Reading,
    Runs,
    Seen,
    State,
    What,
};
use co_store::{
    action::{
        Act,
        Action,
    },
    order::Subtask,
};
use co_sys::Load;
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
        STORE_REST,
        Tell,
        To,
    },
    listed::FirstFew,
};

mod end;

pub use end::RunEnd;

/// How long after a pass the next one looks for a run whose process died, which changes no file.
const EVERY: Duration = Duration::from_secs(300);
/// For how long after a run's end its owner's next ones join its message, while the owner has others open.
const TOGETHER: SignedDuration = SignedDuration::from_mins(1);
/// How long a run has the lane of the short ones before its owner hears of it.
const LONG: SignedDuration = SignedDuration::from_mins(5);
/// The same for a quiet run, which builds with one job.
const LONG_QUIET: SignedDuration = SignedDuration::from_mins(20);
/// Under this time from its turn on no run is slow, and how many times its usual time a slow one takes.
const SLOW_FROM: SignedDuration = SignedDuration::from_mins(10);
const SLOW_TIMES: i32 = 3;
/// How many programs or packages a message names.
const NAMED: usize = 5;

/// The run ends duty over the machine's queue.
pub struct RunEnds {
    /// The queue.
    pub runs: Runs,
    /// The settings, which name the runners of tests.
    pub build: Build,
    /// The staff, whose members are told.
    pub staff: Arc<KeptStaff>,
    /// Told at each pass, which comes when the queue's folder changed.
    pub room: Arc<Room>,
    /// When the first end is told that waits for others; none while none does.
    pub due: Option<Timestamp>,
}

/// What the run ends duty keeps between passes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RunEndsTold {
    /// The highest number the last pass saw; none before the first, which tells of no run that is over.
    #[serde(default)]
    pub last: Option<u64>,
    /// The runs that were not over then, those whose record did not read, and the passed ones whose owner has still to hear
    /// of them.
    #[serde(default)]
    pub open: BTreeSet<u64>,
    /// Those of them that are holds whose owner heard that their turn came.
    #[serde(default)]
    pub begun: BTreeSet<u64>,
    /// Those of them that keep the short lane for long, as their owners heard.
    #[serde(default)]
    pub long: BTreeSet<u64>,
    /// How long each of them that goes on for long usually takes; none where nothing says it, or once its owner heard.
    #[serde(default)]
    pub usual: BTreeMap<u64, Option<SignedDuration>>,
    /// The compiler's cache on the slow cores that a lead last heard of.
    #[serde(default)]
    pub slow_server: Option<(i32, Option<At>)>,
}

impl RunEnds {
    /// Of the ended `pushes`, those whose end a command waits to print, and those that a message has to tell. One of which
    /// nothing tells this now is among the first, so the next pass asks again.
    fn read_there<'s>(&self, pushes: Vec<&'s Seen>) -> (Vec<&'s Seen>, Vec<&'s Seen>) {
        let (mut reads, mut tells) = (Vec::new(), Vec::new());
        for seen in pushes {
            if seen.entry.check_of().is_some() {
                continue;
            }
            let id = seen.entry.id;
            let reading = self.runs.reading(id).unwrap_or_else(|error| {
                tracing::warn!(id, %error, "co_watch::runends::RunEnds::read_there: who reads a push's end is not known");
                Reading::Waits
            });
            match reading {
                Reading::Waits => reads.push(seen),
                Reading::Nobody => tells.push(seen),
                Reading::Printed => {}
            }
        }
        (reads, tells)
    }

    /// Whose run it is, in which clone, of which commit and over which files, uncommitted ones included: a member goes on
    /// there once the last of them ended.
    fn place(seen: &Seen) -> (&String, &PathBuf, Option<&Sha>, Option<&Sha>) {
        let what = &seen.entry.what;
        (
            &what.owner,
            &what.clone,
            what.commit.as_ref(),
            what.tree.as_ref(),
        )
    }

    /// The piece of work that `what` was started from: its asker's chat worked on it, or its asker named its row. None where
    /// neither is known.
    fn piece(what: &What) -> Option<Action> {
        let from = what.action.as_ref().and_then(|action| action.parse().ok());
        from.or_else(|| {
            let row = Subtask {
                task: what.task.clone()?,
                row: what.row.clone()?,
            };
            Some(Action::work(DEVELOPER, row))
        })
    }

    /// `texts` to `owner`, of the runs that were started from `piece`, where they wait for whoever works on it.
    fn tell(
        (owner, piece): (String, Option<Action>),
        texts: &[String],
        wake: Wake,
    ) -> Tell {
        let row = piece.as_ref().and_then(|piece| match &piece.act {
            Act::Work(row) => Some(row.clone()),
            _ => None,
        });
        let to = match (piece, &row) {
            (_, Some(row)) => To::piece(owner, [row.clone()]),
            (Some(piece), None) => To::action(owner, piece),
            (None, None) => To::from(owner),
        };
        Tell {
            of: row.map(Matter::Row),
            ..Tell::notice(to, texts.join("\n\n"), wake)
        }
    }

    /// What the owner of a hold reads once its turn came.
    fn began(entry: &Entry, started: At) -> String {
        let end = entry
            .what
            .part
            .and_then(|part| Timestamp::from(started).checked_add(part).ok());
        let end = end.map_or_else(
            || format!("until `co run out {} --because …`", entry.id),
            |end| format!("until {}", At::from(end)),
        );
        format!(
            "**Your hold {} of the queue has begun:** nothing starts here {end}.",
            entry.id
        )
    }

    /// For how many minutes the run has had the lane of the short ones by `now`; none before that is long.
    fn long(seen: &Seen, now: Timestamp) -> Option<i64> {
        let entry = &seen.entry;
        let started = entry.started.filter(|_| entry.what.lane == Lane::Short)?;
        let had = now.duration_since(Timestamp::from(started));
        let long = if entry.quiet { LONG_QUIET } else { LONG };
        (had >= long).then(|| had.as_mins())
    }

    /// What the owner of a run reads that has had the lane of the short ones for `minutes`, with `behind` runs waiting.
    fn hangs(&self, entry: &Entry, minutes: i64, behind: usize) -> String {
        let id = entry.id;
        let behind = match behind {
            1 => "1 run waits".to_owned(),
            runs => format!("{runs} runs wait"),
        };
        format!(
            "**Run {id} may hang:** it has had the short lane for {minutes} minutes, and {behind} behind it. Look at \
             its output, {}, and end it if it hangs: `co run out {id} --because …`.",
            self.runs.log(id).display()
        )
    }

    /// How long `seen` has gone here by `now` at the class and with the jobs it was meant for; none before that is long.
    fn goes_on(seen: &Seen, now: Timestamp) -> Option<SignedDuration> {
        let entry = &seen.entry;
        let here =
            entry.what.lane.is_here() && !entry.quiet && !entry.what.command.is_empty();
        let started = entry
            .started
            .filter(|_| here && matches!(seen.state, State::Running))?;
        let had = now.duration_since(Timestamp::from(started));
        (had >= SLOW_FROM).then_some(had)
    }

    /// What the owner of each run reads that takes [`SLOW_TIMES`] its usual time by `now`, once.
    fn slow<'s>(
        &self,
        open: &'s [Seen],
        unread: &BTreeSet<u64>,
        told: &mut RunEndsTold,
        now: Timestamp,
    ) -> Vec<(&'s What, String)> {
        told.usual.retain(|id, _| {
            unread.contains(id) || open.iter().any(|seen| seen.entry.id == *id)
        });
        let mut slow = Vec::new();
        for seen in open {
            let Some(had) = RunEnds::goes_on(seen, now) else {
                continue;
            };
            let Entry { id, what, .. } = &seen.entry;
            // Asked once: it reads the files of the runs before it.
            let usual = told.usual.entry(*id).or_insert_with(|| {
                self.runs.usual(what).unwrap_or_else(|error| {
                    tracing::warn!(id, %error, "co_watch::runends::RunEnds::slow: how long a run usually takes is not told");
                    None
                })
            });
            if let Some(time) = usual.take_if(|usual| had >= *usual * SLOW_TIMES) {
                let load =
                    Load::now().map(|load| format!(" The machine's load is {load}."));
                let text = format!(
                    "**Run {id} is slow:** it has gone for {} minutes, and the same command usually takes {} here.{} Its \
                     output: {}",
                    had.as_mins(),
                    match time.as_mins() {
                        0 => "under a minute".to_owned(),
                        1 => "1 minute".to_owned(),
                        minutes => format!("{minutes} minutes"),
                    },
                    load.unwrap_or_default(),
                    self.runs.log(*id).display()
                );
                slow.push((what, text));
            }
        }
        slow
    }

    /// What a lead reads of the newest cache on the slow cores that one of `runs` passed by, once.
    fn slow_server<'s>(
        runs: impl Iterator<Item = &'s Seen>,
        told: &mut RunEndsTold,
    ) -> Option<Tell> {
        let entry = runs
            .map(|seen| &seen.entry)
            .filter(|entry| entry.slow_server.is_some());
        let entry = entry.max_by_key(|entry| entry.id)?;
        let server = entry.slow_server?;
        let named = Some((server.pid, server.since));
        if told.slow_server == named {
            return None;
        }
        told.slow_server = named;
        let since = server
            .since
            .map(|since| format!(", started at {since}"))
            .unwrap_or_default();
        let took = match server.taken == server.port {
            true => format!("Run {} had to use it: no port near it is free.", entry.id),
            false => format!(
                "Run {} took port {} in its place, as each run does while it stands.",
                entry.id, server.taken
            ),
        };
        let text = format!(
            "**The compiler's cache on port {} is in the background class,** so all it compiles goes on the slow cores: \
             process {}{since}. {took} Whoever started it ends it.",
            server.port, server.pid
        );
        Some(Tell::notice(TEAM_LEAD, text, Wake::Now))
    }

    /// What the manager reads of each of `ended` that compiled packages again without a cause.
    fn compiled_anew<'s>(ended: impl Iterator<Item = &'s Seen>) -> Option<Tell> {
        let texts = ended
            .map(|seen| &seen.entry)
            .filter(|entry| !entry.compiled_anew.is_empty());
        let texts = texts.map(|entry| {
            let packages = &entry.compiled_anew;
            format!(
                "**Run {} compiled {} {} of others again** though its lock file, compiler and settings are those of a build \
                 before at its place: {}. That is a fault of the build, whose cause is to be found.",
                entry.id,
                packages.len(),
                match packages.len() {
                    1 => "package",
                    _ => "packages",
                },
                FirstFew::<NAMED>::of(packages.iter().map(|package| format!("`{package}`")))
            )
        });
        let texts = texts.collect::<Vec<_>>();
        (!texts.is_empty()).then(|| Tell::notice(MANAGER, texts.join("\n\n"), Wake::Ride))
    }

    /// What the owner of a run that is over reads; none where it knows, having ended the run itself.
    fn told(&self, seen: &Seen) -> Option<String> {
        let entry = &seen.entry;
        let is_known = match &seen.state {
            State::Out { out, .. } => out.by == entry.what.owner,
            State::Ended(End::Released) => true,
            // One that its member let go unchecked: they read that where they pushed.
            State::Ended(End::Answered(_)) => {
                entry.target().is_some() && entry.message().is_none()
            }
            _ => false,
        };
        let end = RunEnd {
            runs: &self.runs,
            build: &self.build,
            seen,
        };
        (!is_known).then(|| end.text())
    }
}

impl Duty for RunEnds {
    const REST: Duration = STORE_REST;
    const NAME: &'static str = "run-ends";
    const EVERY: Duration = EVERY;

    type Told = RunEndsTold;
    type Error = Refusal;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.due
    }

    fn follows(&self) -> Vec<PathBuf> {
        vec![self.runs.folder().to_owned()]
    }

    fn pass(
        &mut self,
        told: &mut RunEndsTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Refusal> {
        self.room.moved(Part::Runs);
        // A run that was over at the last pass is over for good.
        let news = |id| told.open.contains(&id) || told.last.is_none_or(|last| id > last);
        let next = told.last.map_or(0, |last| last + 1);
        let from = told.open.first().map_or(next, |open| next.min(*open));
        let Looked { seen, unread } = self.runs.look(from, news)?;
        let (open, over): (Vec<_>, Vec<_>) =
            seen.into_iter().partition(|seen| seen.state.open());
        // Nobody waits for a push or for its checks to hear of another run, and the push tells of its checks.
        let is_own = |seen: &&Seen| seen.entry.what.push.is_none();
        // The first pass tells of nothing: what is over then ended before anybody asked.
        let ended = if told.last.is_some() {
            over.as_slice()
        } else {
            &[]
        };
        // Whoever is no member has no address.
        let holds = open
            .iter()
            .filter(|seen| seen.entry.what.command.is_empty());
        let begun: BTreeMap<u64, (&Entry, At)> = holds
            .filter_map(|seen| Some((seen.entry.id, (&seen.entry, seen.entry.started?))))
            .collect();
        // A hold of the queue ends when its owner says so: nobody waits for its end.
        let awaited = open.iter().filter(|seen| {
            let what = &seen.entry.what;
            !what.command.is_empty() && what.is_awaited() && is_own(seen)
        });
        let awaited: BTreeSet<_> = awaited.map(RunEnds::place).collect();
        let awaiting: BTreeSet<&String> =
            awaited.iter().map(|(owner, ..)| *owner).collect();
        let passed = |seen: &Seen| matches!(seen.state, State::Ended(End::Passed));
        let (pushes, ended): (Vec<&Seen>, Vec<&Seen>) =
            ended.iter().partition(|seen| !is_own(seen));
        let (mut later, ended): (Vec<&Seen>, Vec<&Seen>) =
            ended.into_iter().partition(|seen| {
                !seen.entry.what.command.is_empty()
                    && awaited.contains(&RunEnds::place(seen))
            });
        // When each owner with others open hears; a run that died has no end to count a minute from.
        let mut due: BTreeMap<&String, Timestamp> = BTreeMap::new();
        for seen in ended
            .iter()
            .filter(|seen| awaiting.contains(&seen.entry.what.owner))
        {
            let told = seen
                .entry
                .ended
                .map_or(now, |end| Timestamp::from(end) + TOGETHER);
            let first = due.entry(&seen.entry.what.owner).or_insert(told);
            *first = told.min(*first);
        }
        due.retain(|_, due| *due > now);
        let (joined, ended): (Vec<&Seen>, Vec<&Seen>) = ended
            .into_iter()
            .partition(|seen| due.contains_key(&seen.entry.what.owner));
        later.extend(joined);
        self.due = due.into_values().min();
        let (reads, pushes) = self.read_there(pushes);
        later.extend(reads);
        let long: BTreeMap<u64, (&Entry, i64)> = open
            .iter()
            .filter_map(|seen| {
                Some((seen.entry.id, (&seen.entry, RunEnds::long(seen, now)?)))
            })
            .collect();
        let short = open
            .iter()
            .filter(|seen| seen.entry.what.lane == Lane::Short);
        let behind = short.filter(|seen| seen.entry.started.is_none()).count();
        let slow = self.slow(&open, &unread, told, now);
        let anew = RunEnds::compiled_anew(ended.iter().copied());
        let server = RunEnds::slow_server(open.iter().chain(&over), told);
        let directory = self.staff.members()?.directory;
        let mut tells: Vec<Tell> = self.staff.read(|_, roster| {
            let began = begun.iter().filter(|(id, _)| !told.begun.contains(id)).map(
                |(_, (entry, started))| {
                    (&entry.what, RunEnds::began(entry, *started), Wake::Now)
                },
            );
            let hangs = long.iter().filter(|(id, _)| !told.long.contains(id));
            let hangs = hangs.map(|(_, (entry, minutes))| {
                let text = self.hangs(entry, *minutes, behind);
                (&entry.what, text, Wake::Now)
            });
            let slow = slow.into_iter().map(|(what, text)| (what, text, Wake::Now));
            let over = ended.iter().chain(&pushes).copied();
            let over = over.filter_map(|seen| {
                let owner = &seen.entry.what.owner;
                let own = is_own(&seen);
                let wake = match own && passed(seen) && awaiting.contains(owner) {
                    true => Wake::Ride,
                    false => Wake::Now,
                };
                Some((&seen.entry.what, self.told(seen)?, wake))
            });
            // What is of one piece is one message, which waits there.
            let mut texts: BTreeMap<(String, Option<Action>), (Vec<String>, Wake)> =
                BTreeMap::new();
            let addressed = began.chain(hangs).chain(slow).chain(over).filter_map(
                |(what, text, wake)| {
                    let owner = &what.owner;
                    let address = match roster.member(owner) {
                        Some(_) => owner.clone(),
                        None => directory.hears(owner)?.to_owned(),
                    };
                    Some(((address, RunEnds::piece(what)), text, wake))
                },
            );
            for (to, text, wake) in addressed {
                let (told, wakes) = texts.entry(to).or_insert((Vec::new(), Wake::Ride));
                told.push(text);
                if wake == Wake::Now {
                    *wakes = Wake::Now;
                }
            }
            let tells = texts.into_iter();
            tells
                .map(|(to, (texts, wake))| RunEnds::tell(to, &texts, wake))
                .collect()
        })?;
        tells.extend(server);
        tells.extend(anew);
        // What was told of a run that did not read now is told no second time.
        told.begun.retain(|id| unread.contains(id));
        told.begun.extend(begun.into_keys());
        told.long.retain(|id| unread.contains(id));
        told.long.extend(long.into_keys());
        told.last = open
            .iter()
            .chain(&over)
            .map(|seen| seen.entry.id)
            .chain(told.last)
            .max()
            .or(Some(0));
        told.open = open
            .iter()
            .chain(later)
            .map(|seen| seen.entry.id)
            .chain(unread)
            .collect();
        Ok(tells)
    }
}
