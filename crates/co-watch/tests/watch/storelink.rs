//! The store link duty: what it tells when git loses the store's work tree, and the change that brings its pass.

use std::{
    fs,
    path::PathBuf,
    sync::{
        Arc,
        mpsc::{
            self,
            Sender,
        },
    },
    time::Duration,
};

use co_core::{
    MANAGER,
    TEAM_LEAD,
};
use co_fixtures::store::{
    Clones,
    git,
};
use co_messages::messages::record::Wake;
use co_store::store::{
    Store,
    StoreError,
    Writers,
};
use co_watch::{
    duty::{
        Duty,
        Running,
        Tell,
    },
    storelink::{
        StoreLink,
        StoreLinkTold,
    },
};
use jiff::Timestamp;

use crate::duties::Desk;

/// How long a test waits for a pass a change brings: far below the duty's own pace.
const BOUND: Duration = Duration::from_secs(60);

/// A clone whose store has one write, and git's entry of the store's work tree.
struct Linked {
    main: PathBuf,
    store: Arc<Store>,
    entry: PathBuf,
    _clones: Clones,
}

impl Linked {
    fn open() -> Linked {
        let clones = Clones::open();
        let main = clones.clone("main");
        let store = Arc::new(clones.store(&main, Writers::Any));
        store
            .log("reminders", "reminder", |_| {
                Ok::<_, StoreError>(vec!["1".to_owned()])
            })
            .expect("the write");
        let entry = git(&main.join(".tasks"), &["rev-parse", "--absolute-git-dir"]);
        Linked {
            entry: PathBuf::from(entry.trim()),
            main,
            store,
            _clones: clones,
        }
    }

    fn duty(&self) -> StoreLink {
        StoreLink {
            store: Arc::clone(self.store.reading()),
        }
    }

    /// Where the entry stands while it is gone.
    fn aside(&self) -> PathBuf {
        self.main.join("entry-aside")
    }

    /// Whom `tells` go to, each a notice that wakes and names the lost entry's file.
    fn told(&self, tells: &[Tell]) -> Vec<String> {
        let head = self.entry.join("HEAD").display().to_string();
        tells
            .iter()
            .map(|tell| {
                assert!(tell.notice && tell.wake == Wake::Now, "{tell:?}");
                assert!(
                    tell.text.contains(&head) && tell.text.contains("A lost link"),
                    "{tell:?}"
                );
                tell.address.clone()
            })
            .collect()
    }
}

/// Break: leave `told.gone` as it was at a loss, and the next pass tells it again; or at a link that is back, and the
/// second loss is told to nobody.
#[test]
fn a_lost_link_is_told_once_and_the_next_loss_again() {
    let linked = Linked::open();
    let (mut duty, mut kept) = (linked.duty(), StoreLinkTold::default());
    let mut pass = || duty.pass(&mut kept, Timestamp::UNIX_EPOCH).expect("a pass");
    assert_eq!(pass(), []);
    for _ in 0..2 {
        fs::rename(&linked.entry, linked.aside()).expect("the entry goes");
        assert_eq!(linked.told(&pass()), [MANAGER, TEAM_LEAD]);
        assert_eq!(pass(), []);
        fs::rename(linked.aside(), &linked.entry).expect("the entry is back");
        assert_eq!(pass(), []);
    }
}

/// A store that had a repository of its own lost with it what nobody published, so the way to mend a link is no help.
/// Break: say of it what is said of a lost link.
#[test]
fn a_lost_repository_is_told_with_the_way_back_of_its_own() {
    let linked = Linked::open();
    linked.store.own_repository().expect("the move");
    let (mut duty, mut kept) = (linked.duty(), StoreLinkTold::default());
    let mut pass = || duty.pass(&mut kept, Timestamp::UNIX_EPOCH).expect("a pass");
    assert_eq!(pass(), []);
    let own = linked.main.join(".tasks/.git");
    fs::rename(&own, linked.aside()).expect("the repository goes");

    let tells = pass();

    assert_eq!(tells.len(), 2);
    for tell in tells {
        assert!(tell.text.contains("never delete it"), "{}", tell.text);
        assert!(tell.text.contains("refs/co/tasks-moved"), "{}", tell.text);
        assert!(
            !tell.text.contains("Nothing committed is lost"),
            "{}",
            tell.text
        );
    }
    fs::rename(linked.aside(), &own).expect("the repository is back");
    assert_eq!(pass(), []);
}

/// The duty, with each of its passes said on a channel.
struct Said {
    duty: StoreLink,
    passes: Sender<usize>,
}

impl Duty for Said {
    const NAME: &'static str = StoreLink::NAME;
    const EVERY: Duration = StoreLink::EVERY;

    type Told = StoreLinkTold;
    type Error = StoreError;

    fn follows(&self) -> Vec<PathBuf> {
        self.duty.follows()
    }

    fn pass(
        &mut self,
        told: &mut StoreLinkTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, StoreError> {
        let tells = self.duty.pass(told, now)?;
        self.passes.send(tells.len()).expect("the test listens");
        Ok(tells)
    }
}

/// Break: `follows` naming no folder, and no pass comes before the duty's own pace.
#[test]
fn the_entry_going_brings_the_pass_that_tells_it() {
    let linked = Linked::open();
    let desk = Desk::new();
    let (passes, passed) = mpsc::channel();
    let mut running = Running::default();
    let duty = Said {
        duty: linked.duty(),
        passes,
    };
    running
        .start(&desk.duties, duty)
        .expect("the duty's thread");
    assert_eq!(passed.recv_timeout(BOUND), Ok(0));
    fs::rename(&linked.entry, linked.aside()).expect("the entry goes");
    while passed.recv_timeout(BOUND).expect("a pass at the change") == 0 {}
    running.stop();
}
