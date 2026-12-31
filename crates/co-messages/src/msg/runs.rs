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
use co_store::{
    action::{
        Action,
        Endings,
        NamedAction,
    },
    settings::Settings,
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
        left_open::Owed,
        mailroom::{
            Mailroom,
            Runners,
        },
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
    /// What whoever takes a seat that nobody has would do, in each role that fills it; none while the seats were not looked at
    /// yet.
    fn open(&self) -> Option<Vec<Action>>;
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
    /// Whose chats change their conversation.
    pub settings: Settings,
    /// Held from a reading until the mailroom has it, so that of two the later one stays.
    pub turn: Arc<Mutex<()>>,
}

impl Runs {
    /// Opens `mailroom` into the room, which already knows then who runs what as far as that can be read: no answer comes
    /// before.
    pub fn open(&self, mut mailroom: Mailroom) {
        // No turn is taken: who has it may wait for the mailroom to open.
        match self.read() {
            Ok((runners, staff)) => drop(mailroom.run(runners, staff)),
            Err(error) => {
                tracing::warn!(%error, "co daemon: the mailroom opens before it is known who runs which action")
            }
        }
        self.room.open(mailroom);
    }

    /// Reads it once and tells the mailroom; whether all of it is known, the seats too.
    pub fn tell(&self) -> Result<bool, Refusal> {
        let _turn = self.turn.lock().whole();
        let (runners, staff) = self.read()?;
        let whole = staff.is_some();
        self.room.run(runners, staff);
        Ok(whole)
    }

    /// Who runs what, with how far the staff log was read for it; without that while the seats are not known yet.
    fn read(&self) -> Result<(Runners, Option<LogEnd>), Refusal> {
        let file = self.staff.root().join("staff").join("events.jsonl");
        // Looked at before it is read: a line written meanwhile counts as unread.
        let end = fs::metadata(&file)
            .if_there()
            .map_err(|error| Refusal::new(format!("{}: {error}", file.display())))?
            .map_or(0, |log| log.len());
        let seats = self.seats.open();
        let runners = self.staff.runs(seats.as_deref(), &self.settings.now())?;
        Ok((runners, seats.map(|_| LogEnd { file, end })))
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
