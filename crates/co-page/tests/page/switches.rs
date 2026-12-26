//! `page.switches`: how the stop of all work and the quiet builds stand.

use std::{
    fs::{
        self,
        File,
    },
    sync::Arc,
    time::{
        Duration,
        SystemTime,
    },
};

use co_core::daemon::Serves as _;
use co_page::switches::{
    Quiet,
    Switched,
    Switches,
};
use co_store::{
    log::LogRow as _,
    roster::{
        Change,
        FOLDER as STAFF,
    },
    store::CURRENT,
};

use crate::day::{
    Page,
    at,
};

impl Page {
    /// The staff's log, holding `changes`.
    fn staff(&self, changes: &[Change]) {
        let folder = self.home.path().join("tasks").join(STAFF);
        fs::create_dir_all(&folder).expect("a folder");
        let lines = changes
            .iter()
            .map(|change| change.line().expect("a line") + "\n");
        fs::write(folder.join(CURRENT), lines.collect::<String>())
            .expect("the staff's log");
    }

    /// The route over this company, whose settings name the quiet file `quiet`.
    fn switched(&self, quiet: Option<&str>) -> Switched {
        Switched {
            staff: Arc::clone(&self.days.staff),
            quiet: quiet.map(|quiet| self.home.path().join(quiet)),
        }
    }
}

/// Break: answer the latest stop, lifted or not.
#[test]
fn all_work_is_stopped_from_the_owners_stop_until_it_is_lifted() {
    let page = Page::open();
    let held = Change::Held {
        at: at(60),
        entry: "stop-1".into(),
        words: "Stop.".into(),
        except: Default::default(),
    };
    let lifted = Change::Lifted {
        at: at(120),
        entry: "go-1".into(),
        words: "Go on.".into(),
        stops: None,
    };
    let changes = [held, lifted];
    let stands = |count: usize| {
        page.staff(&changes[..count]);
        page.switched(None).serve(()).expect("an answer")
    };
    let answer = |stopped| Switches {
        stopped,
        quiet: None,
    };

    assert_eq!(stands(0), answer(None));
    assert_eq!(stands(1), answer(Some(at(60))));
    assert_eq!(stands(2), answer(None));
}

/// Break: answer full speed for a file that cannot be looked at.
#[test]
fn the_builds_are_quiet_while_the_file_stands() {
    let page = Page::open();
    let quiet = || {
        page.switched(Some("quiet"))
            .serve(())
            .map(|switches| switches.quiet)
    };
    assert_eq!(quiet().expect("an answer"), Some(Quiet { since: None }));

    let file = File::create(page.home.path().join("quiet")).expect("a file");
    file.set_modified(SystemTime::UNIX_EPOCH + Duration::from_secs(1_766_055_600))
        .expect("a time");
    let since = Some("2025-12-18T11:00:00+00:00".parse().expect("a moment"));
    assert_eq!(quiet().expect("an answer"), Some(Quiet { since }));

    let through = page.switched(Some("quiet/file")).serve(());
    assert!(through.is_err(), "a file no look reaches: {through:?}");
}
