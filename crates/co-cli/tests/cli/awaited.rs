//! `co wait`: what it prints and exits with, of a scripted daemon's answers.

use crate::msg::Scripted;
use clap::Parser;
use co_cli::cmd::awaited::{DetailsArgs, WaitAdd, WaitCommand, WaitDone, WaitList, WaitShow};
use co_core::daemon::Unanswered;
use co_core::details::{Details, Draft};
use co_core::{Build, Refusal};
use co_messages::awaited::{
    Add, AddRoute, BlockerRef, DoneRoute, EditRoute, Follow, FollowRoute, Followed, Item, Line, Link, OwnersBlocker,
};
use std::process::ExitCode;
use std::time::Duration;

const PR: &str = "https://github.com/ada/company/pull/12";
const SINCE: &str = "2026-12-17T10:00:00+00:00";

/// `co wait` as a shell parses it.
#[derive(Parser)]
struct Typed {
    #[command(subcommand)]
    command: WaitCommand,
}

/// The item `n`, which waits on the pull request `link`.
fn item(n: u32, link: Option<&str>) -> Item {
    Item {
        n,
        what: "Merge the menu.".to_owned(),
        recommend: "yes".parse().expect("an answer"),
        link: link.map(|link| Link::PullRequest(link.parse().expect("a PR"))),
        since: SINCE.parse().expect("a moment"),
        details: None,
        button: None,
        until: None,
    }
}

/// The options that give every detail.
const WHOLE: [&str; 24] = [
    "--task",
    "T-0001",
    "--step",
    "Drawn.",
    "--why",
    "The printer waits.",
    "--act",
    "Open it.",
    "--act",
    "Press it.",
    "--because",
    "It is cheaper.",
    "--choice",
    "yes: it goes live",
    "--choice",
    "no: it waits",
    "--takes",
    "one press",
    "--by",
    "no hurry",
    "--undo",
    "Until it prints.",
    "--holds",
    "T-0001/Menu",
];

/// Runs a command against a daemon.
trait Prints {
    /// What `command` exits with and prints.
    fn printed(&self, command: WaitCommand) -> Result<(ExitCode, String), Refusal>;
}

impl Prints for Scripted {
    fn printed(&self, command: WaitCommand) -> Result<(ExitCode, String), Refusal> {
        let mut out = Vec::new();
        let code = command.answer(self, &Build::compiled(), &mut out)?;
        Ok((code, String::from_utf8(out).expect("UTF-8")))
    }
}

/// Break: say of every item that its pull request ends it, and one no event reaches stands until somebody wonders.
#[test]
fn an_added_item_is_printed_with_what_ends_it() {
    let by_hand = "nothing tells when it is done: take it off with `co wait done`";
    for (link, ends) in [
        (
            Some(PR),
            "it ends with the pull request's merge, close or approval by the owner",
        ),
        (Some("https://github.com/nobody/else/pull/3"), by_hand),
        (None, by_hand),
    ] {
        let daemon = Scripted::new().then(&item(4, link));
        let add = WaitAdd {
            what: "Merge the menu.".to_owned(),
            recommend: "yes".parse().expect("an answer"),
            task: None,
            details: DetailsArgs::default(),
            pr: link.map(|link| link.parse().expect("a PR")),
            run: None,
        };
        let asked = Add {
            what: add.what.clone(),
            recommend: "yes".parse().expect("an answer"),
            details: Draft::default(),
            link: add.pr.clone().map(Link::PullRequest),
            button: None,
            until: None,
        };
        let shown = link.map(|link| format!(" {link}")).unwrap_or_default();
        let said = format!("on the owner's list: 4. Merge the menu. Recommended: yes.{shown} Since {SINCE}.\n{ends}\n");
        assert_eq!(daemon.printed(WaitCommand::Add(add)), Ok((ExitCode::SUCCESS, said)));
        assert_eq!(daemon.asked::<AddRoute>(0).0, asked);
    }
}

#[test]
fn an_item_needs_a_recommendation() {
    assert!(Typed::try_parse_from(["wait", "add", "Pick a name."]).is_err());
    assert!(Typed::try_parse_from(["wait", "add", "Pick a name.", "--recommend", "yes: now"]).is_err());
    let typed = Typed::try_parse_from(["wait", "add", "Pick a name.", "--recommend", "no"]);
    assert!(typed.is_ok_and(|typed| matches!(typed.command, WaitCommand::Add(_))));
}

/// Break: take a pull request's link for a run, or both at once.
#[test]
fn an_item_waits_on_a_run_or_a_pull_request() {
    let run = "https://github.com/ada/company/actions/runs/5";
    let add = ["wait", "add", "Start it.", "--recommend", "yes"];
    let typed = Typed::try_parse_from(add.iter().chain(&["--run", run])).expect("a run");
    let daemon = Scripted::new().then(&item(4, None));
    let (code, _) = daemon.printed(typed.command).expect("an answer");
    assert_eq!(code, ExitCode::SUCCESS);
    let link = Link::Run(run.parse().expect("a run"));
    assert_eq!(daemon.asked::<AddRoute>(0).0.link, Some(link));
    for wrong in [&["--run", PR][..], &["--run", run, "--pr", PR]] {
        assert!(Typed::try_parse_from(add.iter().chain(wrong)).is_err(), "{wrong:?}");
    }
}

/// Break: leave an option out of the draft, and the daemon names as missing what was given.
#[test]
fn an_item_is_shown_whole_as_its_options_gave_it() {
    let add = ["wait", "add", "Merge the menu.", "--recommend", "yes"];
    let typed = Typed::try_parse_from(add.iter().chain(&WHOLE)).expect("every detail");
    let daemon = Scripted::new().then(&item(4, None));
    let added = daemon.printed(typed.command).expect("an answer");
    assert_eq!(added.0, ExitCode::SUCCESS);
    let Add { details, recommend, .. } = daemon.asked::<AddRoute>(0).0;
    let details: Details = details.over(None, &recommend).expect("whole details");

    let show = |details| {
        let item = Item {
            details,
            ..item(4, None)
        };
        let shown = Scripted::new()
            .then(&vec![item])
            .printed(WaitCommand::Show(WaitShow { n: 4 }));
        shown.expect("the item").1
    };
    let line = format!("4. Merge the menu. Recommended: yes. Since {SINCE}.\n");
    let whole = "Task: T-0001\nStep: Drawn.\nSituation: The printer waits.\nWhat to do, one press:\n  1. Open it.\n  \
                 2. Press it.\nWhy it is advised: It is cheaper.\nWhat follows:\n  yes: it goes live\n  no: it \
                 waits\nBy when: no hurry\nTo take it back: Until it prints.\nStands still until then: T-0001/Menu\n";
    assert_eq!(show(Some(details)), format!("{line}{whole}"));
    let none = "No details yet: a manager gives them with `co wait edit 4`.\n";
    assert_eq!(show(None), format!("{line}{none}"));

    let gone = Scripted::new().then(&Vec::<Item>::new());
    let refused = gone.printed(WaitCommand::Show(WaitShow { n: 4 })).expect_err("no item");
    assert!(refused.reason().contains("no item 4"), "{refused}");
}

/// Break: print the item alone, and its writer doesn't learn that the owner may ask back.
#[test]
fn an_item_that_may_make_the_owner_ask_back_is_added_with_a_hint() {
    let whole = |act: &str| {
        let options = WHOLE.map(|option| if option == "Open it." { act } else { option });
        let typed = Typed::try_parse_from(["wait", "edit", "4"].iter().chain(&options)).expect("an edit");
        let WaitCommand::Edit(edit) = typed.command else {
            panic!("no edit: {act}");
        };
        let details = edit
            .details
            .draft(edit.task)
            .over(None, &"yes".parse().expect("an answer"));
        let item = Item {
            details: Some(details.expect("whole details")),
            ..item(4, None)
        };
        let typed = Typed::try_parse_from(["wait", "edit", "4"]).expect("an edit");
        let printed = Scripted::new().then(&item).printed(typed.command);
        printed.expect("an answer").1
    };
    let hinted = whole("Approve it.");
    assert!(
        hinted.contains("\nhint: step 1 says to read, open or approve"),
        "{hinted}"
    );
    let plain = whole("Say yes.");
    assert!(!plain.contains("hint:"), "{plain}");
}

/// Break: send an option left out as an empty one, and an edit of one detail blanks the others.
#[test]
fn an_edit_carries_what_was_given_alone() {
    let edited = |options: &[&str]| {
        let typed = Typed::try_parse_from(["wait", "edit", "4"].iter().chain(options)).expect("an edit");
        let daemon = Scripted::new().then(&item(4, None));
        let (_, now) = daemon.printed(typed.command).expect("an answer");
        assert!(now.starts_with("on the owner's list now: 4. "), "{now}");
        let edit = daemon.asked::<EditRoute>(0).0;
        assert_eq!((edit.n, &edit.what, &edit.recommend), (4, &None, &None));
        edit.details
    };
    let why = Draft {
        why: Some("The printer left.".to_owned()),
        ..Draft::default()
    };
    assert_eq!(edited(&["--why", "The printer left."]), why);
    let free = Draft {
        holds: Some(Vec::new()),
        ..Draft::default()
    };
    assert_eq!(edited(&["--holds-nothing"]), free);
}

#[test]
fn a_done_item_is_printed_as_it_stood() {
    let daemon = Scripted::new().then(&item(4, None));
    let said = format!("off the owner's list: 4. Merge the menu. Recommended: yes. Since {SINCE}.\n");
    let done = WaitCommand::Done(WaitDone { n: 4 });
    assert_eq!(daemon.printed(done), Ok((ExitCode::SUCCESS, said)));
    assert_eq!(daemon.asked::<DoneRoute>(0).0, 4);
}

#[test]
fn the_list_prints_as_text_or_as_one_json_line() {
    let list = |json| WaitCommand::List(WaitList { json, follow: false });
    let items = vec![item(4, Some(PR)), item(5, None)];
    let unblocked: Vec<OwnersBlocker> = Vec::new();
    let text = format!(
        "Waits now\n4. Merge the menu. Recommended: yes. {PR} Since {SINCE}.\n5. Merge the menu. Recommended: yes. \
         Since {SINCE}.\n"
    );
    assert_eq!(
        Scripted::new().then(&items).then(&unblocked).printed(list(false)),
        Ok((ExitCode::SUCCESS, text))
    );
    let line = format!(
        concat!(
            r#"{{"v":1,"items":[{{"n":4,"what":"Merge the menu.","recommend":"yes","link":"{pr}","since":"{since}"}},"#,
            r#"{{"n":5,"what":"Merge the menu.","recommend":"yes","since":"{since}"}}],"blockers":[]}}"#,
            "\n"
        ),
        pr = PR,
        since = SINCE,
    );
    assert_eq!(
        Scripted::new().then(&items).then(&unblocked).printed(list(true)),
        Ok((ExitCode::SUCCESS, line))
    );

    let none: Vec<Item> = Vec::new();
    let empty = "the owner's list is empty\n".to_owned();
    assert_eq!(
        Scripted::new().then(&none).then(&unblocked).printed(list(false)),
        Ok((ExitCode::SUCCESS, empty))
    );
}

/// An open blocker to the owner.
fn blocker() -> OwnersBlocker {
    OwnersBlocker {
        blocker: BlockerRef {
            task: "T-0001".parse().expect("a task"),
            id: "B2".to_owned(),
        },
        what: Some("Which menu?".to_owned()),
        recommend: "the first".to_owned(),
        since: SINCE.parse().expect("a moment"),
        details: None,
    }
}

/// Break: call a list empty by its items alone, and a blocker to the owner is not shown.
#[test]
fn a_blocker_to_the_owner_stands_in_the_list() {
    let list = WaitCommand::List(WaitList {
        json: false,
        follow: false,
    });
    let untold = OwnersBlocker {
        what: None,
        recommend: String::new(),
        ..blocker()
    };
    let daemon = Scripted::new().then(&Vec::<Item>::new()).then(&vec![blocker(), untold]);
    let ends = format!("Since {SINCE}. `co resolve T-0001 B2 \"<answer>\"` ends it.\n");
    let line = format!(
        "T-0001 B2. Which menu? Recommended: the first. {ends}\
         T-0001 B2. What it says stays with the task's members. {ends}"
    );
    assert_eq!(daemon.printed(list), Ok((ExitCode::SUCCESS, line)));
}

/// Break: ask each poll as the first, and the line prints again each minute.
#[test]
fn a_follower_prints_the_list_at_each_change_and_leaves_with_3_once_its_session_manages_nothing() {
    let daemon = Scripted::new()
        .then(&Followed::List {
            changes: 7,
            items: Vec::new(),
            blockers: Vec::new(),
        })
        .then(&Followed::Unchanged)
        .then_unanswered(Unanswered::Late(Duration::from_secs(70)))
        .then(&Followed::List {
            changes: 8,
            items: vec![item(4, None)],
            blockers: vec![blocker()],
        })
        .then(&Followed::NotManager);
    let follow = WaitCommand::List(WaitList {
        json: true,
        follow: true,
    });
    let (code, out) = daemon.printed(follow).expect("it ends by itself");

    assert_eq!(code, ExitCode::from(3));
    let numbers: Vec<Vec<u32>> = out
        .lines()
        .map(|line| {
            let line: Line = serde_json::from_str(line).expect("a JSON line");
            line.items.iter().map(|item| item.n).collect()
        })
        .collect();
    assert_eq!(numbers, [vec![], vec![4]]);
    let known: Vec<(Option<u64>, Option<usize>)> = (0..5)
        .map(|nth| {
            let (Follow { known, blockers, poll }, _) = daemon.asked::<FollowRoute>(nth);
            assert_eq!(poll, FollowRoute::POLL);
            (known, blockers.map(|held| held.len()))
        })
        .collect();
    let first = (Some(7), Some(0));
    assert_eq!(known, [(None, Some(0)), first, first, first, (Some(8), Some(1))]);
}
