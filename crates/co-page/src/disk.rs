//! `disk.look`: what could go from the machine's disk because it can be built or fetched again, as the last look
//! found it.

use std::io;
use std::panic::{self, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread;

use co_core::config::Build;
use co_core::daemon::{Route, Serves};
use co_core::{At, Clock, CommandRunner, Refusal};
use co_disk::{Disk, Kind, KindName, Look, Stay, Thing, Users, UsersError};
use co_messages::button::Mark;
use co_messages::messages::room::{Part, Room};
use serde::{Deserialize, Serialize};

/// `disk.look`: the last look at the machine's disk.
pub struct DiskRoute;

impl Route for DiskRoute {
    const NAME: &'static str = "disk.look";
    type Ask = AskDisk;
    type Answer = DiskStands;
    const WRITES: bool = false;
}

/// What is asked of the disk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AskDisk {
    /// Whether a new look begins. It takes minutes, and [`Part::Disk`] moves once it is ready.
    #[serde(default)]
    pub again: bool,
}

/// How the disk stood at the last look.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskStands {
    /// When it began; none before the first.
    pub looked_at: Option<At>,
    /// Whether a new one is on its way.
    pub looking: bool,
    /// Why the one after it came to nothing.
    pub failed: Option<String>,
    /// The disk's free bytes now.
    pub free: u64,
    /// What could go, by kind.
    pub kinds: Vec<ShownKind>,
    /// Whether Docker did not answer, so nobody knows what its containers use and everything stays.
    pub docker_off: bool,
}

/// The things of one kind, as the page shows them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShownKind {
    /// The kind.
    pub kind: KindName,
    /// Its name.
    pub name: String,
    /// Whether it stands chosen before the owner said anything.
    pub ticked: bool,
    /// The bytes that would go.
    pub bytes: u64,
    /// How many things would go.
    pub things: usize,
    /// The mark of this look's `goes`.
    pub mark: Mark,
    /// What would go, the largest first.
    pub goes: Vec<Thing>,
    /// What stays, and why.
    pub stays: Vec<Stay>,
}

impl ShownKind {
    fn of(looked_at: At, kind: Kind) -> Result<ShownKind, serde_json::Error> {
        let (name, ticked) = match kind.kind {
            KindName::Builds => ("Build folders", true),
            KindName::Caches => ("Downloaded packages", true),
        };
        Ok(ShownKind {
            kind: kind.kind,
            name: name.to_owned(),
            ticked,
            bytes: kind.bytes(),
            things: kind.goes.len(),
            mark: Mark::of(&(looked_at, kind.kind, &kind.goes))?,
            goes: kind.goes,
            stays: kind.stays,
        })
    }
}

/// What the last looks came to.
#[derive(Default)]
struct Looks {
    last: Option<Found>,
    looking: bool,
    failed: Option<String>,
}

/// What a look came to.
#[derive(Clone)]
struct Found {
    looked_at: At,
    kinds: Vec<ShownKind>,
    docker_off: bool,
}

/// What a look at the disk needs.
pub struct DiskLooker {
    /// The company's settings, read as origin's main holds them.
    pub build: Build,
    /// The account's home.
    pub home: PathBuf,
    /// What runs git, `lsof` and Docker.
    pub runner: Arc<dyn CommandRunner + Send + Sync>,
    /// The time.
    pub clock: Arc<dyn Clock + Send + Sync>,
    /// Who hears that a look is ready.
    pub room: Arc<Room>,
}

/// The `disk.look` route's handler.
pub struct DiskLooks(Arc<Kept>);

struct Kept {
    looker: DiskLooker,
    looks: Mutex<Looks>,
}

impl DiskLooks {
    /// The looks of `looker`, none taken yet.
    pub fn of(looker: DiskLooker) -> DiskLooks {
        DiskLooks(Arc::new(Kept {
            looker,
            looks: Mutex::default(),
        }))
    }

    /// Begins a look, unless one is on its way.
    fn begin(&self) -> Result<(), Refusal> {
        let mut looks = self.0.looks();
        if looks.looking {
            return Ok(());
        }
        let kept = Arc::clone(&self.0);
        thread::Builder::new()
            .name("co disk".to_owned())
            .spawn(move || kept.take())
            .map_err(|error| Refusal::new(format!("the look at the disk did not begin: {error}")))?;
        looks.looking = true;
        Ok(())
    }
}

impl Serves for DiskLooks {
    type Route = DiskRoute;
    type Error = Refusal;

    /// The last look at once, while a new one is on its way too.
    fn serve(&self, AskDisk { again }: AskDisk) -> Result<DiskStands, Refusal> {
        if again {
            self.begin()?;
        }
        let free = Disk::free(&self.0.looker.home)
            .map_err(|error| Refusal::new(format!("the disk's free space is not read: {error}")))?;
        let looks = self.0.looks();
        let last = looks.last.clone();
        Ok(DiskStands {
            looked_at: last.as_ref().map(|found| found.looked_at),
            looking: looks.looking,
            failed: looks.failed.clone(),
            free,
            docker_off: last.as_ref().is_some_and(|found| found.docker_off),
            kinds: last.map(|found| found.kinds).unwrap_or_default(),
        })
    }
}

impl Kept {
    /// The looks, those of a thread that panicked too: each field is set whole.
    fn looks(&self) -> MutexGuard<'_, Looks> {
        self.looks.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes a look, keeps what it came to, and tells the page.
    fn take(&self) {
        let found = panic::catch_unwind(AssertUnwindSafe(|| self.looker.look()))
            .unwrap_or_else(|_| Err(Refusal::new("the look panicked")));
        let mut looks = self.looks();
        looks.looking = false;
        looks.failed = None;
        match found {
            Ok(found) => looks.last = Some(found),
            Err(error) => {
                tracing::warn!(%error, "co disk: a look came to nothing");
                looks.failed = Some(error.to_string());
            }
        }
        drop(looks);
        self.looker.room.moved(Part::Disk);
    }
}

impl DiskLooker {
    fn look(&self) -> Result<Found, Refusal> {
        let rules = self.build.disk_on_main(&*self.runner)?;
        let disk = Disk {
            rules: &rules,
            home: &self.home,
            runner: &*self.runner,
        };
        let users = Users::now(&*self.runner);
        if let Err(error) = &users {
            tracing::warn!(%error, "co disk: nobody knows who uses what, so everything stays");
        }
        let Look { looked_at, kinds, .. } = disk
            .look(self.clock.now().into(), &users)
            .map_err(|error: io::Error| Refusal::new(format!("the disk is not read: {error}")))?;
        let kinds = kinds.into_iter().map(|kind| ShownKind::of(looked_at, kind));
        Ok(Found {
            looked_at,
            kinds: kinds
                .collect::<Result<_, _>>()
                .map_err(|error| Refusal::new(format!("the look has no mark: {error}")))?,
            docker_off: matches!(users, Err(UsersError::Docker(_))),
        })
    }
}
