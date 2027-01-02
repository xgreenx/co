//! How the checks of `co check` ended, by their lines on the disk.

use std::{
    fs,
    time::Duration,
};

use co_core::daemon::Serves as _;
use co_watch::{
    checkcounts::{
        CheckLog,
        ChecksCounted,
        Ended,
        Places,
        Ran,
    },
    duty::Records,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

fn ran(ended: Ended, seconds: u64) -> Ran {
    Ran {
        repo: "acme/station".parse().expect("a repository"),
        commit: None,
        took: Duration::from_secs(seconds),
        ended,
    }
}

fn answered(yes: usize, no: usize, open: usize) -> Ended {
    Ended::Answered(Places { yes, no, open })
}

/// Breaks: count a check with a no as an open one, or one without a place as a yes; lose the days between; count what is older
/// than the span; or keep a file for ever.
#[test]
fn the_checks_of_the_last_days_are_summed() {
    let folder = tempfile::tempdir().expect("a folder");
    let log = CheckLog::of(&Records {
        folder: folder.path().to_owned(),
    });
    let now: Timestamp = "2027-02-20T12:00:00Z".parse().expect("a time");
    let before = |days: i64| now - SignedDuration::from_hours(24 * days);
    let add = |ended: &[Ended], days| {
        let all = ended.iter().map(|ended| ran(*ended, 3)).collect();
        log.add(all, before(days)).expect("written");
    };
    add(&[answered(9, 9, 9)], 40);
    add(&[answered(5, 5, 5)], 8);
    add(&[answered(4, 2, 1), answered(3, 0, 0)], 3);
    add(&[answered(1, 0, 2), answered(0, 0, 0)], 1);
    add(&[Ended::Refused, Ended::NoFacts], 0);
    let sums = log
        .sums(SignedDuration::from_hours(7 * 24), now)
        .expect("read");
    let counts = [
        sums.asked,
        sums.with_no,
        sums.open,
        sums.refused,
        sums.no_facts,
    ];
    assert_eq!(counts, [6, 1, 2, 1, 1]);
    let places = Places {
        yes: 8,
        no: 2,
        open: 3,
    };
    assert_eq!(sums.places, places);
    assert_eq!(
        sums.to_string(),
        "- 6 checks: 1 with a no, 2 without one that left something open, 1 whose text was refused, 1 at a commit without facts\n\
         - their places: 2 no, 8 yes, 3 open; the longest check took 3.0 s\n"
    );
    let files = fs::read_dir(folder.path().join("checks")).expect("the days");
    assert_eq!(files.count(), 4, "the one of 40 days ago is gone");
}

/// Breaks: answer before the lines are written; or take so many at once that one call fills the disk.
#[test]
fn the_daemon_writes_down_what_it_is_told() {
    let folder = tempfile::tempdir().expect("a folder");
    let log = CheckLog::of(&Records {
        folder: folder.path().to_owned(),
    });
    let served = ChecksCounted { log: log.clone() };
    served
        .serve(vec![ran(answered(1, 0, 0), 1), ran(Ended::Refused, 0)])
        .expect("written");
    let many = vec![ran(Ended::Refused, 0); 201];
    assert!(served.serve(many).is_err());
    let sums = log
        .sums(SignedDuration::from_hours(1), Timestamp::now())
        .expect("read");
    assert_eq!((sums.asked, sums.refused), (2, 1));
}
