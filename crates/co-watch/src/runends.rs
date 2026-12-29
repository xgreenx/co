//! The run ends duty: tells each member once that its hold of the machine's queue began, that a run of its own keeps
//! the short ones waiting for long or takes far longer than usual, and how each run of its own ended, with how many
//! tests ran and what failed, so nobody watches the queue or opens a log to learn that. What one pass finds for a
//! member is one message, and so are ends that come within a minute while another run of the member is open. A passed
//! run is told with the last end of its member's runs in the same clone, or with the first that did not pass. A message
//! wakes the member, but for passed runs while another run of its own is not over: that one's end wakes it. A team lead
//! hears once of a compiler's cache on the slow cores. A run whose record did not read is looked at again by the next pass.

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
    MANAGER,
    Refusal,
    TEAM_LEAD,
};
use co_lints::{
    Lint,
    LintMode,
    LintRules,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        record::Wake,
        room::{
            Part,
            Room,
        },
    },
};
use co_run::{
    End,
    Entry,
    Heard,
    Joins,
    Lane,
    Looked,
    Reading,
    Runners,
    Runs,
    Seen,
    State,
    Tested,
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
    },
    lints::TriedGuards,
    listed::FirstFew,
    runwatch::JobLog,
};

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
/// How many failures a message names.
const NAMED: usize = 5;
/// How many guards a message names.
const GUARDS: usize = 20;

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

/// What a run's output says of its end.
#[derive(Default)]
struct Said {
    /// How many tests ended, as the message says it; nothing where that isn't known and none is missed.
    ran: String,
    /// What failed, or what it did last, as the message says it.
    failed: Option<String>,
}

impl RunEnds {
    /// What the output of a run that passed, failed or fell silent says; nothing of any other. Where it does not read, how
    /// many tests ran is told by the run's own file alone.
    fn said(&self, seen: &Seen) -> Said {
        let State::Ended(end @ (End::Passed | End::Failed(_) | End::Silent(_))) =
            &seen.state
        else {
            return Said::default();
        };
        let id = seen.entry.id;
        let log = match self.runs.output(id) {
            Ok(log) => log,
            Err(error) => {
                tracing::warn!(id, %error, "co_watch::runends::RunEnds::said: a run's output does not read");
                let told = seen.entry.tested.and_then(Tested::told);
                let told = told.unwrap_or_else(|| "its output does not read".to_owned());
                return Said {
                    ran: format!(", {told}"),
                    failed: None,
                };
            }
        };
        let main = Joins::main_of(&log);
        let log = JobLog(&log);
        Said {
            ran: self.ran(&seen.entry, end, &log),
            failed: match end {
                End::Failed(_) => {
                    let main =
                        main.map(|main| format!("tested as merged with main at {main}"));
                    let said = self.failed(&seen.entry, &log).into_iter().chain(main);
                    Some(said.collect::<Vec<_>>().join("; "))
                        .filter(|said| !said.is_empty())
                }
                End::Silent(_) => RunEnds::last(&seen.entry, &log),
                _ => None,
            },
        }
    }

    /// How many tests ran, as its file says; for one that lacks it, as its `log` does. One that passed and should have told it
    /// says that it did not, since it may have run none.
    fn ran(&self, entry: &Entry, end: &End, log: &JobLog<'_>) -> String {
        let passed = *end == End::Passed;
        let tested = match entry.tested {
            Some(Tested::Unknown) if !passed => None,
            Some(tested) => Some(tested),
            None => {
                let runners = Runners::readable(&self.build);
                let ran = runners.ran(log.0);
                if ran.is_none() && passed && runners.run_by(&entry.what.command) {
                    return ", its output does not tell how many tests ran".to_owned();
                }
                ran.map(Tested::Ran)
            }
        };
        let told = tested.and_then(Tested::told);
        told.map_or(String::new(), |told| format!(", {told}"))
    }

    /// The last line of a run that fell silent, under the same rule as [`RunEnds::failed`].
    fn last(entry: &Entry, log: &JobLog<'_>) -> Option<String> {
        let line = log.last_line().filter(|_| !RunEnds::private(entry))?;
        Some(format!("its last line: {line}"))
    }

    /// Whether the output may hold what is private: the run has a reason to go ahead or to stay here.
    fn private(entry: &Entry) -> bool {
        entry.what.front.is_some() || entry.what.mac.is_some()
    }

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

    /// Whose run it is, and in which clone: a member goes on there once the last of them ended.
    fn place(seen: &Seen) -> (&String, &PathBuf) {
        (&seen.entry.what.owner, &seen.entry.what.clone)
    }

    /// What failed in a run: its tests, else the compiler's first error. A run that has a reason to go ahead or to stay
    /// here may read what is private, so of its output only names are told.
    fn failed(&self, entry: &Entry, log: &JobLog<'_>) -> Option<String> {
        let runners = Runners::readable(&self.build);
        let mut names: Vec<String> = log.failed_tests(&runners).into_iter().collect();
        if names.is_empty()
            && !RunEnds::private(entry)
            && let Some(error) = log.first_error()
        {
            return Some(format!("its first error: {error}"));
        }
        if names.is_empty() {
            names.extend(log.failures(&runners).iter().map(ToString::to_string));
        }
        (!names.is_empty()).then(|| format!("failed: {}", FirstFew::<NAMED>::of(names)))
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
    fn hangs(entry: &Entry, minutes: i64, behind: usize) -> String {
        let id = entry.id;
        let behind = match behind {
            1 => "1 run waits".to_owned(),
            runs => format!("{runs} runs wait"),
        };
        format!(
            "**Run {id} may hang:** it has had the short lane for {minutes} minutes, and {behind} behind it. Look at \
             its output, and end it if it hangs: `co run out {id} --because …`."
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
    ) -> Vec<(&'s String, String)> {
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
                slow.push((&what.owner, text));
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

    /// The path of each program that a run which passed built, as the message says it.
    fn built(&self, seen: &Seen) -> String {
        if seen.state != State::Ended(End::Passed) {
            return String::new();
        }
        let id = seen.entry.id;
        let programs = self.runs.programs(id).unwrap_or_else(|error| {
            tracing::warn!(id, %error, "co_watch::runends::RunEnds::built: a run's programs do not read");
            Vec::new()
        });
        if programs.is_empty() {
            return String::new();
        }
        let named = programs
            .iter()
            .map(|program| format!("`{}`", program.display()));
        format!("it built {}; ", FirstFew::<NAMED>::of(named))
    }

    /// What a run that switched the guards of contracts off in turn found, as the message says it.
    fn tried(&self, seen: &Seen) -> String {
        let id = seen.entry.id;
        let what = &seen.entry.what;
        if what.in_turn.is_none() || seen.state != State::Ended(End::Passed) {
            return String::new();
        }
        let log = self.runs.output(id).unwrap_or_else(|error| {
            tracing::warn!(id, %error, "co_watch::runends::RunEnds::tried: a run's output does not read");
            String::new()
        });
        let Some(tried) = TriedGuards::of(what, &log) else {
            return "it told nothing of the guards that it switched off; ".to_owned();
        };
        let all = tried.heard.len();
        let missed = tried
            .heard
            .iter()
            .filter(|one| **one == Heard::Missed)
            .count();
        let untried = tried.untried();
        let mut says = Vec::new();
        if missed + untried == 0 {
            says.push(format!(
                "a test misses each of the {all} guards that it switched off"
            ));
        }
        if missed > 0 {
            let names = tried.missed().map(|name| format!("`{name}`"));
            let names = FirstFew::<GUARDS>::of(names);
            let each = match missed {
                1 => "this guard".to_owned(),
                missed => format!("each of these {missed} guards"),
            };
            says.push(match tried.unheard.as_slice() {
                [] => format!(
                    "**with {each} off, every test still passes:** {names}. A test for it, or the \
                     code as it is: that is yours to decide"
                ),
                unheard => format!(
                    "no test misses {missed} of the {all} guards that it switched off, but {}: {names}",
                    unheard.join(", and ")
                ),
            });
        }
        if untried > 0 {
            says.push(format!(
                "{untried} of the {all} guards were not tried to the end"
            ));
        }
        if self.waits_for_answers() {
            says.push("run `co pr link` again, which records it".to_owned());
        }
        format!("{}; ", says.join("; "))
    }

    /// Whether an approve or a draft waits until the author was asked about the guards.
    fn waits_for_answers(&self) -> bool {
        let mode =
            LintRules::of(&self.build).map(|rules| rules.mode(Lint::UNTESTED_GUARD.name));
        !matches!(mode, Ok(LintMode::Told | LintMode::Off))
    }

    /// What the owner of a run that is over reads; none where it knows, having ended the run itself.
    fn told(&self, seen: &Seen) -> Option<String> {
        let entry = &seen.entry;
        match &seen.state {
            State::Out { out, .. } if out.by == entry.what.owner => return None,
            State::Ended(End::Released) => return None,
            _ => {}
        }
        if let Some(message) = entry.message() {
            return Some(message);
        }
        match (entry.target(), &seen.state) {
            // One that its member let go unchecked: they read that where they pushed.
            (Some(_), State::Ended(End::Answered(_))) => return None,
            (Some(_), State::Died { .. }) => return Some(self.runs.unsaid(seen)),
            _ => {}
        }
        let Said { ran, failed } = self.said(seen);
        let ended = format!("**Run {} {}{ran}", entry.id, seen.state);
        let failed = failed
            .map(|failed| format!("{failed}; "))
            .unwrap_or_default();
        let output = format!(
            "{failed}{}{}its output: {}",
            self.built(seen),
            self.tried(seen),
            self.runs.log(entry.id).display()
        );
        let command = entry.what.said();
        Some(match command.split_once('\n') {
            _ if command.is_empty() => {
                format!("{ended}.** It was your hold of the queue.")
            }
            // A script stands in the run's file; a message has room for its first line.
            Some((first, _)) => format!("{ended}:** `{first} …`; {output}"),
            None => format!("{ended}:** `{command}`; {output}"),
        })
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
            awaited.iter().map(|(owner, _)| *owner).collect();
        let passed = |seen: &Seen| matches!(seen.state, State::Ended(End::Passed));
        let (pushes, ended): (Vec<&Seen>, Vec<&Seen>) =
            ended.iter().partition(|seen| !is_own(seen));
        let stopped: BTreeSet<_> = ended
            .iter()
            .copied()
            .filter(|seen| !passed(seen))
            .map(RunEnds::place)
            .collect();
        let (mut later, ended): (Vec<&Seen>, Vec<&Seen>) =
            ended.into_iter().partition(|seen| {
                let place = RunEnds::place(seen);
                passed(seen) && awaited.contains(&place) && !stopped.contains(&place)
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
        // A session that a task names and the staff never hired, such as the first one of a new company, hears at its
        // session, which no name of the staff stands for.
        let directory = self.staff.members()?.directory;
        let session = |owner: &str| {
            let mut named = directory.names.iter();
            named
                .find(|(session, name)| *session == owner || *name == owner)
                .map(|(session, _)| session.clone())
        };
        let mut tells: Vec<Tell> = self.staff.read(|_, roster| {
            let began = begun.iter().filter(|(id, _)| !told.begun.contains(id)).map(
                |(_, (entry, started))| {
                    (
                        &entry.what.owner,
                        RunEnds::began(entry, *started),
                        Wake::Now,
                    )
                },
            );
            let hangs = long.iter().filter(|(id, _)| !told.long.contains(id));
            let hangs = hangs.map(|(_, (entry, minutes))| {
                let text = RunEnds::hangs(entry, *minutes, behind);
                (&entry.what.owner, text, Wake::Now)
            });
            let slow = slow
                .into_iter()
                .map(|(owner, text)| (owner, text, Wake::Now));
            let over = ended.iter().chain(&pushes).copied();
            let over = over.filter_map(|seen| {
                let owner = &seen.entry.what.owner;
                let own = is_own(&seen);
                let wake = match own && passed(seen) && awaiting.contains(owner) {
                    true => Wake::Ride,
                    false => Wake::Now,
                };
                Some((owner, self.told(seen)?, wake))
            });
            let mut texts: BTreeMap<String, (Vec<String>, Wake)> = BTreeMap::new();
            let addressed = began.chain(hangs).chain(slow).chain(over).filter_map(
                |(owner, text, wake)| {
                    let address = match roster.member(owner) {
                        Some(_) => owner.clone(),
                        None => session(owner)?,
                    };
                    Some((address, text, wake))
                },
            );
            for (address, text, wake) in addressed {
                let (told, wakes) =
                    texts.entry(address).or_insert((Vec::new(), Wake::Ride));
                told.push(text);
                if wake == Wake::Now {
                    *wakes = Wake::Now;
                }
            }
            let tells = texts.into_iter();
            tells
                .map(|(owner, (texts, wake))| {
                    Tell::notice(owner, texts.join("\n\n"), wake)
                })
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
