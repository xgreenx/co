//! `co wait`: what it prints and exits with, of a scripted daemon's answers.

use crate::msg::Scripted;
use clap::Parser;
use co_cli::cmd::awaited::{RecommendArg, WaitAdd, WaitCommand, WaitDone, WaitList};
use co_core::daemon::Unanswered;
use co_core::{Build, Refusal};
use co_messages::awaited::{Add, AddRoute, DoneRoute, Follow, FollowRoute, Followed, Item, Line, Link, Recommend};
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
        recommend: Recommend::Yes,
        link: link.map(|link| Link::PullRequest(link.parse().expect("a PR"))),
        since: SINCE.parse().expect("a moment"),
    }
}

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
            recommend: RecommendArg::Yes,
            pr: link.map(|link| link.parse().expect("a PR")),
            run: None,
        };
        let asked = Add {
            what: add.what.clone(),
            recommend: Recommend::Yes,
            link: add.pr.clone().map(Link::PullRequest),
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
    assert!(Typed::try_parse_from(["wait", "add", "Pick a name.", "--recommend", "maybe"]).is_err());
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
    let text = format!(
        "Waits now\n4. Merge the menu. Recommended: yes. {PR} Since {SINCE}.\n5. Merge the menu. Recommended: yes. \
         Since {SINCE}.\n"
    );
    assert_eq!(
        Scripted::new().then(&items).printed(list(false)),
        Ok((ExitCode::SUCCESS, text))
    );
    let line = format!(
        concat!(
            r#"{{"v":1,"items":[{{"n":4,"what":"Merge the menu.","recommend":"yes","link":"{pr}","since":"{since}"}},"#,
            r#"{{"n":5,"what":"Merge the menu.","recommend":"yes","since":"{since}"}}]}}"#,
            "\n"
        ),
        pr = PR,
        since = SINCE,
    );
    assert_eq!(
        Scripted::new().then(&items).printed(list(true)),
        Ok((ExitCode::SUCCESS, line))
    );

    let none: Vec<Item> = Vec::new();
    let empty = "the owner's list is empty\n".to_owned();
    assert_eq!(
        Scripted::new().then(&none).printed(list(false)),
        Ok((ExitCode::SUCCESS, empty))
    );
}

/// Break: ask each poll as the first, and the line prints again each minute.
#[test]
fn a_follower_prints_the_list_at_each_change_and_leaves_with_3_once_its_session_manages_nothing() {
    let daemon = Scripted::new()
        .then(&Followed::List {
            changes: 7,
            items: Vec::new(),
        })
        .then(&Followed::Unchanged)
        .then_unanswered(Unanswered::Late(Duration::from_secs(70)))
        .then(&Followed::List {
            changes: 8,
            items: vec![item(4, None)],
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
    let known: Vec<Option<u64>> = (0..5)
        .map(|nth| {
            let (Follow { known, poll }, _) = daemon.asked::<FollowRoute>(nth);
            assert_eq!(poll, FollowRoute::POLL);
            known
        })
        .collect();
    assert_eq!(known, [None, Some(7), Some(7), Some(7), Some(8)]);
}
