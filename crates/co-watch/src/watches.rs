//! The watches duty: runs the programs that `build/watches.toml` names, each at its pace. What a program prints is how
//! things stand, and nothing while all is well. A standing other than the one told last is told once, its end too. An
//! alarm for a research calls a free member of its role, and a lead hears it too where nobody read it within the watch's
//! own patience. A program that fails has not read, which is told as of any try that fails, after that patience.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashSet,
    },
    mem,
    num::NonZeroU32,
    panic,
    path::PathBuf,
    thread,
    time::Duration,
};

use co_core::{
    Build,
    CommandRunner,
    CompanyRoles,
    ConfigError,
    Env,
    Minute,
    ProgramFile,
    TEAM_LEAD,
};
use co_messages::{
    members::Standing,
    messages::{
        mailroom::Mailroom,
        record::Wake,
    },
    msg::notices::{
        NoticeError,
        WatcherSends,
    },
};
use co_store::action::{
    Act,
    Action,
};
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
    /// Who hears of it: a role that leads work, such as `manager`, or a research, such as
    /// `release-operator/research/T-0001/Watches`, whose role has a free member called to each alarm. An alarm for the bare
    /// name of any other role goes to a lead.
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
    /// Nobody would hear a watch.
    #[error(
        "{FILE}: nobody reads {to:?}, to which the watch {name} tells its alarms: name a role, or a research of one, such as \
         `release-operator/research/T-0001/Watches`"
    )]
    Unheard {
        /// The watch.
        name: String,
        /// Its address.
        to: String,
    },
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
        for watch in &file.watch {
            if !names.insert(&watch.name) {
                return Err(WatchesFileError::Twice(watch.name.clone()));
            }
            let research = watch.research();
            let role = research.as_ref().map_or(&*watch.to, |on| on.role.as_str());
            if !CompanyRoles::known(role) && !build.roles()?.has(role) {
                return Err(WatchesFileError::Unheard {
                    name: watch.name.clone(),
                    to: watch.to.clone(),
                });
            }
        }
        Ok(file.watch)
    }

    /// The research that hears of it; none where a role does.
    fn research(&self) -> Option<Action> {
        let action: Action = self.to.parse().ok()?;
        matches!(action.act, Act::Research(_)).then_some(action)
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
    /// Its alarm, where that waits at a research.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    asked: Option<Asked>,
    /// The addresses that heard an alarm of it since all was well: each hears what it changes to, and its end.
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    heard: BTreeSet<String>,
}

/// An alarm that waits at a research for a member of its role.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Asked {
    /// What it says.
    text: String,
    /// When it was told.
    at: Timestamp,
    /// Whether a lead heard that nobody read it.
    lead: bool,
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
            asked: None,
            heard: BTreeSet::new(),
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
    /// The messages, which tell whether an alarm was read, and where one that is over is taken back.
    sends: WatcherSends,
}

impl<R> Watches<R> {
    /// The duty that runs `watches` in the checkout `main` by `runner`, each program with little of `env`, and tells by `sends`.
    pub fn new(
        watches: Vec<Watch>,
        main: PathBuf,
        runner: R,
        env: Env,
        sends: WatcherSends,
    ) -> Watches<R> {
        Watches {
            watches,
            programs: OwnPrograms::new(main, DEADLINE, env),
            runner,
            next: None,
            tried: Vec::new(),
            sends,
        }
    }

    /// The messages of `tell`, by which `watch` stands otherwise than before at `now`: its alarm of before is taken back, and
    /// whoever heard one since all was well hears this too.
    fn tells(
        &self,
        watch: &Watch,
        tell: Tell,
        stands: &mut Stands,
        now: Timestamp,
    ) -> Result<Vec<Tell>, NoticeError> {
        if let Some(before) = stands.asked.take() {
            self.sends.take_back(&before.text)?;
        }
        let mut heard = mem::take(&mut stands.heard);
        if tell.notice {
            // A record of before says nothing of who heard it.
            if heard.is_empty() {
                return Ok(vec![tell]);
            }
            let over = heard.iter();
            let over = over.map(|to| Tell::notice(to, &tell.text, tell.wake));
            return Ok(over.collect());
        }
        let research = watch.research();
        let waits_there = research.as_ref().is_some_and(|on| self.is_read_at(on));
        let alarm = match (research, waits_there) {
            (Some(_), true) => {
                stands.asked = Some(Asked {
                    text: tell.text.clone(),
                    at: now,
                    lead: false,
                });
                Tell::owed(&watch.to, &tell.text, tell.wake)
            }
            (Some(_), false) => Tell::act(TEAM_LEAD, &tell.text, tell.wake),
            (None, _) => tell.clone(),
        };
        let others = heard.iter().filter(|to| **to != alarm.address);
        let others = others.map(|to| Tell::notice(to, &tell.text, tell.wake));
        let mut tells: Vec<Tell> = others.collect();
        heard.insert(alarm.address.clone());
        stands.heard = heard;
        tells.insert(0, alarm);
        Ok(tells)
    }

    /// Whether somebody comes to an alarm at `research`: its task is open, and it is known who works on what. A lead hears it
    /// otherwise.
    fn is_read_at(&self, research: &Action) -> bool {
        if !self.sends.room.read(Mailroom::knows_runners) {
            return false;
        }
        let set = self.sends.settings.now();
        match self.sends.staff.told(research, &set) {
            Ok(told) => told.standing == Standing::Open,
            Err(error) => {
                tracing::warn!(%research, %error, "co daemon: a lead hears an alarm, since its research does not read");
                false
            }
        }
    }

    /// The word to a lead of the alarm `asked` of `watch`, where nobody read it within the patience of that at `now`; else how
    /// long it still waits, none where it was read.
    fn unread(
        &self,
        watch: &Watch,
        asked: &mut Asked,
        now: Timestamp,
    ) -> (Option<Tell>, Option<Duration>) {
        let is_unread = |text: &str| {
            let room = &self.sends.room;
            room.read(|mailroom| mailroom.is_asked_unread(text))
        };
        // One that this pass tells goes out after it.
        let is_told = asked.at < now;
        if asked.lead || is_told && !is_unread(&asked.text) {
            return (None, None);
        }
        let left = (asked.at + watch.patience).duration_since(now);
        if left.is_positive() {
            return (None, Some(left.unsigned_abs()));
        }
        asked.lead = true;
        let text = format!(
            "**Nobody read this alarm,** which waits at {} since {} UTC:\n{}",
            watch.to,
            Minute(asked.at),
            asked.text
        );
        (Some(Tell::act(TEAM_LEAD, text, Wake::Now)), None)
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
    /// An alarm waits for nothing: a lead hears one for a research while it is not known who works on what.
    const WAITS: bool = false;
    type Told = WatchesTold;
    type Error = NoticeError;

    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.next
    }

    /// A watch that does not read keeps what is told of it, and the count of the readings that differ.
    fn pass(
        &mut self,
        told: &mut WatchesTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, NoticeError> {
        let is_kept =
            |name: &String| self.watches.iter().any(|watch| watch.name == *name);
        for (_, gone) in told.0.iter().filter(|(name, _)| !is_kept(name)) {
            if let Some(asked) = &gone.asked {
                self.sends.take_back(&asked.text)?;
            }
        }
        told.0.retain(|name, _| is_kept(name));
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
                // A notice at a research calls nobody.
                to: match watch.research() {
                    Some(_) => TEAM_LEAD.to_owned(),
                    None => watch.to.clone(),
                },
                patience: watch.patience,
                failed: read.as_ref().err().cloned(),
            });
            next = next.min(watch.every.whole());
            let stands = told.0.entry(watch.name.clone());
            let stands = stands.or_insert_with(|| Stands::new(now));
            stands.tried = now;
            match read {
                Ok(text) => {
                    if let Some(tell) = stands.after(watch, text, now) {
                        tells.extend(self.tells(watch, tell, stands, now)?);
                    }
                }
                Err(error) => {
                    tracing::warn!(watch = %watch.name, %error, "co daemon: a watch did not read");
                }
            }
        }
        for watch in &self.watches {
            let Some(stands) = told.0.get_mut(&watch.name) else {
                continue;
            };
            if let Some(asked) = &mut stands.asked {
                let (tell, left) = self.unread(watch, asked, now);
                stands
                    .heard
                    .extend(tell.iter().map(|tell| tell.address.clone()));
                tells.extend(tell);
                next = left.map_or(next, |left| next.min(left));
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
