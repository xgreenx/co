//! The rehearsal of the watcher's duties: what counts as a fault, what its sandbox lets a program do, and one of this
//! build over a small company's store.

use std::{
    fs,
    io::ErrorKind,
    os::unix::fs::PermissionsExt as _,
    time::{
        Duration,
        SystemTime,
    },
};

use co_cli::cmd::{
    daemon::untaken::LeftFree,
    update::{
        duties::{
            CopyInto as _,
            Fault,
            OldRehearsals,
            Said,
            Seats,
            Worked,
        },
        trial::{
            Passed,
            Reviews,
            station::Indexed,
        },
    },
};
use co_core::{
    At,
    Home,
    WATCHER,
};
use co_messages::messages::record::{
    Matter,
    MessageId,
    Record,
    Sent,
    Teller,
};
use co_watch::{
    diskspace,
    duty::Duty as _,
    lastmerge,
    resolved,
};
use jiff::Timestamp;
use tempfile::TempDir;

#[cfg(target_os = "macos")]
mod sandbox;

/// The ask that nobody began.
const ASKED: &str = "M-0001";

/// A message of `sender`.
fn sent(sender: &str, text: String) -> Record {
    let at: At = "2026-01-05T10:00:00+00:00".parse().expect("a time");
    Record::Sent(Sent {
        id: "M-0002".parse().expect("an id"),
        at,
        sender: sender.to_owned(),
        name: sender.to_owned(),
        to: vec!["local_lead".to_owned()],
        address: "team-lead".to_owned(),
        text,
        files: Vec::new(),
        meeting: None,
        notice: true,
        no_deadline: false,
        answer: false,
        reply: None,
        asks_back: false,
        acts: Vec::new(),
        moved_from: None,
        follows: None,
        offer: false,
        wake: None,
        about: None,
        from: None,
        teller: None,
    })
}

/// A message of the duty `duty` to `address`, of the one thing `of`.
fn told(duty: &str, of: Option<Matter>, address: &str) -> Record {
    let mut told = sent(WATCHER, format!("Words of {duty}."));
    if let Record::Sent(sent) = &mut told {
        sent.address = address.to_owned();
        sent.teller = Some(Teller {
            duty: duty.to_owned(),
            of,
        });
    }
    told
}

fn row(name: &str) -> Option<Matter> {
    let row = format!("T-0001/{name}").parse().expect("a row");
    Some(Matter::Row(row))
}

/// The word of the ask `id`, which nobody began.
fn unbegun(id: &str) -> Record {
    let of = Matter::Message(id.parse().expect("an id"));
    told("unbegun", Some(of), "local_asker")
}

/// The faults of a rehearsal whose watcher told once of the ask, and then sent `more`.
fn faults(more: impl IntoIterator<Item = Record>) -> Vec<Fault> {
    let asked: MessageId = ASKED.parse().expect("an id");
    Said::of([unbegun(ASKED)].into_iter().chain(more)).faults(asked)
}

/// Breaks: count what a member sent, or what a duty tells builders of their rows, with the others; leave out a message
/// that names no duty.
#[test]
fn eleven_messages_of_the_watcher_are_a_flood() {
    let others = |count: usize| (0..count).map(|n| sent(WATCHER, format!("News {n}.")));
    let rows = (0..30).map(|n| told(lastmerge::NAME, row(&format!("Row{n}")), "local_a"));
    let member = (0..30).map(|n| sent("local_a", format!("Words {n}.")));

    assert_eq!(faults(others(10).chain(rows).chain(member)), []);
    assert_eq!(faults(others(11)), [Fault::Flood(11)]);
    let said = Said::of(others(2)).to_string();
    assert_eq!(said.lines().count(), 2);
    assert!(said.contains(" to team-lead: News 1."), "{said}");
}

/// Break: let whatever duty that names rows send as many messages as it likes.
#[test]
fn a_duty_that_is_not_listed_floods_by_rows_too() {
    let rows = |duty: &str| {
        let of = |n| told(duty, row(&format!("Row{n}")), "local_a");
        faults((0..11).map(of))
    };

    assert_eq!(rows("a new duty"), [Fault::Flood(11)]);
    assert_eq!(rows(LeftFree::NAME), []);
}

/// Break: take the word of another ask for one of this.
#[test]
fn an_ask_that_nobody_began_is_told_of_once_or_twice() {
    let again = || unbegun(ASKED);
    let asked: MessageId = ASKED.parse().expect("an id");
    let another = Said::of([unbegun("M-0007"), sent(WATCHER, format!("{ASKED} waits."))]);

    assert_eq!(faults([again()]), []);
    assert_eq!(faults([again(), again()]), [Fault::ToldAgain(3)]);
    assert_eq!(another.faults(asked), [Fault::Untold]);
}

/// Break: count what one address hears of several rows, or several addresses of one, together.
#[test]
fn a_duty_tells_a_member_of_a_row_at_most_twice() {
    for duty in [lastmerge::NAME, resolved::NAME, LeftFree::NAME] {
        let tell = |name: &str, member: &str| told(duty, row(name), member);
        let twice = || {
            ["A", "B"]
                .into_iter()
                .flat_map(|name| [tell(name, "a"), tell(name, "a"), tell(name, "b")])
        };

        assert_eq!(faults(twice()), [], "{duty}");
        assert_eq!(
            faults(twice().chain([tell("A", "a")])),
            [Fault::Repeated(1)],
            "{duty}"
        );
    }
}

/// Breaks: count either duty with the others; count what several members were told together.
#[test]
fn the_disk_and_rows_that_nobody_took_are_told_to_a_member_at_most_twice() {
    let duties = [diskspace::NAME, LeftFree::NAME];
    let twice = || {
        let to = |member| duties.map(|duty| told(duty, None, member));
        ["a", "a", "b", "b"].into_iter().flat_map(to)
    };
    let others = (0..10).map(|n| sent(WATCHER, format!("News {n}.")));

    assert_eq!(faults(others.chain(twice())), []);
    for duty in duties {
        assert_eq!(
            faults(twice().chain([told(duty, None, "a")])),
            [Fault::Repeated(1)],
            "{duty}"
        );
    }
}

/// Breaks: end the copy at a file that is gone; take a missing folder for an empty one.
#[test]
fn a_copy_passes_over_a_file_that_was_renamed_meanwhile() {
    let folder = TempDir::new().expect("a folder");
    let (from, to) = (folder.path().join("from"), folder.path().join("to"));
    fs::create_dir_all(from.join("deep")).expect("a folder");
    fs::create_dir(&to).expect("a folder");
    fs::write(from.join("deep/b"), "two").expect("a file");
    let names = ["a.new", "deep"].map(|name| Ok(name.into()));

    from.copy_each(names, &to).expect("the copy");

    assert_eq!(
        fs::read_to_string(to.join("deep/b")).expect("the file"),
        "two"
    );
    let missing = folder.path().join("missing").copy_into(&to.join("missing"));
    assert_eq!(missing.expect_err("no folder").kind(), ErrorKind::NotFound);
}

/// Break: count what the daemon took before it rested.
#[test]
fn a_daemon_at_rest_takes_at_most_a_twentieth_of_a_core() {
    let rest = Duration::from_secs(100);
    let took = |seconds: u64| {
        Worked(Duration::from_secs(30 + seconds)).since(Worked(Duration::from_secs(30)))
    };

    assert_eq!(took(5).restless(rest), None);
    assert_eq!(took(6).restless(rest), Some(Fault::Restless(6)));
}

/// Break: keep it for a day, or for ever; or stop at a closed folder in it.
#[test]
fn the_folder_of_a_failed_rehearsal_goes_after_a_week() {
    let home = TempDir::new().expect("a home");
    let folder = home.path().join(".cache/duties/1");
    let held = folder.join("h");
    fs::create_dir_all(held.join("in")).expect("a folder");
    fs::set_permissions(&held, fs::Permissions::from_mode(0o500)).expect("it closes");
    let mut old = OldRehearsals::of(&Home::at(home.path()));
    let day = Duration::from_secs(24 * 60 * 60);
    let mut stands_after = |days: u32| {
        let then = Timestamp::try_from(SystemTime::now() + day * days).expect("a time");
        old.pass(&mut (), then).expect("a pass");
        folder.exists()
    };

    assert_eq!([6, 8].map(&mut stands_after), [true, false]);
}

/// Breaks: say that all is well where a request waits for nobody, or where nothing told how the requests stand.
#[test]
fn a_request_that_nobody_was_called_for_is_named_with_the_version() {
    let link = "https://github.com/ada/company/pull/9";
    let seats = |unread: usize, unseated: &[&str]| {
        let unseated = unseated.iter().map(|link| link.parse().expect("a link"));
        let unseated = unseated.collect();
        Seats {
            looked: 3,
            unread,
            unseated,
        }
        .to_string()
    };
    assert!(
        seats(2, &[link]).contains(&format!("nobody was called for a review of {link}"))
    );
    let seated = "there is a seat, or why there is none";
    let unknown = |unread: usize| format!("nothing of {unread}, so whether a review of");
    let whole = seats(0, &[]);
    assert!(whole.starts_with("went through 3 open requests"), "{whole}");
    assert!(
        whole.contains(seated) && !whole.contains("GitHub"),
        "{whole}"
    );
    let some = seats(2, &[]);
    assert!(
        some.contains(&unknown(2)) && some.contains(&format!("1 of them lack {seated}")),
        "{some}"
    );
    let none = seats(3, &[]);
    assert!(
        none.contains(&unknown(3)) && !none.contains(seated),
        "{none}"
    );
}

/// Break: say nothing where nobody looked, and the line of a trial reads as if all were well.
#[test]
fn a_trial_says_whether_it_went_through_the_open_requests_and_made_an_index() {
    let tells = |reviews, index| {
        Passed::Read {
            records: 64,
            reviews,
            index,
        }
        .to_string()
    };
    let says = |reviews| tells(reviews, None);
    assert!(says(Reviews::NoStore).contains("looked at no review"));
    assert!(says(Reviews::Unreached).contains("is not known"));
    let seats = Seats {
        looked: 2,
        unread: 0,
        unseated: Vec::new(),
    };
    assert!(says(Reviews::Found(seats)).contains("went through 2 open requests"));
    let index = |index| tells(Reviews::NoStore, index);
    assert!(index(None).contains("no compiler is laid"));
    assert!(
        index(Some(Indexed::Made(7)))
            .ends_with("; it made an index of callers of 7 bytes")
    );
    let down = Indexed::NotTried("a host is down".to_owned());
    assert!(index(Some(down)).ends_with("no index of callers was tried: a host is down"));
}
