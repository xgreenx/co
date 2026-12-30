//! What the owner's page never shows, as the company's store stands: the judge its routes ask, and the duty that tells
//! the manager of an entry the store holds nothing for.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt::Display,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
    },
    time::Duration,
};

use co_core::{
    Build,
    MANAGER,
    Refusal,
    TaskId,
    Whole as _,
};
use co_ledger::decisions::KeptLedger;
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
use co_shown::{
    PageList,
    PageScreen,
    Screens,
    Stored,
    Unnamed,
};
use co_store::{
    settings::{
        Settings,
        SettingsSet,
    },
    store::ReadStore,
    task::Tasks as _,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::duty::{
    Duty,
    Tell,
};

/// How long after a pass the next one looks, where no change of the list brings it sooner.
const EVERY: Duration = Duration::from_secs(300);

/// The judge over a company's `page.toml` and its store, both read at each ask; it is made anew only where what they
/// hold of the list changed.
pub struct StoreScreens {
    build: Build,
    settings: Settings,
    staff: Arc<KeptStaff>,
    store: Arc<ReadStore>,
    ledger: KeptLedger,
    /// Told of each judge that takes the place of one over the same list.
    room: Arc<Room>,
    kept: Mutex<Option<Kept>>,
}

/// A judge and what it was made from.
struct Kept {
    list: PageList,
    stored: BTreeMap<TaskId, Stored>,
    by: Arc<SettingsSet>,
    screen: Arc<PageScreen>,
}

impl StoreScreens {
    /// The judge over the list in `build` and `store`, whose tasks `staff` keeps; `room` counts a change of what the
    /// page never shows.
    pub fn of(
        build: Build,
        settings: Settings,
        staff: Arc<KeptStaff>,
        store: Arc<ReadStore>,
        room: Arc<Room>,
    ) -> StoreScreens {
        StoreScreens {
            build,
            settings,
            staff,
            ledger: KeptLedger::of(Arc::clone(&store)),
            store,
            room,
            kept: Mutex::default(),
        }
    }

    /// What the store holds of each task `list` names.
    fn stored(&self, list: &PageList) -> Result<BTreeMap<TaskId, Stored>, Refusal> {
        let listed: BTreeSet<&TaskId> =
            list.entries().iter().filter_map(Unnamed::task).collect();
        if listed.is_empty() {
            return Ok(BTreeMap::new());
        }
        let read = self.staff.read(|index, _| {
            // A log that does not read may link pull requests nobody would hide.
            if let Some(id) = listed
                .iter()
                .find(|id| index.broken().contains_key(id.as_str()))
            {
                return Err(StoreScreens::unread(format!(
                    "the log of {id} does not read"
                )));
            }
            let held = index.tasks().filter_map(|task| {
                let id = listed.iter().find(|id| id.as_str() == task.id)?;
                let held = Stored {
                    prs: task.requests().cloned().collect(),
                    ..Stored::default()
                };
                Some((TaskId::clone(id), held))
            });
            Ok(held.collect::<BTreeMap<TaskId, Stored>>())
        });
        let mut stored = read.map_err(StoreScreens::unread)??;
        for (id, held) in &mut stored {
            let plan = self.store.plan(id.as_str()).map_err(StoreScreens::unread)?;
            held.rows = plan.every().iter().map(|row| row.id().to_owned()).collect();
        }
        let decisions = list.entries().iter().filter_map(|entry| match entry {
            Unnamed::Decision { task, id } => Some((task, *id)),
            _ => None,
        });
        let decisions: Vec<_> = decisions.collect();
        if decisions.is_empty() {
            return Ok(stored);
        }
        let ledger = self.ledger.read().map_err(StoreScreens::unread)?.ledger;
        for (task, id) in decisions {
            let stands = ledger.recorded(id).is_some_and(|decision| {
                [decision.task.as_deref(), decision.reaches_only()]
                    .contains(&Some(task.as_str()))
            });
            if let Some(held) = stored.get_mut(task).filter(|_| stands) {
                held.decisions.insert(id);
            }
        }
        Ok(stored)
    }

    /// The refusal of whatever does not read. The error may quote an entry, so it goes to the daemon's log alone.
    fn unread(error: impl Display) -> Refusal {
        tracing::error!(%error, "what the page never shows is not known");
        Refusal::new(
            "what the page never shows is not known, so it gets no answer: the daemon's log says why",
        )
    }
}

impl Screens for StoreScreens {
    /// A judge made anew because the store changed what a listed entry holds counts in the room. One for another list
    /// does not: whatever follows the file counts that.
    /// Asked from inside `Room::read` or `Room::wait` it would wait on itself for good: ask it before or after.
    fn screen(&self) -> Result<Arc<PageScreen>, Refusal> {
        let mut kept = self.kept.lock().whole();
        let list = PageList::of(&self.build).map_err(StoreScreens::unread)?;
        let stored = self.stored(&list)?;
        let by = self.settings.now();
        let same = |kept: &&Kept| {
            kept.list == list && kept.stored == stored && Arc::ptr_eq(&kept.by, &by)
        };
        if let Some(kept) = kept.as_ref().filter(same) {
            return Ok(Arc::clone(&kept.screen));
        }
        let screen = list
            .screen(&stored, by.config.approvals.clone())
            .map_err(StoreScreens::unread)?;
        let screen = Arc::new(screen);
        let holds_other = kept.as_ref().is_some_and(|kept| kept.list == list);
        *kept = Some(Kept {
            list,
            by,
            stored,
            screen: Arc::clone(&screen),
        });
        drop(kept);
        if holds_other {
            self.room.moved(Part::Unnamed);
        }
        Ok(screen)
    }
}

/// The duty that tells the manager, once each, of the entries of `page.toml` the store holds nothing for; nothing while
/// there is no such file.
pub struct LostEntries {
    /// The judge, which knows them.
    pub screens: Arc<dyn Screens>,
    /// The `page.toml` it reads.
    pub list: PathBuf,
}

/// What the lost entries duty keeps between passes.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LostEntriesTold {
    /// The entries the last pass found nothing for.
    #[serde(default)]
    pub lost: BTreeSet<String>,
}

impl Duty for LostEntries {
    const NAME: &'static str = "lost-page-entries";
    const EVERY: Duration = EVERY;
    /// Its words go to leads and managers alone.
    const WAITS: bool = false;

    type Told = LostEntriesTold;
    type Error = Refusal;

    /// The list for an edit of it, and its folder for a list that comes later or is replaced.
    fn follows(&self) -> Vec<PathBuf> {
        let folder = self.list.parent().map(Path::to_owned);
        let paths = folder.into_iter().chain([self.list.clone()]);
        paths.filter(|path| path.exists()).collect()
    }

    fn pass(
        &mut self,
        told: &mut LostEntriesTold,
        _: Timestamp,
    ) -> Result<Vec<Tell>, Refusal> {
        if !self.list.exists() {
            told.lost.clear();
            return Ok(Vec::new());
        }
        let lost: BTreeSet<String> = self
            .screens
            .screen()?
            .missing()
            .iter()
            .map(Unnamed::to_string)
            .collect();
        let new: Vec<&str> = lost.difference(&told.lost).map(String::as_str).collect();
        let tells = match new.as_slice() {
            [] => Vec::new(),
            new => {
                let text = format!(
                    "**The page hides the whole task of each of these entries of page.toml, as the store holds nothing \
                     by its name: {}.** Name a row by the first word of its label, a decision with the task that \
                     records it, and a task by its id.",
                    new.join(", ")
                );
                vec![Tell::notice(MANAGER, text, Wake::Now)]
            }
        };
        told.lost = lost;
        Ok(tells)
    }
}
