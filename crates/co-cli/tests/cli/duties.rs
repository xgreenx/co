//! The rehearsal of the watcher's duties: what counts as a fault, what its sandbox lets a program do, and one of this
//! build over a small company's store.

use std::{
    fs,
    io::ErrorKind,
    time::{
        Duration,
        SystemTime,
    },
};

use co_cli::cmd::{
    daemon::untaken::NOBODY_TOOK,
    offer::FREE,
    update::duties::{
        CopyInto as _,
        Fault,
        OldRehearsals,
        Said,
        Worked,
    },
};
use co_core::{
    At,
    Home,
    WATCHER,
};
use co_messages::messages::record::{
    MessageId,
    Record,
    Sent,
};
use co_watch::{
    diskspace::ABOUT_THE_DISK,
    duty::Duty as _,
    lastmerge::{
        ASKS_OF_A_ROW,
        LOOK_IS_YOURS,
    },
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
        moved_from: None,
        follows: None,
        offer: false,
        wake: None,
        about: None,
    })
}

/// The faults of a rehearsal whose watcher told once of the ask, and then sent `more`.
fn faults(more: impl IntoIterator<Item = Record>) -> Vec<Fault> {
    let told = sent(WATCHER, format!("Nobody has begun {ASKED}."));
    let asked: MessageId = ASKED.parse().expect("an id");
    Said::of([told].into_iter().chain(more)).faults(asked)
}

/// Break: count what a member sent, or the question to a row's owner, with the others.
#[test]
fn eleven_messages_of_the_watcher_are_a_flood() {
    let others = |count: usize| (0..count).map(|n| sent(WATCHER, format!("News {n}.")));
    let rows = (0..30).map(|n| {
        sent(
            WATCHER,
            format!("{ASKS_OF_A_ROW}`Row{n}` of T-0001 is merged:"),
        )
    });
    let member = (0..30).map(|n| sent("local_a", format!("Words {n}.")));

    assert_eq!(faults(others(10).chain(rows).chain(member)), []);
    assert_eq!(faults(others(11)), [Fault::Flood(11)]);
    let said = Said::of(others(2)).to_string();
    assert_eq!(said.lines().count(), 2);
    assert!(said.contains(" to team-lead: News 1."), "{said}");
}

/// Break: take an id that only begins with the ask's for it.
#[test]
fn an_ask_that_nobody_began_is_told_of_once_or_twice() {
    let again = || sent(WATCHER, format!("Nobody has begun {ASKED} yet."));
    let asked: MessageId = ASKED.parse().expect("an id");
    let another = Said::of([sent(WATCHER, format!("Nobody has begun {ASKED}7."))]);

    assert_eq!(faults([again()]), []);
    assert_eq!(faults([again(), again()]), [Fault::ToldAgain(3)]);
    assert_eq!(another.faults(asked), [Fault::Untold]);
}

/// Break: count the questions of all rows together.
#[test]
fn a_row_is_asked_at_most_twice_whether_it_is_done() {
    let ask = |row: &str| {
        sent(
            WATCHER,
            format!("{ASKS_OF_A_ROW}`{row}` of T-0001 is merged:"),
        )
    };

    assert_eq!(faults([ask("A"), ask("A"), ask("B"), ask("B")]), []);
    assert_eq!(
        faults([ask("A"), ask("A"), ask("A"), ask("B")]),
        [Fault::AskedAgain(1)]
    );
}

/// Breaks: count offers with the others; count one row's offers to several members together.
#[test]
fn a_free_row_is_offered_to_a_member_at_most_twice() {
    let offer = |member: &str| {
        // A free row, and the look at a merged one.
        let text = match member {
            "b" => format!("{LOOK_IS_YOURS}`Menu` of T-0001.** What serves holds it."),
            _ => format!("T-0001 row Menu{FREE}developer: run it."),
        };
        let mut offer = sent(WATCHER, text);
        if let Record::Sent(sent) = &mut offer {
            sent.address = member.to_owned();
        }
        offer
    };
    let members: Vec<String> = (0..11).map(|n| format!("local_{n}")).collect();

    assert_eq!(faults(members.iter().map(|member| offer(member))), []);
    assert_eq!(faults([offer("a"), offer("a"), offer("b")]), []);
    for one in ["a", "b"] {
        assert_eq!(
            faults([offer(one), offer(one), offer(one)]),
            [Fault::OfferedAgain(1)]
        );
    }
}

/// Breaks: count either kind with the others; count what several members were told together.
#[test]
fn the_disk_and_rows_that_nobody_took_are_told_to_a_member_at_most_twice() {
    let told = |kind: &str, member: &str| {
        let mut told = sent(WATCHER, format!("{kind}more."));
        if let Record::Sent(sent) = &mut told {
            sent.address = member.to_owned();
        }
        told
    };
    let twice = || {
        let to = |member| [ABOUT_THE_DISK, NOBODY_TOOK].map(|kind| told(kind, member));
        ["a", "a", "b", "b"].into_iter().flat_map(to)
    };
    let others = (0..10).map(|n| sent(WATCHER, format!("News {n}.")));

    assert_eq!(faults(others.chain(twice())), []);
    for kind in [ABOUT_THE_DISK, NOBODY_TOOK] {
        assert_eq!(
            faults(twice().chain([told(kind, "a")])),
            [Fault::Repeated(1)],
            "{kind}"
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

/// Break: keep it for a day, or for ever.
#[test]
fn the_folder_of_a_failed_rehearsal_goes_after_a_week() {
    let home = TempDir::new().expect("a home");
    let folder = home.path().join(".cache/duties/1");
    fs::create_dir_all(folder.join("h")).expect("a folder");
    let mut old = OldRehearsals::of(&Home::at(home.path()));
    let day = Duration::from_secs(24 * 60 * 60);
    let mut stands_after = |days: u32| {
        let then = Timestamp::try_from(SystemTime::now() + day * days).expect("a time");
        old.pass(&mut (), then).expect("a pass");
        folder.exists()
    };

    assert_eq!([6, 8].map(&mut stands_after), [true, false]);
}
