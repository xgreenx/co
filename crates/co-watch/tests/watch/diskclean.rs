//! The disk clean-up duty: when it begins a run, and what the manager hears of it.

use std::{
    io,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    MANAGER,
    Refusal,
};
use co_disk::{
    CameTo,
    FreesItself,
    Gone,
    KindName,
    Ran,
};
use co_messages::messages::record::Wake;
use co_watch::{
    diskclean::{
        DiskClean,
        DiskCleanTold,
    },
    diskspace::Disk,
    duty::Duty as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

const GB: u64 = 1_000_000_000;

/// A disk with so many bytes free.
struct Free(u64);

impl Disk for Free {
    fn free(&self) -> io::Result<u64> {
        Ok(self.0)
    }
}

/// What frees the disk under 50 GB, whose runs come to what the test says.
struct Runs(Mutex<CameTo>);

impl FreesItself for Runs {
    fn below(&self) -> Result<Option<u64>, Refusal> {
        Ok(Some(50 * GB))
    }

    fn begin(&self) -> Result<Option<At>, Refusal> {
        Ok(Some(began()))
    }

    fn came_to(&self, asked: At) -> Result<CameTo, Refusal> {
        assert_eq!(asked, began());
        Ok(self.0.lock().expect("one at a time").clone())
    }
}

fn began() -> At {
    "2026-12-28T00:00:00+00:00".parse().expect("a moment")
}

/// The duty and what it told.
struct Watch {
    runs: Arc<Runs>,
    told: DiskCleanTold,
}

impl Watch {
    fn new() -> Watch {
        Watch {
            runs: Arc::new(Runs(Mutex::new(CameTo::GoesOn))),
            told: DiskCleanTold::default(),
        }
    }

    /// The texts of a pass so many minutes after the first run began, with `free` bytes free.
    fn pass(&mut self, minutes: i64, free: u64) -> Vec<String> {
        let mut duty = DiskClean {
            disk: Free(free),
            frees: self.runs.clone(),
        };
        let now = Timestamp::from(began()) + SignedDuration::from_mins(minutes);
        let tells = duty.pass(&mut self.told, now).expect("a pass");
        let texts = tells.into_iter().map(|tell| {
            assert!(tell.address == MANAGER && tell.notice && tell.wake == Wake::Ride);
            tell.text
        });
        texts.collect()
    }

    fn comes_to(&self, end: CameTo) {
        *self.runs.0.lock().expect("one at a time") = end;
    }
}

/// Breaks: begin at the mark itself, or a second run right after the first.
#[test]
fn a_run_begins_under_the_mark_and_once_an_hour() {
    let mut watch = Watch::new();
    watch.pass(0, 50 * GB);
    assert_eq!(watch.told.began, None);
    watch.pass(0, 50 * GB - 1);
    assert_eq!(watch.told.began, Some(began()));

    watch.comes_to(CameTo::Nothing);
    assert_eq!(watch.pass(5, 40 * GB), [""; 0]);
    watch.pass(59, 40 * GB);
    assert_eq!(watch.told.began, None);
    watch.pass(60, 40 * GB);
    assert_eq!(watch.told.began, Some(began()));
}

/// Breaks: tell of a run that goes on, or twice of one that ended.
#[test]
fn the_manager_hears_once_what_went() {
    let mut watch = Watch::new();
    watch.pass(0, 40 * GB);
    assert_eq!(watch.pass(5, 40 * GB), [""; 0]);
    let gone = |kind, things, bytes| Gone {
        kind,
        things,
        bytes,
    };
    watch.comes_to(CameTo::Went(Ran {
        began: began(),
        ended: Some(began()),
        by_itself: true,
        free_before: 40 * GB,
        free_after: Some(63 * GB),
        went: vec![
            gone(KindName::Builds, 2, 20 * GB),
            gone(KindName::Packages, 5, 3 * GB),
        ],
        stays: Vec::new(),
        docker: None,
    }));
    assert_eq!(
        watch.pass(10, 63 * GB),
        [
            "**co freed 23.0 GB of the disk by itself, which had 40.0 GB left:** 2 build folders (20.0 GB), 5 folders of \
             installed packages (3.0 GB). 63.0 GB are free now."
        ]
    );
    assert_eq!(watch.pass(15, 63 * GB), [""; 0]);
}

/// Break: tell of the same fault each hour.
#[test]
fn a_run_that_stops_is_told_once_for_each_reason() {
    let mut watch = Watch::new();
    let mut hour = |why: &str, at: i64| {
        watch.comes_to(CameTo::Failed(why.to_owned()));
        watch.pass(at, 40 * GB);
        watch.pass(at + 5, 40 * GB).len()
    };
    assert_eq!(hour("no settings", 0), 1);
    assert_eq!(hour("no settings", 60), 0);
    assert_eq!(hour("a lost folder", 120), 1);
}
