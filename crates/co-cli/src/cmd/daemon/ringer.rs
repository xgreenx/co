//! The daemon's ringer: it rings the live members and wakes the others, headless, for what the daemon's mailroom holds.

use std::{
    convert::Infallible,
    fmt::Display,
    fs,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
        mpsc::{
            self,
            Receiver,
            RecvTimeoutError,
            Sender,
        },
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Build,
    Clock,
    Home,
    MANAGER,
    Refusal,
    SystemClock,
    Wakes,
    Whole as _,
    company::WAKE_MODEL,
    daemon::StoreId,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        record::Wake,
        room::Room,
    },
    msg::{
        due::Dues,
        notices::{
            WakeNotices,
            WatcherSends,
        },
    },
};
use co_session::summon::WAKE_LIMIT;
use co_staff::{
    doorbell::Doorbell,
    wake::Resume,
};
use co_store::{
    publish::Logs,
    settings::Settings,
    store::ReadStore,
};
use co_sys::FileLock;
use co_watch::{
    conversations::Conversations,
    ring::{
        Ports,
        Ringer,
    },
    ringing::{
        Ringing,
        Rings,
    },
};

use super::{
    CLAUDE_SETTINGS,
    Daemon,
};
use crate::{
    cmd::msg::ring::{
        Company,
        Machine,
    },
    wake::Resumer,
};

/// The file whose lock one ringer of a home holds: a second one would take the first one's wakes for an earlier ringer's.
const LOCK: &str = "ring.lock";
/// How soon an opening that failed is tried again. A lock that another process lets go tells nobody.
const AGAIN: Duration = Duration::from_secs(2);
/// How long none opens before the managers hear of it: the ringer of a daemon that an update ends lets go sooner.
const TOLD_AFTER: Duration = Duration::from_secs(60);

/// The ringer of a daemon that rings: opened before it serves anybody, else as soon as nothing stands against it.
pub struct OwnRinger {
    opens: Opens,
    first: Result<Opened, Refusal>,
    /// The one that runs, for others.
    live: LiveRinger,
}

/// What a ringer is opened from.
struct Opens {
    home: Home,
    id: StoreId,
    build: Build,
    settings: Settings,
    store: Arc<ReadStore>,
    staff: Arc<KeptStaff>,
    /// The settings file that the sessions it starts are given.
    given: PathBuf,
    dues: Arc<Dues>,
    notices: Arc<WakeNotices>,
    sends: WatcherSends,
}

/// An open ringer, and the lock that no other one has meanwhile.
struct Opened {
    ringer: Arc<Ringer>,
    lock: FileLock,
}

/// The ringer that runs now, if one does.
#[derive(Clone, Default)]
pub struct LiveRinger(Arc<Mutex<Option<Arc<Ringer>>>>);

impl LiveRinger {
    /// Whether a wake of `member` may be claimed or run: while no ringer is open here, one that ends may.
    pub fn may_wake(&self, member: &str) -> bool {
        let live = self.0.lock().whole().clone();
        live.is_none_or(|ringer| ringer.wakes(member))
    }

    fn is(&self, ringer: &Arc<Ringer>) {
        *self.0.lock().whole() = Some(Arc::clone(ringer));
    }
}

/// The ringer's thread. Dropped, it rings nobody any more.
pub struct Running {
    /// Its end is the word.
    _runs: Sender<Infallible>,
}

impl OwnRinger {
    /// The ringer over what is due by `dues`, whose notices go into the same mailroom; none for a daemon that rings nobody.
    /// Where it opens at once, each wake is asked to end by now that a hold covers which came while no ringer ran.
    pub fn of(daemon: &Daemon, staff: &Arc<KeptStaff>, dues: Dues) -> Option<OwnRinger> {
        if !daemon.rings {
            return None;
        }
        let opens = Opens {
            home: daemon.home.clone(),
            id: daemon.id.clone(),
            build: daemon.build.clone(),
            settings: daemon.settings.clone(),
            store: Arc::clone(daemon.store.reading()),
            staff: Arc::clone(staff),
            given: daemon.main.join(CLAUDE_SETTINGS),
            notices: Arc::new(daemon.wake_notices(&dues.room, staff, &dues.clock)),
            sends: daemon.sends(&dues.room, staff, Arc::new(SystemClock)),
            dues: Arc::new(dues),
        };
        let (first, live) = (opens.open(), LiveRinger::default());
        if let Ok(opened) = &first {
            live.is(&opened.ringer);
        }
        Some(OwnRinger { opens, first, live })
    }

    /// The one that runs, for whoever asks whom it wakes.
    pub fn live(&self) -> LiveRinger {
        self.live.clone()
    }

    /// Rings and wakes from now on, on threads of its own.
    pub fn runs(self) -> Result<Running, Refusal> {
        let (runs, ends) = mpsc::channel();
        let thread = thread::Builder::new().name("co ringer".to_owned());
        thread.spawn(move || self.keeps(&ends)).map_err(|error| {
            Refusal::new(format!("co daemon: the ringer's thread: {error}"))
        })?;
        Ok(Running { _runs: runs })
    }

    /// Opens one until it runs, and lets it run until `ends` does.
    fn keeps(self, ends: &Receiver<Infallible>) {
        let OwnRinger { opens, first, live } = self;
        let began = Instant::now();
        let mut said: Option<Refusal> = None;
        let mut told = false;
        let mut opened = first;
        loop {
            let error = match opened.and_then(|opened| opens.rings(opened, &live)) {
                Ok(rings) => {
                    // Nothing is ever sent: it ends as the other side is dropped.
                    let _ended = ends.recv();
                    return drop(rings);
                }
                Err(error) => error,
            };
            if said.as_ref().map(ToString::to_string) != Some(error.to_string()) {
                tracing::error!(%error, "co daemon: no member is rung or woken until the ringer opens; it is tried again");
            }
            if !told && began.elapsed() >= TOLD_AFTER {
                told = opens.tells(&error);
            }
            said = Some(error);
            if ends.recv_timeout(AGAIN) != Err(RecvTimeoutError::Timeout) {
                return;
            }
            opened = opens.open();
        }
    }
}

impl Opens {
    /// Opens the ringer under its lock, and asks each wake to end that a hold covers.
    fn open(&self) -> Result<Opened, Refusal> {
        let Opens {
            home,
            id,
            build,
            store,
            staff,
            dues,
            ..
        } = self;
        let lock = self.lock()?;
        let clock = Arc::clone(&dues.clock);
        let resume = Resume {
            co: home.co().display().to_string(),
            model: WAKE_MODEL.to_string(),
            folder: Wakes::of(home).0,
            home: home.clone(),
            build: build.clone(),
            settings: Some(self.given.clone()),
            env: std::env::vars_os().collect(),
            deadline: WAKE_LIMIT.unsigned_abs(),
        };
        let company = Company {
            store: Arc::clone(store),
            kept: Arc::clone(staff),
            settings: self.settings.clone(),
            conversations: Conversations::of(home, id, build).map_err(Refusal::of)?,
        };
        let ports = Ports {
            staff: Arc::new(company),
            processes: Arc::new(Machine::of(
                home.clone(),
                Arc::clone(staff),
                Arc::clone(&clock),
            )),
            waker: Arc::new(Resumer::new(resume, Arc::clone(store))),
            doorbell: Arc::new(Doorbell::of(home)),
            clock,
            notices: Arc::clone(&self.notices) as _,
        };
        let ringer = Ringer::open(home, ports).map_err(Refusal::of)?;
        if let Err(error) = ringer.begin() {
            tracing::error!(%error, wakes = "left", "co daemon: the wakes that a hold covers end at the ringer's first turn");
        }
        Ok(Opened {
            ringer: Arc::new(ringer),
            lock,
        })
    }

    /// The ring lock of the home; refused while another ringer holds it.
    fn lock(&self) -> Result<FileLock, Refusal> {
        let path = self.home.watcher().join(LOCK);
        let refused = |e: &dyn Display| Refusal::new(format!("{}: {e}", path.display()));
        fs::create_dir_all(self.home.watcher()).map_err(|e| refused(&e))?;
        let lock = FileLock::try_open(&path).map_err(|e| refused(&e))?;
        lock.ok_or_else(|| refused(&"another ringer holds it"))
    }

    /// Lets `opened` ring, whose lock its loop holds until its last turn is over.
    fn rings(&self, opened: Opened, live: &LiveRinger) -> Result<Rings, Refusal> {
        let Opened { ringer, lock } = opened;
        let clock = Arc::clone(&self.dues.clock);
        let ringing =
            Ringing::start(Arc::clone(&ringer), Arc::clone(&self.dues) as _, clock);
        let rings = ringing.and_then(|ringing| ringing.runs(lock));
        let rings = rings.map_err(|error| {
            Refusal::new(format!("the ringer's threads did not start: {error}"))
        })?;
        live.is(&ringer);
        tracing::info!(settings = %self.given.display(), "co daemon: it rings the members");
        Ok(rings)
    }

    /// Tells the managers that nobody is rung, for the reason `error`; whether they were told.
    fn tells(&self, error: &Refusal) -> bool {
        let text = format!(
            "**No member is rung or woken since the daemon started:** {error}. It tries again every {} s and rings as soon as that \
             is over. Until then a member reads its messages at its next turn alone.",
            AGAIN.as_secs()
        );
        let sent = self.sends.send(MANAGER, &text, true, Wake::Now);
        sent.inspect_err(|error| {
            tracing::warn!(%error, "co daemon: the managers do not know that nobody is rung");
        })
        .is_ok()
    }
}

impl Daemon {
    /// The notices of its ringer and its publisher in `room`.
    pub(crate) fn wake_notices(
        &self,
        room: &Arc<Room>,
        staff: &Arc<KeptStaff>,
        clock: &Arc<dyn Clock + Send + Sync>,
    ) -> WakeNotices {
        WakeNotices {
            room: Arc::clone(room),
            staff: Arc::clone(staff) as _,
            clock: Arc::clone(clock),
            store: Arc::clone(self.store.reading()),
            publish_logs: Logs::of(&self.home, &self.id),
            told: Arc::default(),
        }
    }
}
