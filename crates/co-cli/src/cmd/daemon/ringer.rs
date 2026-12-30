//! The daemon's ringer: it rings the live members and wakes the others, headless, for what the daemon's mailroom holds.

use std::{
    fmt::Display,
    fs,
    sync::Arc,
};

use co_core::{
    Clock,
    Home,
    Refusal,
    Wakes,
    company::WAKE_MODEL,
};
use co_messages::{
    members::KeptStaff,
    messages::room::Room,
    msg::{
        due::Dues,
        notices::WakeNotices,
    },
};
use co_session::summon::WAKE_LIMIT;
use co_staff::{
    doorbell::Doorbell,
    wake::Resume,
};
use co_store::publish::Logs;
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

/// The ringer, from before the daemon serves until its loop runs.
pub struct OwnRinger {
    ringer: Arc<Ringer>,
    dues: Arc<Dues>,
    clock: Arc<dyn Clock + Send + Sync>,
    lock: FileLock,
}

impl OwnRinger {
    /// The ringer over what is due by `dues`, whose notices go into the same mailroom, for a daemon that rings. None, with the
    /// reason in the log, where its records do not read or another ringer of the home runs: the daemon serves without it.
    pub fn of(daemon: &Daemon, staff: &Arc<KeptStaff>, dues: Dues) -> Option<OwnRinger> {
        if !daemon.rings {
            return None;
        }
        OwnRinger::open(daemon, staff, dues)
            .inspect_err(|error| {
                tracing::error!(%error, "co daemon: no member is rung or woken until the next start");
            })
            .ok()
    }

    fn open(
        daemon: &Daemon,
        staff: &Arc<KeptStaff>,
        dues: Dues,
    ) -> Result<OwnRinger, Refusal> {
        let Daemon {
            home,
            store,
            id,
            build,
            main,
            settings,
            ..
        } = daemon;
        let refused = |e: &dyn Display| Refusal::new(format!("the ringer: {e}"));
        let lock = OwnRinger::lock(home)?;
        let clock = Arc::clone(&dues.clock);
        let resume = Resume {
            co: home.co().display().to_string(),
            model: WAKE_MODEL.to_string(),
            folder: Wakes::of(home).0,
            home: home.clone(),
            build: build.clone(),
            settings: Some(main.join(CLAUDE_SETTINGS)),
            env: std::env::vars_os().collect(),
            deadline: WAKE_LIMIT.unsigned_abs(),
        };
        let company = Company {
            store: Arc::clone(store.reading()),
            kept: Arc::clone(staff),
            settings: settings.clone(),
            conversations: Conversations::of(home, id, build).map_err(|e| refused(&e))?,
        };
        let ports = Ports {
            staff: Arc::new(company),
            processes: Arc::new(Machine::of(
                home.clone(),
                Arc::clone(staff),
                Arc::clone(&clock),
            )),
            waker: Arc::new(Resumer::new(resume, Arc::clone(store.reading()))),
            doorbell: Arc::new(Doorbell::of(home)),
            clock: Arc::clone(&clock),
            notices: Arc::new(daemon.wake_notices(&dues.room, staff, &clock)),
        };
        let ringer = Ringer::open(home, ports).map_err(|e| refused(&e))?;
        tracing::info!(
            settings = %main.join(CLAUDE_SETTINGS).display(),
            "co daemon: it rings the members"
        );
        Ok(OwnRinger {
            ringer: Arc::new(ringer),
            dues: Arc::new(dues),
            clock,
            lock,
        })
    }

    /// The ring lock of `home`; refused while another ringer holds it.
    fn lock(home: &Home) -> Result<FileLock, Refusal> {
        let path = home.watcher().join(LOCK);
        let refused = |e: &dyn Display| Refusal::new(format!("{}: {e}", path.display()));
        fs::create_dir_all(home.watcher()).map_err(|e| refused(&e))?;
        let lock = FileLock::try_open(&path).map_err(|e| refused(&e))?;
        lock.ok_or_else(|| refused(&"another ringer holds it"))
    }

    /// The ringer itself, for whoever asks whom it wakes.
    pub fn ringer(&self) -> Arc<Ringer> {
        Arc::clone(&self.ringer)
    }

    /// Asks each wake to end that a hold covers which came while no ringer ran. Called before the daemon serves anybody.
    pub fn begin(&self) {
        if let Err(error) = self.ringer.begin() {
            tracing::error!(%error, wakes = "left", "co daemon: the wakes that a hold covers end at the ringer's first turn");
        }
    }

    /// Rings and wakes from now on, on a thread of its own that holds the lock until its last turn is over.
    pub fn runs(self) -> Result<Rings, Refusal> {
        let ringing = Ringing::start(self.ringer, self.dues, self.clock);
        let rings = ringing.and_then(|ringing| ringing.runs(self.lock));
        rings.map_err(|error| {
            Refusal::new(format!("co daemon: the ringer's threads: {error}"))
        })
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
