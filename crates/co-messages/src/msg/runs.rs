//! Who runs which action, as the daemon tells its mailroom: read from the staff log, the tasks and the reviews' seats at
//! its start and each time one of them changes. And the route that tells what waits at an action.

use std::{
    fs,
    sync::{
        Arc,
        Mutex,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    IfThere as _,
    Refusal,
    Whole as _,
    daemon::Route,
};
use co_store::action::{
    Endings,
    NamedAction,
};

use crate::{
    answer::{
        Answer,
        Asking,
    },
    members::{
        KeptStaff,
        Sits,
        Staff as _,
    },
    messages::{
        left_open::Owed,
        room::{
            Part,
            Room,
        },
    },
    msg::decisions::LogEnd,
};

/// How soon it looks again after a reading that failed, or that the seats were missing from.
const RETRY: Duration = Duration::from_secs(10);
/// The longest it sleeps while nothing changes.
const IDLE: Duration = Duration::from_secs(60 * 60);

/// The seats of the reviews.
pub trait Sitting: Send + Sync {
    /// The seats that no verdict fills, taken or open; none while they were not looked at yet.
    fn sits(&self) -> Option<Vec<Sits>>;
}

/// What tells the mailroom who runs which action.
#[derive(Clone)]
pub struct Runs {
    /// The mailroom.
    pub room: Arc<Room>,
    /// The staff log and the tasks.
    pub staff: Arc<KeptStaff>,
    /// The reviews' seats.
    pub seats: Arc<dyn Sitting>,
    /// Held from a reading until the mailroom has it, so that of two the later one stays.
    pub turn: Arc<Mutex<()>>,
}

impl Runs {
    /// Reads it once and tells the mailroom; whether all of it is known, the seats too.
    pub fn tell(&self) -> Result<bool, Refusal> {
        let _turn = self.turn.lock().whole();
        let file = self.staff.root().join("staff").join("events.jsonl");
        // Looked at before it is read: a line written meanwhile counts as unread.
        let end = fs::metadata(&file)
            .if_there()
            .map_err(|error| Refusal::new(format!("{}: {error}", file.display())))?
            .map_or(0, |log| log.len());
        let seats = self.seats.sits();
        let whole = seats.is_some();
        let runners = self.staff.runs(seats.as_deref())?;
        self.room
            .run(runners, whole.then_some(LogEnd { file, end }));
        Ok(whole)
    }

    /// Tells it now and at each change from then on.
    pub fn follow(&self) {
        let moves = || [Part::Store, Part::Seats].map(|part| self.room.moves(part));
        loop {
            let seen = moves();
            let sleeps = match self.tell() {
                Ok(true) => IDLE,
                Ok(false) => RETRY,
                Err(error) => {
                    tracing::warn!(%error, "co daemon: who runs which action did not read, so mail stays with who had it");
                    RETRY
                }
            };
            self.room
                .wait(Instant::now() + sleeps, |_| (moves() != seen).then_some(()));
        }
    }
}

/// `msg.owed_at`: the asks at an action that somebody read there and nobody answered.
pub struct OwedAtRoute;

impl Route for OwedAtRoute {
    const NAME: &'static str = "msg.owed_at";
    type Ask = NamedAction;
    type Answer = Vec<Owed>;
    const WRITES: bool = false;
}

impl Answer<OwedAtRoute> for Runs {
    /// Only for a member whose chat runs it, as the store has it now: the take it is asked after may be a moment old.
    fn answer(&self, asking: &Asking, typed: NamedAction) -> Result<Vec<Owed>, Refusal> {
        self.tell()?;
        let Some(action) = self.staff.key(typed)? else {
            return Ok(Vec::new());
        };
        let names = Endings::of(self.staff.store()).names(&action);
        let names = names.map_err(Refusal::of)?;
        Ok(self.room.read(|mailroom| {
            let own = names.iter();
            let own = own.filter(|name| mailroom.is_run_by(name, asking.member.as_str()));
            own.flat_map(|name| mailroom.owed_at(name)).collect()
        }))
    }
}
