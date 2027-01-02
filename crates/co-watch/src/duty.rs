//! The watcher's timed duties, which the daemon runs: each reads its source at its own pace against what it told
//! before, and names the messages to send. Each runs on a thread of its own, so a slow or failing one holds up no
//! other.

use std::{
    cell::Cell,
    collections::BTreeSet,
    error::Error,
    fmt,
    fs,
    io,
    panic::{
        self,
        AssertUnwindSafe,
    },
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        atomic::{
            AtomicBool,
            Ordering,
        },
        mpsc::{
            self,
            Receiver,
            RecvTimeoutError,
            Sender,
        },
    },
    thread::{
        self,
        JoinHandle,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Clock,
    ConfigError,
    Home,
    IfThere as _,
    Live,
    MANAGER,
    Refusal,
    TEAM_LEAD,
    daemon::StoreId,
};
use co_github::{
    GitHubError,
    Part,
};
use co_ledger::LogError;
use co_messages::{
    envelope::MessageId,
    messages::{
        mailroom::MailroomError,
        record::{
            Matter,
            Sent,
            Teller,
            Wake,
        },
    },
    msg::{
        acted::{
            AskedAct,
            Named,
        },
        notices::{
            About,
            NoticeError,
            WatcherSends,
        },
    },
};
use co_run::RunsError;
use co_store::{
    action::Action,
    order::Subtask,
    roster::RosterError,
    store::{
        ReadStore,
        StoreError,
    },
    task::LoadError,
};
#[cfg(target_os = "macos")]
use co_sys::Notifications;
use co_sys::Used;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Deserializer,
    Serialize,
    de::DeserializeOwned,
};

use crate::{
    kernel::Kernel,
    state::{
        StateError,
        StateFile,
    },
    tried::{
        Failing,
        PATIENCE,
        Tried,
        TryKey,
    },
    watcher::Input,
};

pub mod news;

/// The rest of a duty that reads the tasks at each change of the store, which changes every few seconds.
pub(crate) const STORE_REST: Duration = Duration::from_secs(10);
/// How soon a duty looks again while the owner's hold stands.
pub const RECHECK: Duration = Duration::from_secs(30);
/// The shortest a duty waits after a failed turn, whose moment may have passed while the fault lasts.
pub const CALM: Duration = Duration::from_secs(60);
/// The longest a duty waits after a failed turn, so one whose next pass is a day away tries again the same day.
pub const RETRY: Duration = Duration::from_secs(300);
/// The role that looks into an alert, a failed run or a visitor's report.
pub(crate) const ON_CALL: &str = "on-call";
/// What tells a duty's thread to stop.
const STOP: Input = Input::Stopped("duties");
/// The folder of the duties' records in the daemon's state.
const RECORDS: &str = "watch-told";
/// How the name of the file ends that keeps what a duty can't do.
const FAILING: &str = ".failing.json";

/// A message a duty's pass names. The daemon logs it from the watcher with the address as `co msg send` resolves it,
/// so a role with standing members reaches one free member and `manager` every manager.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tell {
    /// The address, such as `team-lead` or `manager`.
    pub address: String,
    /// What it says.
    pub text: String,
    /// A notice asks nothing of its reader; any other message asks them to act.
    pub notice: bool,
    /// Whether it stays in its reader's queue as an ask until they answer it or the duty takes it back.
    pub owed: bool,
    /// When it reaches its recipients, as the duty that names it decides.
    pub wake: Wake,
    /// The one thing that it is of.
    pub of: Option<Matter>,
    /// The writes of its reader's that the duty waits for.
    pub acts: Vec<AskedAct>,
    /// The piece that it is about, for whoever works on it ([`To::piece`], [`To::action`], [`To::called`]).
    pub on: About,
    /// The rows that it has its reader take, as an offer or a call does.
    pub names: Vec<Subtask>,
}

/// Whom a duty's message is for. An address alone is a role, a lead, or a member that nobody gives another conversation: a word
/// to any other worker's name goes to a lead.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct To {
    address: String,
    on: About,
}

impl To {
    /// Whoever works on the piece of `member`'s that `on` names, where it waits for them; the lead of the task where that names
    /// no single one.
    pub fn piece(
        member: impl Into<String>,
        on: impl IntoIterator<Item: Into<Named>>,
    ) -> To {
        To {
            address: member.into(),
            on: About::Named(on.into_iter().map(Into::into).collect()),
        }
    }

    /// Whoever works on `action`, where it waits for them though the chat of `member` has left it; the lead of
    /// its task once nobody reads there any more.
    pub fn action(member: impl Into<String>, action: Action) -> To {
        To {
            address: member.into(),
            on: About::Action(action),
        }
    }

    /// Whoever works on the piece that `on` names, as [`To::piece`], for a word that somebody has to read soon: the lead of the
    /// task hears it while nobody reads there.
    pub fn soon(
        member: impl Into<String>,
        on: impl IntoIterator<Item: Into<Named>>,
    ) -> To {
        To {
            address: member.into(),
            on: About::Soon(on.into_iter().map(Into::into).collect()),
        }
    }

    /// The chat of `member` itself, for a word about its conversation and no piece of work.
    pub fn chat(member: impl Into<String>) -> To {
        To {
            address: member.into(),
            on: About::Chat,
        }
    }

    /// The chat of `member`, called to `action`: the word lies there where that chat runs it or is on its way to it, and else
    /// rings the chat under the action's name.
    pub fn called(member: impl Into<String>, action: Action) -> To {
        To {
            address: member.into(),
            on: About::Call(action),
        }
    }
}

impl From<String> for To {
    fn from(address: String) -> To {
        To {
            address,
            on: About::default(),
        }
    }
}

impl From<&String> for To {
    fn from(address: &String) -> To {
        To::from(address.clone())
    }
}

impl From<&str> for To {
    fn from(address: &str) -> To {
        To::from(address.to_owned())
    }
}

impl Tell {
    /// A notice to `to`, which asks no answer, reaching it as `wake` says.
    pub fn notice(to: impl Into<To>, text: impl Into<String>, wake: Wake) -> Tell {
        let To { address, on } = to.into();
        Tell {
            address,
            on,
            text: text.into(),
            notice: true,
            owed: false,
            wake,
            of: None,
            acts: Vec::new(),
            names: Vec::new(),
        }
    }

    /// `text` as a notice that wakes the manager and the team leads now.
    pub fn leads(text: &str) -> [Tell; 2] {
        [MANAGER, TEAM_LEAD].map(|address| Tell::notice(address, text, Wake::Now))
    }

    /// A message that `to` acts on, reaching it as `wake` says. It leaves its reader's queue once read: the duty sees
    /// by its own source whether they acted.
    pub fn act(to: impl Into<To>, text: impl Into<String>, wake: Wake) -> Tell {
        let To { address, on } = to.into();
        Tell {
            address,
            on,
            text: text.into(),
            notice: false,
            owed: false,
            wake,
            of: None,
            acts: Vec::new(),
            names: Vec::new(),
        }
    }

    /// [`Tell::act`], held in its reader's queue until they answer it or the duty takes it back.
    pub(crate) fn owed(to: impl Into<To>, text: impl Into<String>, wake: Wake) -> Tell {
        Tell {
            owed: true,
            ..Tell::act(to, text, wake)
        }
    }

    /// This message, which `acts` of its reader's answer.
    pub(crate) fn answered_by(self, acts: &[AskedAct]) -> Tell {
        Tell {
            acts: acts.to_vec(),
            ..self
        }
    }

    /// This message, of the one thing `of`.
    pub fn of(self, of: Matter) -> Tell {
        Tell {
            of: Some(of),
            ..self
        }
    }

    /// Logs it by `sends` as `D` tells it, to `address` with `text`.
    fn log<D: Duty>(
        &self,
        sends: &WatcherSends,
        address: &str,
        text: &str,
    ) -> Result<MessageId, NoticeError> {
        let teller = Teller {
            duty: D::NAME.to_owned(),
            of: self.of.clone(),
        };
        let shaped = |sent| Sent {
            notice: self.notice,
            asks_back: self.owed,
            teller: Some(teller.clone()),
            ..sent
        };
        sends.tell((address, &self.on, &self.acts), text, self.wake, shaped)
    }
}

/// One of the watcher's timed duties.
///
/// The daemon runs each duty on a thread of its own, one pass at a time: the first at once, each next one as
/// [`Duty::every`] answers once the last ended. No pass runs under the owner's hold; the first after the lift runs at
/// once.
///
/// A pass reads its source against `told`, the record the duty keeps between passes, and answers the messages to
/// send. The daemon posts them in order, one whose address can't be reached to a team lead, records each one posted, and
/// once all are out saves `told` as the pass left it. A pass that fails or panics, or one whose post fails, leaves `told` as it was, so its news is told at the next
/// pass; the messages it had already posted are not posted again then.
pub trait Duty: Send + 'static {
    /// How long a duty rests after a pass, though news comes sooner: the next pass answers all that came by then. News after
    /// the rest brings its pass at once. None for a duty whose reader waits on each change.
    const REST: Duration = Duration::ZERO;

    /// The duty's name: its key in the daemon's told record and in its log lines.
    const NAME: &'static str;

    /// The longest the duty goes without a pass.
    const EVERY: Duration;

    /// The shortest wait for [`Duty::next`]: a moment that is past already brings no pass upon pass.
    const PAUSE: Duration = Duration::from_secs(1);

    /// Whether it waits until it is known who works on what: a pass may write down what it has to say before the word can go out,
    /// and a later one would not say it again. That is known once the seats of the reviews are read, so the duty that reads them
    /// goes on, and one goes on beside it for either of two reasons: it tells nobody, or it tells leads and managers alone.
    const WAITS: bool = true;

    /// What the duty keeps between passes; a duty with no record yet starts from its default.
    type Told: Serialize + DeserializeOwned + Default + Clone + PartialEq + Send;

    /// Why a pass failed.
    type Error: Error;

    /// The moment the duty has something to look at again, after a pass that ends at `now`; none where only
    /// [`Duty::EVERY`] says it.
    fn next(&self, _now: Timestamp) -> Option<Timestamp> {
        None
    }

    /// How long after a pass that ends at `now` the next one runs: until [`Duty::next`], within [`Duty::PAUSE`] and
    /// [`Duty::EVERY`]. The same for each duty, which says those three alone.
    fn every(&self, now: Timestamp) -> Duration {
        self.next(now).map_or(Self::EVERY, |next| {
            let left = Duration::try_from(next.duration_since(now)).unwrap_or_default();
            left.max(Self::PAUSE).min(Self::EVERY)
        })
    }

    /// The files and folders a change of which brings the next pass at once; none for a duty its pace alone runs.
    fn follows(&self) -> Vec<PathBuf> {
        Vec::new()
    }

    /// A source whose news brings the next pass at once; none for a duty its pace and the paths it follows run.
    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(None)
    }

    /// One pass at `now`: the messages to send, with `told` moved on past them.
    fn pass(
        &mut self,
        told: &mut Self::Told,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Self::Error>;

    /// Hears of the messages of the last pass that reached their addresses, before what the pass told is saved. Where one did
    /// not go out, nothing is heard here, and the next pass says them all again.
    fn posted(&mut self, _tells: &[&Tell]) {}

    /// What the last pass tried of its own, each with whether it failed though the pass went on; nothing for a duty
    /// that works or fails as a whole.
    fn tried(&self) -> &[Tried] {
        &[]
    }
}

/// Why a pass stopped, for a duty that adds no words of its own to what its sources say.
#[derive(Debug, thiserror::Error)]
pub enum PassError {
    /// The staff, a plan or the questions did not read, or a move was refused.
    #[error(transparent)]
    Refused(#[from] Refusal),
    /// GitHub did not answer.
    #[error(transparent)]
    GitHub(#[from] GitHubError),
    /// A message's move was not logged.
    #[error(transparent)]
    Notice(#[from] NoticeError),
    /// The store did not read.
    #[error(transparent)]
    Store(#[from] StoreError),
    /// The roster did not read.
    #[error(transparent)]
    Roster(#[from] RosterError),
    /// A log of the ledger did not read.
    #[error(transparent)]
    Log(#[from] LogError),
    /// A task did not read.
    #[error(transparent)]
    Task(#[from] LoadError),
    /// The messages did not read.
    #[error(transparent)]
    Messages(#[from] MailroomError),
    /// What the daemon keeps did not read or save.
    #[error(transparent)]
    State(#[from] StateError),
    /// The queue of runs did not read.
    #[error(transparent)]
    Runs(#[from] RunsError),
    /// A settings file did not read.
    #[error(transparent)]
    Settings(#[from] ConfigError),
}

/// A source that tells a duty of a change no file shows.
pub trait News: Send {
    /// Waits for the next change since the last wait.
    fn wait(&mut self) -> io::Result<()>;
}

#[cfg(target_os = "macos")]
impl News for Notifications {
    fn wait(&mut self) -> io::Result<()> {
        Notifications::wait(self)
    }
}

/// A message of a pass that is out: its address and text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Posted {
    address: String,
    text: String,
}

impl From<&Tell> for Posted {
    fn from(tell: &Tell) -> Posted {
        Posted {
            address: tell.address.clone(),
            text: tell.text.clone(),
        }
    }
}

/// A duty's record in the daemon's state: what it told, and the messages of a pass that failed after posting them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(bound(deserialize = "T: Deserialize<'de> + Default"))]
struct Kept<T> {
    /// A duty that kept nothing wrote `null`: once it keeps something, that reads as its default.
    #[serde(deserialize_with = "Kept::<T>::told_or_nothing")]
    told: T,
    #[serde(default)]
    posted: Vec<Posted>,
}

impl<T> Kept<T> {
    fn told_or_nothing<'de, D: Deserializer<'de>>(from: D) -> Result<T, D::Error>
    where
        T: Deserialize<'de> + Default,
    {
        Ok(Option::deserialize(from)?.unwrap_or_default())
    }
}

/// A duty's record as a pass opened it: its file, none before a pass saved one, and the record the pass starts from.
struct Record<T> {
    file: StateFile<Option<Kept<T>>>,
    kept: Kept<T>,
}

impl<T: Serialize + PartialEq + Clone> Record<T> {
    /// Saves that `posted`, this pass's messages so far, and `earlier`, an unfinished pass's this one has not named
    /// yet, are out, beside what the pass started from.
    fn posted(
        &mut self,
        posted: &[Posted],
        earlier: &[Posted],
    ) -> Result<bool, StateError> {
        let kept = Kept {
            told: self.kept.told.clone(),
            posted: posted.iter().chain(earlier).cloned().collect(),
        };
        self.file.save(&Some(kept))
    }

    /// Saves `told`, the record once every message of the pass is out.
    fn save(mut self, told: T) -> Result<bool, StateError> {
        self.file.save(&Some(Kept {
            told,
            posted: Vec::new(),
        }))
    }
}

thread_local! {
    /// The duty whose turn this thread takes.
    static TURNING: Cell<Option<&'static str>> = const { Cell::new(None) };
}

/// The duty whose turn this thread takes; none between turns, and on a thread of anything else.
pub fn turning() -> Option<&'static str> {
    TURNING.get()
}

/// A turn, for as long as it goes on.
struct Turning;

impl Turning {
    fn of(duty: &'static str) -> Turning {
        TURNING.set(Some(duty));
        Turning
    }
}

impl Drop for Turning {
    fn drop(&mut self) {
        TURNING.set(None);
    }
}

/// What a duty can't do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Fails {
    /// The duty's name.
    pub duty: String,
    /// What the duty knows it by, [`Tried::key`] as text.
    pub key: String,
    /// What it is, as [`Tried::what`] names it.
    pub what: String,
    /// Since when.
    pub since: Timestamp,
}

impl fmt::Display for Fails {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}, {}", self.duty, self.what)
    }
}

/// Where the duties keep their records, one `<name>.json` each.
#[derive(Debug, Clone)]
pub struct Records {
    /// The folder of the duties' records.
    pub folder: PathBuf,
}

impl Records {
    /// The records of the daemon of store `id` in `home`'s state.
    pub fn of(home: &Home, id: &StoreId) -> Records {
        Records::in_state(&home.state_dir(id))
    }

    /// The records of the daemon whose state is `state`.
    pub fn in_state(state: &Path) -> Records {
        Records {
            folder: state.join(RECORDS),
        }
    }

    /// All that the duties can't do now, each since when.
    pub fn fails(&self) -> Result<Vec<Fails>, StateError> {
        let unread = |error| StateError::Read {
            path: self.folder.clone(),
            error,
        };
        let Some(files) = fs::read_dir(&self.folder).if_there().map_err(unread)? else {
            return Ok(Vec::new());
        };
        let mut fails = Vec::new();
        for file in files {
            let file = file.map_err(unread)?;
            let name = file.file_name();
            let duty = name.to_str().and_then(|name| name.strip_suffix(FAILING));
            let Some(duty) = duty else { continue };
            let failing = StateFile::<Failing>::open(file.path())?;
            fails.extend(failing.state().all().map(|thing| Fails {
                duty: duty.to_owned(),
                key: thing.key.to_owned(),
                what: thing.what.to_owned(),
                since: thing.since,
            }));
        }
        fails.sort_by(|a, b| (&a.duty, &a.key).cmp(&(&b.duty, &b.key)));
        Ok(fails)
    }

    /// What duty `D` keeps, as its last whole pass saved it, for a command that only reads it; its default before one.
    pub fn told<D: Duty>(&self) -> Result<D::Told, StateError> {
        let file = self.file::<D>()?;
        Ok(file
            .state()
            .as_ref()
            .map(|kept| kept.told.clone())
            .unwrap_or_default())
    }

    /// Duty `D`'s file.
    fn file<D: Duty>(&self) -> Result<StateFile<Option<Kept<D::Told>>>, StateError> {
        StateFile::open(self.folder.join(format!("{}.json", D::NAME)))
    }

    /// What duty `D` can't do, beside its record.
    fn failing<D: Duty>(&self) -> Result<StateFile<Failing>, StateError> {
        StateFile::open(self.folder.join(format!("{}{FAILING}", D::NAME)))
    }

    /// Duty `D`'s record as a pass starts from it: its own once a pass saved one, else the default.
    fn open<D: Duty>(&self) -> Result<Record<D::Told>, StateError> {
        fs::create_dir_all(&self.folder).map_err(|error| StateError::Save {
            path: self.folder.clone(),
            error,
        })?;
        let file = self.file::<D>()?;
        let kept = file.state().clone().unwrap_or_else(|| Kept {
            told: D::Told::default(),
            posted: Vec::new(),
        });
        Ok(Record { file, kept })
    }
}

/// What one turn of a duty came to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Passed {
    /// the owner's hold stands.
    Held,
    /// The pass ran and these messages went out at this turn, in order; its record is saved.
    Told(Vec<MessageId>),
    /// The company has hired nobody yet, or it is not known yet who works on what: the record stands, so a later turn says what
    /// there is to say.
    Unheard,
    /// The pass, a post, the roster or the record failed, as the daemon's log says; what it told stands as it was.
    Failed,
}

impl Passed {
    /// How long until the next turn of a duty whose next pass is `every` away: after a turn that failed or that nobody
    /// heard, [`CALM`] at the least and [`RETRY`] at the most.
    pub fn wait(&self, every: Duration) -> Duration {
        match self {
            Passed::Held => RECHECK,
            Passed::Told(_) => every,
            Passed::Unheard | Passed::Failed => every.clamp(CALM, RETRY),
        }
    }
}

/// Why a turn failed.
#[derive(Debug, thiserror::Error)]
enum TurnError {
    /// The roster holds the owner's hold.
    #[error("the roster did not read, so the hold is unknown: {0}")]
    Roster(#[from] RosterError),
    /// Its record did not read.
    #[error("the record did not read: {0}")]
    Record(#[source] StateError),
    /// The duty's own pass.
    #[error("the pass failed: {0}")]
    Pass(String),
    /// A message; the next pass tells the rest.
    #[error("a message did not go out: {0}")]
    Send(#[from] NoticeError),
    /// The next pass may tell a posted message again.
    #[error("a posted message did not save: {0}")]
    Posted(#[source] StateError),
    /// The next pass skips what went out.
    #[error("the record did not save: {0}")]
    Saved(#[source] StateError),
    /// The log says where.
    #[error("the turn panicked")]
    Panicked,
}

/// What each duty's turn reads and writes: the owner's hold in the store, the mailroom the messages go to, the records
/// and the clock.
pub struct Duties {
    /// The store, whose roster holds the owner's hold.
    pub store: Arc<ReadStore>,
    /// The mailroom the messages go to.
    pub sends: WatcherSends,
    /// The duties' records.
    pub records: Records,
    /// The time a pass runs at.
    pub clock: Arc<dyn Clock + Send + Sync>,
}

impl Duties {
    /// One turn of `duty`: a pass, unless the owner's hold stands. A panic anywhere in it is a failed turn, and the
    /// duty's thread goes on. A failed turn is logged; one that has failed for an hour is told to a team lead, and what
    /// the pass tried of its own to that thing's address.
    pub fn turn<D: Duty>(&self, duty: &mut D) -> Passed {
        let _turning = Turning::of(D::NAME);
        let before = Used::so_far();
        let passed = panic::catch_unwind(AssertUnwindSafe(|| self.pass(duty)))
            .unwrap_or(Err(TurnError::Panicked));
        let used = Used::so_far() - before;
        tracing::debug!(
            duty = D::NAME,
            programs = used.programs,
            files = used.files,
            bytes = used.bytes,
            looks = used.looks,
            tallies = used.tallies,
            "duties: what a turn asked of the system"
        );
        let whole = |failed| Tried {
            key: TryKey::TURN,
            what: format!("the daemon's duty `{}`", D::NAME),
            to: TEAM_LEAD.to_owned(),
            patience: PATIENCE,
            failed,
        };
        let (passed, tried) = match passed {
            Ok(passed @ (Passed::Held | Passed::Unheard)) => return passed,
            Ok(passed) => {
                let own = duty.tried().iter().cloned();
                (passed, own.chain([whole(None)]).collect())
            }
            Err(error) => {
                tracing::warn!(duty = D::NAME, %error, "duties: the turn of {} failed; what it told stands", D::NAME);
                (Passed::Failed, vec![whole(Some(error.to_string()))])
            }
        };
        if let Err(error) = self.tell_failing::<D>(&tried) {
            tracing::warn!(duty = D::NAME, %error, "duties: what fails is told at a later turn");
        }
        passed
    }

    /// Tells what of `tried` has failed for an hour, or works again after that was told. The record moves on for each
    /// address once its message is out; what one that can't be reached would hear goes to a team lead.
    fn tell_failing<D: Duty>(&self, tried: &[Tried]) -> Result<(), TurnError> {
        let mut file = self.records.failing::<D>().map_err(TurnError::Record)?;
        let mut failing = file.state().clone();
        let addresses: BTreeSet<&str> = tried.iter().map(|one| &*one.to).collect();
        for address in addresses {
            let mut after = failing.clone();
            if let Some(tell) = after.after(address, tried, self.clock.now())
                && let Err(error) = tell
                    .log::<D>(&self.sends, &tell.address, &tell.text)
                    .or_else(|error| self.tell_lead::<D>(&tell, error))
            {
                tracing::warn!(duty = D::NAME, address, %error, "duties: what fails is told there at a later turn");
                continue;
            }
            failing = after;
            file.save(&failing).map_err(TurnError::Saved)?;
        }
        Ok(())
    }

    /// Sends `tell` to a team lead, as `error` kept it from its address; refused with `error` where that is a team lead's.
    fn tell_lead<D: Duty>(
        &self,
        tell: &Tell,
        error: NoticeError,
    ) -> Result<MessageId, NoticeError> {
        if tell.address == TEAM_LEAD {
            return Err(error);
        }
        tracing::warn!(duty = D::NAME, address = %tell.address, %error, "duties: a team lead hears it instead");
        let text = format!(
            "**{} can't be reached: {error}.** For them:\n\n{}",
            tell.address, tell.text
        );
        tell.log::<D>(&self.sends, TEAM_LEAD, &text)
    }

    fn pass<D: Duty>(&self, duty: &mut D) -> Result<Passed, TurnError> {
        let now = self.clock.now();
        if self.store.roster()?.full_hold().is_some() {
            return Ok(Passed::Held);
        }
        if D::WAITS && self.sends.waits_for_runners()? {
            return Ok(Passed::Unheard);
        }
        let mut record = self.records.open::<D>().map_err(TurnError::Record)?;
        let mut told = record.kept.told.clone();
        let tells = duty
            .pass(&mut told, now)
            .map_err(|error| TurnError::Pass(error.to_string()))?;
        if !tells.is_empty() && self.sends.nobody()? {
            return Ok(Passed::Unheard);
        }
        let mut earlier = record.kept.posted.clone();
        let mut posted = Vec::with_capacity(tells.len());
        let mut sent = Vec::with_capacity(tells.len());
        let mut reached = Vec::with_capacity(tells.len());
        for tell in &tells {
            let out = Posted::from(tell);
            if let Some(at) = earlier.iter().position(|before| *before == out) {
                earlier.remove(at);
                posted.push(out);
                reached.push(tell);
                continue;
            }
            match tell.log::<D>(&self.sends, &tell.address, &tell.text) {
                Err(NoticeError::Unplaced) => return Ok(Passed::Unheard),
                // One address that nobody has holds up no other's message.
                Err(error) => sent.push(self.tell_lead::<D>(tell, error)?),
                Ok(id) => {
                    sent.push(id);
                    reached.push(tell);
                }
            }
            posted.push(out);
            record
                .posted(&posted, &earlier)
                .map_err(TurnError::Posted)?;
        }
        duty.posted(&reached);
        record.save(told).map_err(TurnError::Saved)?;
        Ok(Passed::Told(sent))
    }
}

/// The duties' threads, each taking one duty's turns until stopped. Dropped, it stops each at its next wait.
#[derive(Default)]
pub struct Running {
    bells: Vec<Sender<Input>>,
    threads: Vec<JoinHandle<()>>,
    /// Whether they were told to stop: what told them of news ends with them, and that is no fault.
    stopped: Arc<AtomicBool>,
}

impl Running {
    /// Tells each duty's thread to stop at its next wait.
    fn ring(&self) {
        self.stopped.store(true, Ordering::Release);
        for bell in &self.bells {
            if bell.send(STOP).is_err() {
                tracing::debug!("duties: a duty's thread had ended");
            }
        }
    }

    /// Starts `duty`'s thread over `duties`: its first turn at once, each next one as the last turn's [`Passed::wait`]
    /// says of the duty's next pass from the time the turn ended, at a change of what it follows, or at its news. A
    /// path that is not followed and news that is not heard are logged, and the duty keeps to its pace.
    pub fn start<D: Duty>(
        &mut self,
        duties: &Arc<Duties>,
        mut duty: D,
    ) -> io::Result<()> {
        let duties = Arc::clone(duties);
        let (ear, heard) = self.ear();
        let kernel = ear.hears(&duty)?;
        tracing::debug!(duty = D::NAME, "duties: one starts");
        let thread = thread::Builder::new()
            .name(format!("co duty {}", D::NAME))
            .spawn(move || {
                loop {
                    let passed = Part::here().does(|| duties.turn(&mut duty));
                    let wait = passed.wait(duty.every(duties.clock.now()));
                    if heard.stopped_within(wait, D::REST) {
                        break;
                    }
                }
                drop(kernel);
            })?;
        self.threads.push(thread);
        Ok(())
    }

    /// Starts the thread of the duty that `make` makes of `part` as it stands. A change of `part` has the duty made anew
    /// once its turn has ended, and its next turn begin; where `make` makes none, the duty rests until the next change.
    pub fn start_live<T, D>(
        &mut self,
        duties: &Arc<Duties>,
        part: &Live<T>,
        make: impl Fn(&T) -> Option<D> + Send + 'static,
    ) -> io::Result<()>
    where
        T: Send + Sync + 'static,
        D: Duty,
    {
        let duties = Arc::clone(duties);
        let (ear, heard) = self.ear();
        let bell = ear.bell.clone();
        part.on_change(move || {
            if bell.send(Input::News).is_err() {
                tracing::debug!("duties: the thread of {} had ended", D::NAME);
            }
        });
        let part = part.clone();
        let mut of = part.now();
        let mut made = Made::of(make(&of), &ear);
        let thread = thread::Builder::new()
            .name(format!("co duty {}", D::NAME))
            .spawn(move || {
                loop {
                    let now = part.now();
                    if !Arc::ptr_eq(&of, &now) {
                        made = Made::of(make(&now), &ear);
                        of = now;
                    }
                    let wait = match &mut made.duty {
                        Some(duty) => {
                            let passed = Part::here().does(|| duties.turn(duty));
                            passed.wait(duty.every(duties.clock.now()))
                        }
                        None => D::EVERY,
                    };
                    if heard.stopped_within(wait, D::REST) {
                        break;
                    }
                }
            })?;
        self.threads.push(thread);
        Ok(())
    }

    /// What a duty's thread waits on, and what rings it. The duties' stop rings it too.
    fn ear(&mut self) -> (Ear, Receiver<Input>) {
        let (bell, heard) = mpsc::channel();
        self.bells.push(bell.clone());
        let stopped = Arc::clone(&self.stopped);
        (Ear { bell, stopped }, heard)
    }

    /// Stops each duty at its next wait, and waits for its thread to end.
    #[cfg(feature = "test-helpers")]
    pub fn stop(mut self) {
        self.ring();
        for thread in self.threads.drain(..) {
            if thread.join().is_err() {
                tracing::error!("duties: a duty's thread panicked outside its turns");
            }
        }
    }
}

/// A duty made of its settings, with what follows its paths until the next one is made.
struct Made<D> {
    duty: Option<D>,
    _kernel: Option<Kernel>,
}

impl<D: Duty> Made<D> {
    /// `duty`, whose changes and news ring `ear`; without them it keeps to its pace.
    fn of(duty: Option<D>, ear: &Ear) -> Made<D> {
        if duty.is_some() {
            tracing::debug!(duty = D::NAME, "duties: one starts");
        }
        let kernel = duty.as_ref().and_then(|duty| {
            ear.hears(duty)
                .inspect_err(|error| {
                    tracing::warn!(duty = D::NAME, %error, "duties: nothing brings {} a pass before its time", D::NAME)
                })
                .ok()?
        });
        Made {
            duty,
            _kernel: kernel,
        }
    }
}

/// What rings a duty's thread.
struct Ear {
    bell: Sender<Input>,
    /// [`Running::stopped`].
    stopped: Arc<AtomicBool>,
}

impl Ear {
    /// Hears of the changes of what `duty` follows, for as long as the answer is kept, and of its news. A path that is
    /// not followed and news that is not heard are logged.
    fn hears<D: Duty>(&self, duty: &D) -> io::Result<Option<Kernel>> {
        let paths = duty.follows();
        let kernel = if paths.is_empty() {
            None
        } else {
            Some(Kernel::start(self.bell.clone())?)
        };
        for path in &paths {
            if let Some(Err(error)) = kernel.as_ref().map(|kernel| kernel.follow(path)) {
                tracing::warn!(duty = D::NAME, %error, "duties: no change there brings {} a pass", D::NAME);
            }
        }
        match duty.news() {
            Ok(Some(news)) => self.hear(news, D::NAME)?,
            Ok(None) => {}
            Err(error) => {
                tracing::warn!(duty = D::NAME, %error, "duties: no news there brings {} a pass", D::NAME)
            }
        }
        Ok(kernel)
    }

    /// Rings the bell at each of `news`, on a thread of its own, which ends at the first news after the duty stopped, or
    /// with the news: a warning unless the duties were told to stop.
    fn hear(&self, mut news: Box<dyn News>, duty: &'static str) -> io::Result<()> {
        let bell = self.bell.clone();
        let stopped = Arc::clone(&self.stopped);
        let hearing = move || {
            loop {
                if let Err(error) = Part::here().does(|| news.wait()) {
                    if !stopped.load(Ordering::Acquire) {
                        tracing::warn!(duty, %error, "duties: the news of {duty} is heard no more");
                    }
                    break;
                }
                if bell.send(Input::News).is_err() {
                    break;
                }
            }
        };
        thread::Builder::new()
            .name(format!("co news {duty}"))
            .spawn(hearing)
            .map(drop)
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.ring();
    }
}

/// What a duty's thread waits on between turns.
trait Waits {
    /// Waits `wait`, or less once a followed path changes or its news comes, though not less than `rest`; whether the
    /// duties stopped, which ends either wait.
    fn stopped_within(&self, wait: Duration, rest: Duration) -> bool;
}

impl Waits for Receiver<Input> {
    fn stopped_within(&self, wait: Duration, rest: Duration) -> bool {
        let rested = Instant::now() + rest;
        let mut left = wait;
        // One pass answers every change heard by the end of the rest.
        loop {
            match self.recv_timeout(left) {
                Ok(input) if input == STOP => return true,
                Ok(_) => left = rested.saturating_duration_since(Instant::now()),
                Err(RecvTimeoutError::Timeout) => return false,
                Err(RecvTimeoutError::Disconnected) => return true,
            }
        }
    }
}
