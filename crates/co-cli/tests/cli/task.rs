//! `co task move`, `co task repos`, `co task new` and `co task show` as `co` takes them on its command line: what each
//! writes and prints, and who may run it.

use std::{
    ffi::OsStr,
    fs,
    process::Command,
};

use co_core::{
    Body,
    Repo,
    daemon::Request,
};
use co_fixtures::tasks::{
    REPO,
    TaskFolder,
    repositories,
    session,
};
use co_messages::queue::Item;
use co_store::{
    log::LogRow as _,
    roster::{
        Change,
        FOLDER,
    },
    store::StoreError,
    task::Tasks,
};
use serde::{
    Serialize,
    de::IgnoredAny,
};
use tempfile::TempDir;

use crate::{
    ran::{
        Ran,
        short_home,
    },
    stand_in::{
        Answer,
        StandIn,
    },
};

/// A second repo the staffed task does not hold.
const SECOND: &str = "acme/infra";

/// co-fixtures' staffed task, whose developer manages nothing, and a home short enough for the daemon's socket under it.
struct Case {
    folder: TaskFolder,
    home: TempDir,
    staffed: String,
}

impl Case {
    fn new() -> Case {
        let case = Case::alone();
        case.daemon();
        case
    }

    /// The same beside no daemon.
    fn alone() -> Case {
        let folder = TaskFolder::open();
        let staffed = folder.staffed().id;
        let home = short_home();
        Case {
            folder,
            home,
            staffed,
        }
    }

    /// A daemon at the store's socket that names an empty queue to every caller, for as long as the test runs.
    fn daemon(&self) {
        self.answers(|_| Answer::of(&Vec::<Item>::new()));
    }

    /// A daemon there that answers a route as `reply` says.
    fn answers(&self, reply: impl Fn(&str) -> Answer + Send + 'static) {
        let stand_in = StandIn {
            home: self.home.path(),
            tasks: self.folder.root(),
        };
        stand_in.serve(move |asked: Request<IgnoredAny>| reply(&asked.route));
    }

    /// `co task repos <staffed task> <action> <repos>` run by the member `local_<key>`.
    fn repos(&self, key: &str, action: &str, repos: &[&str]) -> Ran {
        self.co(
            key,
            &["task", "repos", self.staffed.as_str(), action],
            repos,
        )
    }

    /// How many tasks the store holds.
    fn count(&self) -> usize {
        self.folder.store().tasks().expect("the tasks").tasks.len()
    }

    /// `co <command> <args>` run by the member `local_<key>`.
    fn co<S: AsRef<OsStr>>(&self, key: &str, command: &[&str], args: &[S]) -> Ran {
        Ran::of(
            Command::new(env!("CARGO_BIN_EXE_co"))
                .args(command)
                .args(args)
                .env_clear()
                .env("HOME", self.home.path())
                .env("CO_STORE", self.folder.root())
                .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{key}"))
                .env("CLAUDE_CODE_SESSION_ID", format!("claude-{key}")),
        )
    }

    /// `session` hired onto the staff as the developer `name`, in the place of whoever had the name.
    fn hire(&self, session: &str, name: &str) {
        let hired = Change::Hired {
            at: "2026-12-17T10:00:00+00:00".parse().expect("a moment"),
            session: session.to_owned(),
            name: name.to_owned(),
            role: "developer".to_owned(),
            harness: "claude".to_owned(),
        };
        let line = hired.line().expect("a roster line");
        self.folder
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))
            .expect("hired");
    }

    /// The staffed task's repos as the store folds them now.
    fn held(&self) -> Vec<Repo> {
        self.folder
            .store()
            .load(&self.staffed)
            .expect("the task")
            .repos
    }
}

/// Breaks: let `on` go without a decision; take `--by` with `off`; print the setting asked for, not the one that stands.
#[test]
fn a_member_has_the_owner_asked_about_each_merge() {
    let case = Case::new();
    let merges = |key: &str, args: &[&str]| {
        case.co(key, &["task", "merges", case.staffed.as_str()], args)
    };
    let asked = merges("developer", &["off"]);
    let says = format!("{}: the owner is asked about each merge\n", case.staffed);
    assert_eq!((asked.code, asked.out), (Some(0), says), "{}", asked.err);

    let bare = merges("manager", &["on"]);
    assert_eq!(bare.code, Some(2), "{}", bare.err);
    let both = merges("manager", &["off", "--by", "P-0001"]);
    assert_eq!(
        (both.code, both.err.as_str()),
        (Some(1), "co: --by goes with on alone\n")
    );
    let unknown = merges("manager", &["on", "--by", "P-0001"]);
    assert!(
        unknown.err.contains("is no decision of the ledger"),
        "{}",
        unknown.err
    );
    let task = case.folder.store().load(&case.staffed).expect("the task");
    assert_eq!(task.without_owner, Some(false));
}

/// test_task.py's repos add and remove, through the command line: each run prints the task's repos after it, and the
/// store folds the same. Break: print the repos the command named, and the add's line lacks the intake repo.
#[test]
fn the_manager_adds_a_repo_and_takes_it_off() {
    let case = Case::new();

    let added = case.repos("manager", "add", &[SECOND]);
    assert_eq!(
        (added.code, added.err.as_str()),
        (Some(0), ""),
        "{}",
        added.err
    );
    assert_eq!(
        added.out,
        format!("{} repos: {REPO}, {SECOND}\n", case.staffed)
    );
    assert_eq!(case.held(), repositories(&[REPO, SECOND]));

    let removed = case.repos("manager", "remove", &[SECOND]);
    assert_eq!(
        (removed.code, removed.err.as_str()),
        (Some(0), ""),
        "{}",
        removed.err
    );
    assert_eq!(removed.out, format!("{} repos: {REPO}\n", case.staffed));
    assert_eq!(case.held(), repositories(&[REPO]));
}

/// Break: write what the other command says, or leave it off the task's screen.
#[test]
fn a_task_s_screen_says_whether_a_chat_hears_of_it() {
    let case = Case::new();
    let screen = || case.co("manager", &["task", "show"], &[&case.staffed]).out;
    assert!(!screen().contains("in a chat"), "{}", screen());
    for (command, said) in [("release", "released"), ("keep-back", "kept back")] {
        let ran = case.co("team-lead", &["task", command], &[&case.staffed]);
        assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.err);
        assert_eq!(ran.out, format!("{} is {said}\n", case.staffed));
        assert!(
            screen().contains(&format!("\nin a chat: {said}\n")),
            "{}",
            screen()
        );
    }
}

/// Breaks: let any member answer; take it for a task that is closed; drop the reason; or take a blank one or
/// one with a credential.
#[test]
fn a_lead_says_whether_a_task_is_still_needed() {
    let case = Case::new();
    let says =
        |key: &str, args: &[&str]| case.co(key, &["task", "needed", &case.staffed], args);
    let other = says("developer", &["--unsure"]);
    assert_eq!(
        (other.code, other.out.as_str()),
        (Some(1), ""),
        "{}",
        other.err
    );
    assert!(other.err.contains("says whether"), "{}", other.err);
    assert_eq!(says("team-lead", &[]).code, Some(2));
    let key = format!("ghp_{}", "a1B2c3D4e5F6".repeat(3));
    for (because, why) in [(" ", "say why"), (key.as_str(), "credential")] {
        let refused = says("team-lead", &["--because", because]);
        assert!(
            refused.code == Some(1) && refused.err.contains(why),
            "{}",
            refused.err
        );
    }

    let unsure = says("team-lead", &["--unsure"]);
    assert_eq!(
        (unsure.code, unsure.err.as_str()),
        (Some(0), ""),
        "{}",
        unsure.err
    );
    let needed = says("team-lead", &["--because", "the row Menu asks for it"]);
    assert_eq!(needed.out, format!("{} is needed\n", case.staffed));
    let task = case.folder.store().load(&case.staffed).expect("the task");
    let said = task.events.iter().filter_map(|event| match &event.body {
        Body::Needed(needed) => Some(needed.because.as_deref()),
        _ => None,
    });
    assert_eq!(
        said.collect::<Vec<_>>(),
        [None, Some("the row Menu asks for it")]
    );
}

/// Breaks: let any member name a task; take a blank title, one of two lines or one for a closed task; or leave the title that
/// it was opened with.
#[test]
fn a_lead_gives_a_task_another_title() {
    let case = Case::new();
    let names = |key: &str, title: &str| {
        case.co(key, &["task", "title", &case.staffed], &[title])
    };
    let other = names("developer", "Buy seeds");
    assert_eq!(
        (other.code, other.out.as_str()),
        (Some(1), ""),
        "{}",
        other.err
    );
    for title in [" ", "Buy\nseeds"] {
        let refused = names("team-lead", title);
        assert!(
            refused.code == Some(1) && refused.err.contains("one line of words"),
            "{}",
            refused.err
        );
    }
    let named = names("team-lead", "Buy seeds");
    assert_eq!(
        named.out,
        format!("{}: Buy seeds\n", case.staffed),
        "{}",
        named.err
    );
    let title = || {
        case.folder
            .store()
            .load(&case.staffed)
            .expect("the task")
            .title
    };
    assert_eq!(title(), "Buy seeds");
}

/// A task with no repo is refused before co runs. Break: drop `required` from `--repo`, and the run reaches the pin
/// check.
#[test]
fn a_task_with_no_repo_opens_none() {
    let case = Case::new();
    let before = case.count();

    let repoless = case.co(
        "manager",
        &["task", "new", "Postcards", "--pin", &"0".repeat(40)],
        &[] as &[&str],
    );

    assert_eq!(repoless.code, Some(2));
    assert_eq!(case.count(), before);
}

/// A task with no goal, or an empty one, is refused before co reads anything, and the refusal prints the command again
/// with a place for it. Breaks: take the goal after the pin, and the run reaches the pin check; or let the title stand for
/// a goal that is left out.
#[test]
fn a_task_with_no_goal_is_given_its_command_back() {
    let case = Case::new();
    let before = case.count();
    let pin = "0".repeat(40);
    let again =
        format!("`co task new Postcards --repo acme/cards --pin {pin} --goal \"<…>\"`");
    let typed = [
        "task",
        "new",
        "Postcards",
        "--repo",
        "acme/cards",
        "--pin",
        &pin,
    ];

    for goal in [&[][..], &["--goal", " "][..]] {
        let goalless = case.co("manager", &[&typed[..], goal].concat(), &[] as &[&str]);

        assert_eq!(goalless.code, Some(1), "{goal:?}: {}", goalless.err);
        assert!(goalless.err.contains(&again), "{goal:?}: {}", goalless.err);
    }
    assert_eq!(case.count(), before);
}

/// What the daemon says of an order, in the fields of its route.
#[derive(Serialize)]
struct Ordered {
    text: &'static str,
    untold: Option<&'static str>,
}

/// The daemon's page and orders are printed as they come, and what it could not tell beside them. The page of a task that
/// stays with its members is not taken from it. Breaks, each in turn: read the store first; drop what is untold; ask for
/// each page.
#[test]
fn the_daemon_s_page_and_orders_are_printed() {
    let case = Case::alone();
    case.folder
        .create_up_to("T-0008", "Sealed", &session("local_manager"));
    case.answers(|route| match route {
        "tasks.page" => Answer::of(&"the kept page\n"),
        "tasks.order" => Answer::of(&Ordered {
            text: "the kept order\n",
            untold: Some("as GitHub stood 7 min ago"),
        }),
        _ => Answer::of(&Vec::<Item>::new()),
    });
    let page = case.co("developer", &["task", "show"], &[&case.staffed]);
    assert_eq!(
        (page.code, page.out.as_str()),
        (Some(0), "the kept page\n"),
        "{}",
        page.err
    );
    let order = case.co("developer", &["order"], &["--all"]);
    assert_eq!(
        (order.code, order.out.as_str()),
        (Some(0), "the kept order\n")
    );
    assert_eq!(order.err, "co order: as GitHub stood 7 min ago\n");
    let sealed = case.co("manager", &["task", "show"], &["T-0008"]);
    assert!(
        sealed.out.starts_with("T-0008  intake  Sealed\n"),
        "{}",
        sealed.out
    );
}

/// Without a daemon, or with one that has no such route, both commands read the store themselves. Break: end with the
/// daemon's word.
#[test]
fn both_commands_read_the_store_where_no_daemon_answers() {
    let case = Case::alone();
    let read = || {
        let page = case.co("developer", &["task", "show"], &[&case.staffed]);
        let order = case.co("developer", &["order"], &[] as &[&str]);
        assert_eq!(
            (page.code, order.code),
            (Some(0), Some(0)),
            "{}{}",
            page.err,
            order.err
        );
        (page.out, order.out)
    };
    let alone = read();
    assert!(
        alone.0.starts_with(&case.staffed) && alone.1.contains(&case.staffed),
        "{alone:?}"
    );
    case.answers(|route| Answer::refused(&format!("no route {route}")));
    assert_eq!(read(), alone);
}

/// The build's `notes.toml` holds T-0008 as a task whose texts stay with its members, and the daemon gives its order
/// without a word of it. Breaks: give its members the daemon's answer; or give its words to somebody else.
#[test]
fn the_order_of_a_task_that_stays_with_its_members_has_its_words_for_them_alone() {
    let case = Case::alone();
    case.folder
        .create_up_to("T-0008", "Sealed", &session("local_manager"));
    let plan = "| task | owner | state |\n|---|---|---|\n| Vault: its door | free (developer) | open |\n";
    fs::write(case.folder.root().join("T-0008/plan.md"), plan).expect("a plan");
    let words = |name: &str, args: &[&str]| {
        let order = case.co(name, &["order"], args);
        assert_eq!(order.code, Some(0), "{}", order.err);
        let mut lines = order.out.lines().filter(|line| line.starts_with("T-0008"));
        lines.any(|line| line.contains("Vault") || line.contains("Sealed"))
    };
    for args in [&["T-0008"] as &[&str], &["--all"], &[]] {
        assert!(words("manager", args), "{args:?}");
        assert!(!words("developer", args), "{args:?}");
    }
    case.answers(|route| match route {
        "tasks.order" => Answer::of(&Ordered {
            text: "the kept order\n",
            untold: None,
        }),
        _ => Answer::of(&Vec::<Item>::new()),
    });
    assert!(words("manager", &["T-0008"]));
    let told = case.co("developer", &["order"], &["T-0008"]);
    assert_eq!(told.out, "the kept order\n");
}

/// The build's `notes.toml` holds T-0008 as a task whose texts stay with its members. Break: show it to any caller,
/// or to a member another session replaced on the staff.
#[test]
fn a_task_that_stays_with_its_members_shows_to_them_alone() {
    let case = Case::new();
    let manager = session("local_manager");
    case.folder.create_up_to("T-0008", "Sealed", &manager);

    let refused = case.co("developer", &["task", "show"], &["T-0008"]);
    assert_eq!(
        (refused.code, refused.err.as_str(), refused.out.as_str()),
        (
            Some(1),
            "co: co task show: T-0008 stays with its members\n",
            ""
        )
    );
    let summary = |member| case.co(member, &["summary"], &["T-0008", "Vault"]).err;
    let refused = "co: co summary: T-0008 stays with its members\n";
    assert_eq!(summary("developer"), refused);
    assert_ne!(summary("manager"), refused);
    let shown = case.co("manager", &["task", "show"], &["T-0008"]);
    assert_eq!(shown.code, Some(0), "{}", shown.err);
    assert!(
        shown.out.starts_with("T-0008  intake  Sealed\n"),
        "{}",
        shown.out
    );

    case.hire("local_manager", "boss");
    case.hire("local_heir", "boss");
    let left = case.co("manager", &["task", "show"], &["T-0008"]);
    assert_eq!(
        (left.code, left.err, left.out),
        (refused.code, refused.err, refused.out)
    );
}
