//! The disk clean-up duty: when it begins a run, and what the manager hears of it.

use std::{
    fs,
    io,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    Build,
    MANAGER,
    Refusal,
    TEAM_LEAD,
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
    duty::{
        Duty as _,
        Tell,
    },
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use tempfile::TempDir;

const GB: u64 = 1_000_000_000;

/// A disk with so many bytes free.
struct Free(u64);

impl Disk for Free {
    fn free(&self) -> io::Result<u64> {
        Ok(self.0)
    }
}

/// What frees the disk under 50 GB, whose runs come to what the test says, and what a press could free after them.
struct Runs(Mutex<CameTo>, Mutex<Option<Vec<Gone>>>);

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

    fn by_press(&self) -> Option<Vec<Gone>> {
        self.1.lock().expect("one at a time").clone()
    }
}

fn began() -> At {
    "2026-12-28T00:00:00+00:00".parse().expect("a moment")
}

/// The duty and what it told.
struct Watch {
    runs: Arc<Runs>,
    /// The settings, by which a run of the queue needs 40 GB.
    build: TempDir,
    told: DiskCleanTold,
}

impl Watch {
    fn new() -> Watch {
        let build = tempfile::tempdir().expect("a folder");
        let lanes = "programs = [\"cargo\"]\nprograms_need_gb = 40\n";
        fs::write(build.path().join("lanes.toml"), lanes).expect("the settings");
        Watch {
            runs: Arc::new(Runs(Mutex::new(CameTo::GoesOn), Mutex::default())),
            build,
            told: DiskCleanTold::default(),
        }
    }

    /// The texts that the manager alone hears of [`Watch::tells`].
    fn pass(&mut self, minutes: i64, free: u64) -> Vec<String> {
        let tells = self.tells(minutes, free).into_iter();
        let own = tells.filter(|tell| tell.wake == Wake::Ride).map(|tell| {
            assert!(tell.address == MANAGER && tell.notice);
            tell.text
        });
        own.collect()
    }

    /// The texts that the manager and the team leads hear of [`Watch::tells`].
    fn short(&mut self, minutes: i64, free: u64) -> Vec<String> {
        let mut tells = self.tells(minutes, free);
        tells.retain(|tell| tell.wake == Wake::Now);
        assert!(tells.iter().all(|tell| tell.notice));
        let to = |address: &str| {
            let tells = tells.iter().filter(|tell| tell.address == address);
            tells.map(|tell| tell.text.clone()).collect::<Vec<_>>()
        };
        assert_eq!(to(MANAGER), to(TEAM_LEAD));
        to(MANAGER)
    }

    /// What a pass tells so many minutes after the first run began, with `free` bytes free.
    fn tells(&mut self, minutes: i64, free: u64) -> Vec<Tell> {
        let mut duty = DiskClean {
            disk: Free(free),
            frees: self.runs.clone(),
            build: Build::at(self.build.path()),
        };
        let now = Timestamp::from(began()) + SignedDuration::from_mins(minutes);
        duty.pass(&mut self.told, now).expect("a pass")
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
        asked_by: None,
        lost: Vec::new(),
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

/// Breaks: say nothing of a run that freed nothing, or too little; tell it each hour; forget it before the disk was
/// above the mark; or leave out the manager's command, or where the button stands.
#[test]
fn a_disk_that_a_run_leaves_short_is_told_once() {
    let mut watch = Watch::new();
    let page = "unnamed = []\n[site]\nhost = \"co.example\"\nowner = \"ada\"\nasked = \"Host\"\nlogin = \"X-Login\"\n\
                outside = \"X-Outside\"\n";
    fs::write(watch.build.path().join("page.toml"), page).expect("the settings");
    let left = |kind, things, bytes| Gone {
        kind,
        things,
        bytes,
    };
    *watch.runs.1.lock().expect("one at a time") = Some(vec![
        left(KindName::Builds, 3, 12 * GB),
        left(KindName::Caches, 1, 5 * GB),
    ]);
    watch.comes_to(CameTo::Nothing);
    assert_eq!(watch.short(0, 41 * GB), [""; 0], "the run begins");
    assert_eq!(
        watch.short(5, 41 * GB),
        [
            "**The disk stays short of room after co cleaned it by itself:** 41.0 GB are free, and 50.0 GB should be. Another \
             17.0 GB could go by the manager's `co disk --free`, or the owner's button \"Delete these\" in the page's view \
             [Disk](https://co.example/#disk): 3 build folders (12.0 GB), 1 caches (5.0 GB)."
        ]
    );
    for minutes in [10, 60, 65] {
        assert_eq!(watch.short(minutes, 41 * GB), [""; 0], "{minutes}");
    }
    watch.short(70, 50 * GB);
    watch.comes_to(CameTo::Went(Ran {
        began: began(),
        ended: Some(began()),
        by_itself: true,
        asked_by: None,
        lost: Vec::new(),
        free_before: 41 * GB,
        free_after: Some(45 * GB),
        went: vec![left(KindName::Builds, 1, 4 * GB)],
        stays: Vec::new(),
        docker: None,
    }));
    watch.short(120, 41 * GB);
    assert_eq!(watch.short(125, 45 * GB).len(), 1, "it freed too little");
}

/// Breaks: wait for the next run where the disk falls under what a run of the queue needs; or tell of that twice.
#[test]
fn a_short_disk_on_which_no_run_starts_is_told_again() {
    let mut watch = Watch::new();
    watch.comes_to(CameTo::Nothing);
    watch.short(0, 41 * GB);
    let first = watch.short(5, 41 * GB);
    let unlinked = "What could go by the manager's `co disk --free`, or the owner's button \"Delete these\" in the page's view Disk is not known";
    assert!(first[0].contains(unlinked), "{first:?}");
    *watch.runs.1.lock().expect("one at a time") = Some(Vec::new());
    let again = watch.short(10, 40 * GB - 1);
    for part in [
        "No run starts under 40.0 GB.",
        "Nothing more could go by the manager's `co disk --free`",
    ] {
        assert!(again[0].contains(part), "{again:?}");
    }
    for (minutes, free) in [(15, 39), (20, 41), (25, 39)] {
        assert_eq!(watch.short(minutes, free * GB), [""; 0], "{minutes}");
    }
}

/// Break: tell of a short disk where room is left.
#[test]
fn a_run_that_frees_enough_tells_of_no_short_disk() {
    let mut watch = Watch::new();
    watch.comes_to(CameTo::Nothing);
    watch.short(0, 41 * GB);
    assert_eq!(watch.short(5, 50 * GB), [""; 0]);
}

/// Break: name only the first missing folder or say nothing when no space was freed.
#[test]
fn the_manager_hears_each_missing_keep_path() {
    let mut watch = Watch::new();
    watch.pass(0, 40 * GB);
    watch.comes_to(CameTo::Went(Ran {
        began: began(),
        ended: Some(began()),
        by_itself: true,
        asked_by: None,
        lost: vec!["old".into(), "renamed".into()],
        free_before: 40 * GB,
        free_after: Some(40 * GB),
        went: Vec::new(),
        stays: Vec::new(),
        docker: None,
    }));
    assert_eq!(
        watch.pass(5, 40 * GB),
        [
            "**co freed nothing by itself.** 40.0 GB are free now. Missing folders in `keep`: old, renamed."
        ]
    );
}
