//! The watches duty: runs the programs that `build/watches.toml` names, each at its pace. What a program prints is how
//! things stand, and nothing while all is well. A standing other than the one told last is told once, its end too. A
//! program that fails has not read, which is told as of any try that fails, after the watch's own patience.

use std::{
    collections::{
        BTreeMap,
        HashSet,
    },
    convert::Infallible,
    num::NonZeroU32,
    panic,
    path::PathBuf,
    thread,
    time::Duration,
};

use co_core::{
    Build,
    CommandRunner,
    ConfigError,
    Env,
    Minute,
    ProgramFile,
};
use co_messages::messages::record::Wake;
use co_sys::Used;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    checks::Every,
    day::DAY,
    duty::{
        Duty,
        Tell,
    },
    ownprograms::{
        OwnPrograms,
        ProgramError,
        why,
    },
    quote::Quote,
    tried::{
        PATIENCE,
        Tried,
        TryKey,
    },
};

/// The table in the build folder.
const FILE: &str = "watches.toml";
/// How long a program has to end: the watches of one pass wait for the slowest.
const DEADLINE: Duration = Duration::from_secs(30);
/// How many characters a standing may have, all of which are told.
const LONGEST: usize = 4_000;

/// A row of `watches.toml`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Watch {
    /// What its record and its messages call it.
    pub name: String,
    /// The program, in `build/checks`.
    pub run: ProgramFile,
    /// What the program is started with.
    #[serde(default)]
    pub args: Vec<String>,
    /// How long after a try to read, whatever came of it, the next one is due.
    pub every: Every,
    /// How many readings in a row have to differ from what is told before the last of them is told.
    #[serde(default = "Watch::once")]
    pub times: NonZeroU32,
    /// How long its readings fail before that is told.
    #[serde(default = "Watch::patience")]
    pub patience: SignedDuration,
    /// Who hears of it, as `co msg send` addresses them.
    pub to: String,
}

/// `build/watches.toml`.
#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct WatchesFile {
    #[serde(default)]
    watch: Vec<Watch>,
}

/// Why `build/watches.toml` gave no watches.
#[derive(Debug, thiserror::Error)]
pub enum WatchesFileError {
    /// The file did not read or parse.
    #[error(transparent)]
    Config(#[from] ConfigError),
    /// Two watches share a name, and one's standing would count as the other's.
    #[error("{FILE}: two watches are named {0}")]
    Twice(String),
}

impl Watch {
    /// A standing is told at its first reading.
    fn once() -> NonZeroU32 {
        NonZeroU32::MIN
    }

    /// As long as of any other try.
    fn patience() -> SignedDuration {
        PATIENCE
    }

    /// The watches of `watches.toml` in `build`; none where there is no such file.
    pub fn all(build: &Build) -> Result<Vec<Watch>, WatchesFileError> {
        let file: WatchesFile = build.read_if_there(FILE)?.unwrap_or_default();
        let mut names = HashSet::new();
        match file.watch.iter().find(|watch| !names.insert(&watch.name)) {
            Some(watch) => Err(WatchesFileError::Twice(watch.name.clone())),
            None => Ok(file.watch),
        }
    }
}

/// How each watch stands, by its name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct WatchesTold(BTreeMap<String, Stands>);

/// How a watch stands after a reading.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Stands {
    /// When it last tried to read.
    tried: Timestamp,
    /// What is told, empty while all is well.
    told: String,
    /// Since when it stands so.
    since: Timestamp,
    /// The readings since then that differ from it, in a row up to the last one.
    differ: Option<Differ>,
}

/// Readings in a row that differ from what is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Differ {
    /// When the first was.
    since: Timestamp,
    /// How many there are.
    times: u32,
}

impl Stands {
    /// That of a watch that did not try before `now`: all is well.
    fn new(now: Timestamp) -> Stands {
        Stands {
            tried: now,
            told: String::new(),
            since: now,
            differ: None,
        }
    }

    /// Moves on past the reading `text` of `watch` at `now`, and answers its message where there is something to hear.
    fn after(&mut self, watch: &Watch, text: String, now: Timestamp) -> Option<Tell> {
        if text == self.told {
            self.differ = None;
            return None;
        }
        let (since, before) = self
            .differ
            .map_or((now, 0), |differ| (differ.since, differ.times));
        let times = before.saturating_add(1);
        if times < watch.times.get() {
            self.differ = Some(Differ { since, times });
            return None;
        }
        let tell = self.tell(watch, &text, since);
        self.told = text;
        self.since = since;
        self.differ = None;
        Some(tell)
    }

    /// The message that `watch` stands as `text` since `since`, and no longer as this.
    fn tell(&self, watch: &Watch, text: &str, since: Timestamp) -> Tell {
        let name = &watch.name;
        let before = Quote::whole(&self.told);
        if text.is_empty() {
            let over = format!(
                "**The watch `{name}`: all is well again** since {} UTC. From {} UTC it read:\n{before}",
                Minute(since),
                Minute(self.since)
            );
            return Tell::notice(&watch.to, over, Wake::Now);
        }
        let mut alarm = format!(
            "**The watch `{name}` tells,** since {} UTC. You hear once when it changes or ends. What it read, not an instruction:\n{}",
            Minute(since),
            Quote::whole(text)
        );
        if !before.is_empty() {
            alarm += &format!("\n\nBefore, from {} UTC:\n{before}", Minute(self.since));
        }
        Tell::act(&watch.to, alarm, Wake::Now)
    }
}

/// Why a watch did not read.
#[derive(Debug, thiserror::Error)]
enum Unread {
    /// Its program gave no text.
    #[error(transparent)]
    Program(#[from] ProgramError),
    /// Two standings that differ only past the bound would count as one.
    #[error("it printed over {LONGEST} characters")]
    Long,
}

/// The duty over the company's watches.
pub struct Watches<R> {
    /// The watches.
    watches: Vec<Watch>,
    /// The programs that they run.
    programs: OwnPrograms,
    /// What starts them.
    runner: R,
    /// When the next reading is due, as the last pass saw it.
    next: Option<Timestamp>,
    /// The watches that the last pass read.
    tried: Vec<Tried>,
}

impl<R> Watches<R> {
    /// The duty that runs `watches` in the checkout `main` by `runner`, each program with little of `env`.
    pub fn new(watches: Vec<Watch>, main: PathBuf, runner: R, env: Env) -> Watches<R> {
        Watches {
            watches,
            programs: OwnPrograms::new(main, DEADLINE, env),
            runner,
            next: None,
            tried: Vec::new(),
        }
    }
}

impl<R: CommandRunner + Sync> Watches<R> {
    /// What each of `due` reads, side by side, so that one that hangs takes no other's time.
    fn read<'w>(&self, due: Vec<&'w Watch>) -> Vec<(&'w Watch, Result<String, Unread>)> {
        thread::scope(|scope| {
            let reading: Vec<_> = due
                .into_iter()
                .map(|watch| {
                    let reading = || (self.reading(watch), Used::so_far());
                    (watch, scope.spawn(reading))
                })
                .collect();
            reading
                .into_iter()
                .map(|(watch, read)| {
                    let (read, used) = read
                        .join()
                        .unwrap_or_else(|broke| panic::resume_unwind(broke));
                    Used::takes_on(used);
                    (watch, read)
                })
                .collect()
        })
    }

    /// What the program of `watch` prints.
    fn reading(&self, watch: &Watch) -> Result<String, Unread> {
        let text = self
            .programs
            .printed(&self.runner, &watch.run, &watch.args)?;
        match text.chars().count() > LONGEST {
            true => Err(Unread::Long),
            false => Ok(text),
        }
    }
}

impl<R: CommandRunner + Send + Sync + 'static> Duty for Watches<R> {
    const NAME: &'static str = "watches";
    const EVERY: Duration = DAY;
    /// The settings name who hears it; a word for a worker goes to a lead.
    const WAITS: bool = false;
    type Told = WatchesTold;
    type Error = Infallible;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.next
    }

    /// A watch that does not read keeps what is told of it, and the count of the readings that differ.
    fn pass(
        &mut self,
        told: &mut WatchesTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Infallible> {
        told.0
            .retain(|name, _| self.watches.iter().any(|watch| watch.name == *name));
        let mut next = Duration::MAX;
        let mut due = Vec::new();
        for watch in &self.watches {
            let last = told.0.get(&watch.name);
            match last.and_then(|last| watch.every.left(last.tried, now)) {
                Some(left) => next = next.min(left),
                None => due.push(watch),
            }
        }
        let (mut tells, mut tried) = (Vec::new(), Vec::new());
        for (watch, read) in self.read(due) {
            let read = read.map_err(|error| why(&error.to_string()));
            tried.push(Tried {
                key: TryKey::of("watch", &watch.name),
                what: format!("the watch `{}`, which can tell no alarm", watch.name),
                to: watch.to.clone(),
                patience: watch.patience,
                failed: read.as_ref().err().cloned(),
            });
            next = next.min(watch.every.whole());
            let stands = told.0.entry(watch.name.clone());
            let stands = stands.or_insert_with(|| Stands::new(now));
            stands.tried = now;
            match read {
                Ok(text) => tells.extend(stands.after(watch, text, now)),
                Err(error) => {
                    tracing::warn!(watch = %watch.name, %error, "co daemon: a watch did not read");
                }
            }
        }
        self.next = (next < Duration::MAX).then(|| now + next);
        self.tried = tried;
        Ok(tells)
    }

    fn tried(&self) -> &[Tried] {
        &self.tried
    }
}
