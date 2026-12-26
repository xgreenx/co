//! `co wait`: what it prints and exits with, of a scripted daemon's answers.

use crate::msg::Scripted;
use clap::Parser;
use co_cli::cmd::awaited::button::{Acts, ButtonArgs, Wanted};
use co_cli::cmd::awaited::hint::Hint;
use co_cli::cmd::awaited::{DetailsArgs, WaitAdd, WaitCommand, WaitDone, WaitList, WaitShow};
use co_cli::cmd::question::AlikeArgs;
use co_core::daemon::Unanswered;
use co_core::details::{Belongs, Choice, Details, Draft, Say};
use co_core::{Build, Refusal};
use co_github::MergeMethod;
use co_messages::awaited::{
    Add, AddRoute, BlockerRef, DoneRoute, EditRoute, Follow, FollowRoute, Followed, Item, Join, JoinRoute, Line, Link,
    ListRoute, OwnersBlocker,
};
use co_messages::button::fixed::Look;
use co_messages::button::{Act, Meaning, Shown};
use std::process::ExitCode;
use std::time::Duration;

const PR: &str = "https://github.com/ada/company/pull/12";
const RUN: &str = "https://github.com/ada/company/actions/runs/5";
const HEAD: &str = "5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c5c";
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
        question: None,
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

/// GitHub, whose pull requests go into `main` and whose runs stand at their second attempt.
struct Seen {
    /// What stops every act now.
    stopped: Option<&'static str>,
}

impl Acts for Seen {
    fn act(&self, wanted: &Wanted) -> Result<Act, Refusal> {
        let head = HEAD.parse().expect("a sha");
        Ok(match wanted.clone() {
            Wanted::Merge { pr, approves } => Act::Merge {
                pr,
                head,
                base: "main".to_owned(),
                how: MergeMethod::Squash,
                approves,
            },
            Wanted::Approve(pr) => Act::Approve { pr, head },
            Wanted::ApproveRun { run, environment } => Act::ApproveRun {
                run,
                attempt: 2,
                environment: environment.unwrap_or_else(|| "production".to_owned()),
                head,
            },
            Wanted::Rerun(run) => Act::Rerun { run, attempt: 2, head },
            Wanted::StartWorkflow {
                workflow,
                branch,
                inputs,
            } => Act::StartWorkflow {
                repo: workflow.repo,
                workflow: workflow.file,
                branch: branch.unwrap_or_else(|| "main".to_owned()),
                head,
                inputs,
            },
        })
    }

    fn look(&self, act: &Act) -> Result<Look, Refusal> {
        let notes = vec!["checks still running".to_owned()];
        Ok(match self.stopped {
            Some(why) => Look::Stopped(vec![why.to_owned()]),
            None => Look::Ready(Box::new(Shown::of(
                act.clone(),
                Vec::new(),
                Some(Meaning {
                    says: "The site gets it.".to_owned(),
                    passkey: false,
                }),
                notes,
            ))),
        })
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
        let code = command.answer(self, &Build::compiled(), &Seen { stopped: None }, &mut out)?;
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
            recommend: Some("yes".parse().expect("an answer")),
            task: None,
            details: DetailsArgs::default(),
            pr: link.map(|link| link.parse().expect("a PR")),
            run: None,
            button: ButtonArgs::default(),
            alike: AlikeArgs::default(),
        };
        let asked = Add {
            what: add.what.clone(),
            recommend: "yes".parse().expect("an answer"),
            details: Draft::default(),
            link: add.pr.clone().map(Link::PullRequest),
            row: None,
            button: None,
            unlike: Vec::new(),
        };
        let shown = link.map(|link| format!(" {link}")).unwrap_or_default();
        let said = format!(
            "on the owner's list: 4. Merge the menu. Recommended: yes.{shown} Since {SINCE}.\n{ends}\nhint: it names nobody \
             who waits for the answer: `co wait edit 4 --holds <a member, or a row as T-0001/Menu>` sends it to them too\n"
        );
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

/// Break: leave the choice out, and the daemon refuses the item for want of `--choice`.
#[test]
fn an_act_alone_ends_with_done() {
    let add = ["wait", "add", "Test the menu.", "--act", "Open it and order a loaf."];
    let typed = Typed::try_parse_from(add).expect("an act alone");
    let daemon = Scripted::new().then(&Item {
        recommend: Say::done(),
        ..item(4, None)
    });
    let (code, said) = daemon.printed(typed.command).expect("an answer");
    assert_eq!(code, ExitCode::SUCCESS);
    assert!(said.contains(" They say `done` when it is. Since "), "{said}");
    let asked = daemon.asked::<AddRoute>(0).0;
    assert_eq!(asked.recommend, Say::done());
    assert_eq!(asked.details.choices, Some(vec![Choice::done()]));
    assert_eq!(Choice::offered(&[Choice::done()], &Say::done()), Ok(()));

    let half = [
        &add[..],
        &["--choice", "yes: it opens", "--choice", "no: it stays shut"],
    ]
    .concat();
    let typed = Typed::try_parse_from(half).expect("choices without advice");
    let refused = Scripted::new().printed(typed.command);
    assert!(refused.is_err_and(|refused| refused.to_string().contains("--recommend")));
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
            .draft(Some(Belongs::None))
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

/// Break: count a link of an earlier step for none, or one pull request linked twice for two.
#[test]
fn what_may_make_the_owner_ask_back_is_hinted() {
    let hints = |act: &[&str], why: &str| {
        Hint::of(&Details {
            task: None,
            step: "Drawn.".to_owned(),
            why: why.to_owned(),
            act: act.iter().map(|&step| step.to_owned()).collect(),
            because: "It is cheaper.".to_owned(),
            choices: Vec::new(),
            takes: "one press".to_owned(),
            by: None,
            undo: "Until it prints.".to_owned(),
            holds: Vec::new(),
            his: None,
        })
    };
    let menu = "Open https://github.com/ada/menu/pull/1";
    let card = "Merge https://github.com/ada/menu/pull/2";
    assert_eq!(hints(&[menu, "Approve", menu], "The printer waits."), []);
    let read = hints(&["Say yes.", "With a no: read the draft."], "The printer waits.");
    assert_eq!(read, [Hint::Unlinked(2)]);
    assert_eq!(hints(&[menu, card], "The printer waits."), [Hint::Several(2)]);
    assert_eq!(hints(&["Say yes."], "The reason is in the chat."), [Hint::Elsewhere]);
}

/// Break: count another item as somebody who waits, and its writer doesn't learn that no member gets the answer.
#[test]
fn an_item_that_names_nobody_who_waits_is_written_with_a_hint() {
    let hinted = |holds: &[&str]| {
        let mut given: Vec<&str> = WHOLE.to_vec();
        let at = given
            .iter()
            .position(|option| *option == "--holds")
            .expect("whom it holds");
        given.drain(at..at + 2);
        given.extend(holds.iter().flat_map(|hold| ["--holds", hold]));
        let typed = Typed::try_parse_from(["wait", "edit", "4"].iter().chain(&given)).expect("an edit");
        let WaitCommand::Edit(edit) = typed.command else {
            panic!("no edit: {holds:?}");
        };
        let details = edit
            .details
            .draft(Some(Belongs::None))
            .over(None, &"yes".parse().expect("an answer"));
        let item = Item {
            details: Some(details.expect("whole details")),
            ..item(4, None)
        };
        let add = ["wait", "add", "Merge the menu.", "--recommend", "yes"];
        [&add[..], &["wait", "edit", "4"]].map(|command| {
            let typed = Typed::try_parse_from(command).expect("a command");
            let printed = Scripted::new().then(&item).printed(typed.command);
            printed
                .expect("an answer")
                .1
                .contains("hint: it names nobody who waits for the answer")
        })
    };
    for (holds, hint) in [
        (&[][..], true),
        (&["3"], true),
        (&["ada"], false),
        (&["3", "T-0001/Menu"], false),
    ] {
        assert_eq!(hinted(holds), [hint; 2], "{holds:?}");
    }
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
        (edit.details, edit.row.map(|row| row.to_string()))
    };
    let why = Draft {
        why: Some("The printer left.".to_owned()),
        ..Draft::default()
    };
    assert_eq!(edited(&["--why", "The printer left."]), (why, None));
    let free = Draft {
        holds: Some(Vec::new()),
        ..Draft::default()
    };
    assert_eq!(edited(&["--holds-nothing"]), (free, None));
    let menu = Draft {
        task: Some(Belongs::Task("T-0001".parse().expect("a task"))),
        ..Draft::default()
    };
    assert_eq!(edited(&["--task", "T-0001/Menu"]), (menu, Some("Menu".to_owned())));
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

/// The act `options` ask the daemon for on an item about `link`; else why none.
fn asked_act(link: &[&str], options: &[&str]) -> Result<Option<Act>, String> {
    let add = ["wait", "add", "Go on.", "--recommend", "yes"];
    let typed = Typed::try_parse_from(add.iter().chain(link).chain(options)).map_err(|e| e.to_string())?;
    let daemon = Scripted::new().then(&item(4, None));
    let (code, _) = daemon.printed(typed.command).map_err(|e| e.reason().to_owned())?;
    assert_eq!(code, ExitCode::SUCCESS);
    Ok(daemon.asked::<AddRoute>(0).0.button)
}

/// Break: take the merge for the approval too, and the owner approves what he only merges.
#[test]
fn a_button_is_named_by_one_word_and_read_from_github() {
    let (pr, run) = (["--pr", PR], ["--run", RUN]);
    let does = |link: &[&str], options: &[&str]| asked_act(link, options).expect("an act").expect("a button");
    let approves = |act| match act {
        Act::Merge { base, approves, .. } if base == "main" => approves,
        other => panic!("no merge into main: {other:?}"),
    };
    assert!(!approves(does(&pr, &["--button", "merge"])));
    assert!(approves(does(&pr, &["--button", "approve-and-merge"])));
    assert!(matches!(does(&pr, &["--button", "approve"]), Act::Approve { .. }));
    assert!(matches!(
        does(&run, &["--button", "rerun"]),
        Act::Rerun { attempt: 2, .. }
    ));
    let approved = does(&run, &["--button", "approve-run", "--environment", "staging"]);
    assert!(matches!(approved, Act::ApproveRun { environment, .. } if environment == "staging"));
    assert_eq!(asked_act(&pr, &[]), Ok(None));
}

/// A workflow's start is about no pull request and no run. Break: split an input at its last `=`, or keep the later of
/// two with one name.
#[test]
fn a_button_starts_a_workflow_with_its_inputs() {
    let start = ["--button", "start-workflow"];
    let workflow = [
        "--workflow",
        "https://github.com/ada/company/actions/workflows/roll.yml",
    ];
    let typed = |more: &[&str]| asked_act(&[], &[&start, &workflow, more].concat());
    let act = typed(&["--input", "network=testnet", "--input", "note=a=b", "--branch", "next"]);
    let inputs = [("network", "testnet"), ("note", "a=b")];
    let started = Act::StartWorkflow {
        repo: "ada/company".parse().expect("a repository"),
        workflow: "roll.yml".parse().expect("a workflow's file"),
        branch: "next".to_owned(),
        head: HEAD.parse().expect("a sha"),
        inputs: inputs.map(|(name, value)| (name.to_owned(), value.to_owned())).into(),
    };
    assert_eq!(act, Ok(Some(started)));

    let refused = |act: Result<Option<Act>, String>| act.expect_err("no such button");
    assert!(refused(typed(&["--input", "network=a", "--input", "network=b"])).contains("`network` twice"));
    assert!(refused(typed(&["--input", "network"])).contains("name=value"));
    assert!(refused(asked_act(&[], &start)).contains("--workflow <link>"));
    let elsewhere = ["--button", "merge", "--input", "network=a"];
    assert!(refused(asked_act(&["--pr", PR], &elsewhere)).contains("start-workflow"));
    let file = ["--button", "start-workflow", "--workflow", "roll.yml"];
    assert!(refused(asked_act(&[], &file)).contains("not a workflow's link"));
}

/// Break: drop the environment without a word, and its writer believes that it was taken.
#[test]
fn a_button_that_does_not_go_with_its_item_is_refused() {
    let (pr, run) = (["--pr", PR], ["--run", RUN]);
    let refused = |link: &[&str], options: &[&str]| asked_act(link, options).expect_err("no such button");
    assert!(refused(&run, &["--button", "merge"]).contains("--pr <link>"));
    assert!(refused(&[], &["--button", "approve"]).contains("--pr <link>"));
    assert!(refused(&pr, &["--button", "rerun"]).contains("--run <link>"));
    let staging = ["--environment", "staging"];
    assert!(refused(&pr, &["--button", "merge", "--environment", "staging"]).contains("approve-run"));
    assert!(refused(&run, &staging).contains("--button"));
}

/// Break: ask GitHub about nothing but the options, and an edit gives no button until the link is typed again.
#[test]
fn an_edit_gives_the_button_of_what_its_item_is_about() {
    let edited = |options: &[&str], daemon: Scripted| {
        let typed = Typed::try_parse_from(["wait", "edit", "4"].iter().chain(options)).expect("an edit");
        let (code, _) = daemon.printed(typed.command).expect("an answer");
        assert_eq!(code, ExitCode::SUCCESS);
        daemon
    };
    let listed = Scripted::new().then(&vec![item(3, None), item(4, Some(PR))]);
    let daemon = edited(&["--button", "merge"], listed.then(&item(4, Some(PR))));
    daemon.asked::<ListRoute>(0);
    let edit = daemon.asked::<EditRoute>(1).0;
    let merges = matches!(&edit.button, Some(Act::Merge { pr, .. }) if pr.to_string() == PR);
    assert!(merges && !edit.no_button, "{edit:?}");

    let daemon = edited(&["--no-button"], Scripted::new().then(&item(4, Some(PR))));
    let edit = daemon.asked::<EditRoute>(0).0;
    assert!(edit.no_button && edit.button.is_none(), "{edit:?}");
    let both = ["wait", "edit", "4", "--button", "merge", "--no-button"];
    assert!(Typed::try_parse_from(both).is_err());
}

/// Break: leave out what stops the button, and its manager waits for a press nobody can give.
#[test]
fn an_item_is_shown_with_what_its_button_does_now() {
    let show = |stopped| {
        let button = Seen { stopped }.act(&Wanted::Approve(PR.parse().expect("a PR")));
        let item = Item {
            button: Some(button.expect("an act")),
            ..item(4, Some(PR))
        };
        let mut out = Vec::new();
        let shown = WaitCommand::Show(WaitShow { n: 4 });
        let daemon = Scripted::new().then(&vec![item]);
        let code = shown.answer(&daemon, &Build::compiled(), &Seen { stopped }, &mut out);
        assert_eq!(code, Ok(ExitCode::SUCCESS));
        String::from_utf8(out).expect("UTF-8")
    };
    let open = format!(
        "\nbutton: Approve\n  Pull request: {PR}\n  Commit: {HEAD}\n  What it does: The site gets it.\n  \
         to read: checks still running\n"
    );
    assert!(show(None).ends_with(&open), "{}", show(None));
    let closed = show(Some("the pull request is at another commit"));
    assert!(
        closed.ends_with("\nbutton, closed now: the pull request is at another commit\n"),
        "{closed}"
    );
}

/// Break: send an item that the list asks already as a new one.
#[test]
fn an_item_that_the_list_asks_already_is_joined() {
    let add = ["wait", "add", "Merge the menu.", "--recommend", "yes", "--same-as", "4"];
    let typed = Typed::try_parse_from(add).expect("an item to join");
    let daemon = Scripted::new().then(&item(4, None));
    let said =
        "nothing is added: item 4 of the owner's list asks it, and its answer goes to you too: Merge the menu.\n";
    assert_eq!(daemon.printed(typed.command), Ok((ExitCode::SUCCESS, said.to_owned())));
    assert_eq!(daemon.asked::<JoinRoute>(0).0, Join { n: 4, others: None });

    let both = add.into_iter().chain(["--unlike", "5"]);
    assert!(Typed::try_parse_from(both).is_err());
}
