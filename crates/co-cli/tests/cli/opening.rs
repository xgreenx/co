//! Whose requests those of the daemon count as while it runs a command in a member's place, and the rules that it lays into
//! a chat before what opens the chat's action.

use std::{
    error::Error,
    fs,
    process,
    slice,
    sync::Arc,
};

use co_cli::cmd::daemon::opening::{
    OwnSeat,
    WithOwnSeat,
    WithRules,
};
use co_core::{
    Build,
    Home,
    Refusal,
    daemon::Caller,
};
use co_messages::{
    answer::Identify,
    envelope::Asking,
};
use co_session::shown::ShownCall;
use co_store::{
    action::Action,
    roster::Roster,
};
use co_sys::Process;
use co_watch::conversations::exchange::{
    Came,
    Opened,
    Opens,
};

use crate::exchanged::{
    Case,
    DEV,
    Outcome,
    RUNS,
};

/// Knows nobody.
struct Nobody;

impl Identify for Nobody {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        Err(Refusal::new("nobody"))
    }
}

/// Breaks: take any other process for the member, or one that has the daemon's pid after it; or leave the member the seat
/// once the command is over.
#[test]
fn the_daemon_asks_as_a_member_only_while_it_runs_their_command()
-> Result<(), Box<dyn Error>> {
    let seat = OwnSeat::default();
    let named = WithOwnSeat {
        seat: seat.clone(),
        others: Arc::new(Nobody),
    };
    let pid = process::id().cast_signed();
    let version = Process(pid).version().ok_or("this process runs")?;
    let own = Caller {
        pid,
        pid_version: version,
    };
    let later = Caller {
        pid,
        pid_version: version.wrapping_add(1),
    };
    let above = Caller {
        pid: 1,
        pid_version: version,
    };
    let asking = Asking {
        name: "dry-peer".parse()?,
        member: "local_peer".parse()?,
        session: "local_peer".parse()?,
    };
    let roster = Roster::default();
    assert!(named.asking(&own).is_err());
    seat.during(asking.clone(), "c-1".to_owned(), || {
        assert_eq!(named.asking(&own).ok(), Some(asking.clone()));
        assert_eq!(named.conversation(&own, &roster).as_deref(), Some("c-1"));
        for other in [&later, &above] {
            assert!(named.asking(other).is_err());
            assert_eq!(named.conversation(other, &roster), None);
        }
    });
    assert!(named.asking(&own).is_err());
    assert_eq!(named.conversation(&own, &roster), None);
    Ok(())
}

/// Opens each action with these calls.
struct Gives(Vec<ShownCall>);

impl Opens for Gives {
    fn opens(&self, _: Came<'_>) -> Result<Opened<'_>, Refusal> {
        Ok(Opened {
            calls: self.0.clone(),
            ..Opened::nothing()
        })
    }
}

/// How a review is done, at its take, and the rules of Rust for developers.
const RULES: &str = r#"
[[rule]]
name = "rust"
roles = ["developer"]
when = ["rust"]
say = { live = true, line = "The rules:", file = "~/rust/SKILL.md" }

[[rule]]
name = "review"
when = [{ call = 'co pr take' }]
say = { live = true, line = "How:", file = ["~/how/a.md", "~/how/b.md"] }

[[rule]]
name = "plain"
when = [{ call = 'co pr take' }]
say = { live = true, line = "No file." }
"#;

impl Case {
    /// What lies in the chat of the member that comes to `action`, which `calls` open: each command with what it printed. The
    /// chat holds it from then on.
    fn lays(&self, action: &str, calls: &[ShownCall]) -> Outcome<Vec<ShownCall>> {
        let opens = WithRules {
            opens: Gives(calls.to_vec()),
            store: Arc::clone(self.folder.shared()),
            build: Build::at(self.home.path()),
            home: Home::at(self.home.path()),
        };
        let action: Action = action.parse()?;
        let Opened { calls, lands } = opens.opens(Came {
            session: DEV,
            conversation: RUNS,
            folder: "/work/dev",
            action: &action,
        })?;
        lands(1)?;
        Ok(calls)
    }
}

/// A company whose table is [`RULES`], with their files.
fn with_rules() -> Outcome<Case> {
    let case = Case::open()?;
    let home = case.home.path();
    fs::write(home.join("triggers.toml"), RULES)?;
    for (file, text) in [
        ("rust/SKILL.md", "No unwrap.\n"),
        ("how/a.md", "First.\n"),
        ("how/b.md", "Second.\n"),
    ] {
        let file = home.join(file);
        fs::create_dir_all(file.parent().ok_or("a folder")?)?;
        fs::write(file, text)?;
    }
    Ok(case)
}

fn shown(command: &str, printed: &str) -> ShownCall {
    ShownCall {
        command: command.to_owned(),
        printed: printed.to_owned(),
    }
}

/// Breaks: lay the texts behind the review; lay those of Rust where the change has none; lay them again in a conversation that
/// holds them; or lay them where the review was not opened, and the chat is told that its take was run.
#[test]
fn a_review_lies_behind_the_rules_that_its_reader_works_by() -> Outcome {
    let review = "developer/review/xgreenx/co#7";
    let how = shown("cat ~/how/a.md ~/how/b.md", "First.\nSecond.\n");
    let rust = shown("cat ~/rust/SKILL.md", "No unwrap.\n");
    let page = shown("co pr take 7", "diff --git a/a.ts b/a.ts\n");
    let code = shown("co pr take 7", "diff --git a/a.rs b/a.rs\n");

    let case = with_rules()?;
    assert_eq!(case.lays(review, &[])?, []);
    assert_eq!(
        case.lays(review, slice::from_ref(&page))?,
        [how.clone(), page.clone()]
    );
    assert_eq!(
        case.lays(review, slice::from_ref(&code))?,
        [rust.clone(), code.clone()]
    );
    assert_eq!(
        case.lays(review, slice::from_ref(&code))?,
        slice::from_ref(&code)
    );
    let fresh = with_rules()?;
    assert_eq!(
        fresh.lays(review, slice::from_ref(&code))?,
        [rust, how, code]
    );
    Ok(())
}

/// Breaks: read the files of no row, or lay the rules of Rust for each.
#[test]
fn a_row_of_rust_begins_with_its_rules() -> Outcome {
    let case = with_rules()?;
    let plan = "| row | owner | files | state |\n|---|---|---|---|\n\
                | **Page. one** | dry-developer | src/page.ts | open |\n\
                | **Core. two** | dry-developer | crates/core/src/** | open |\n";
    fs::write(case.folder.root().join(&case.task).join("plan.md"), plan)?;
    let row = |name: &str| format!("developer/work/{}/{name}", case.task);
    assert_eq!(case.lays(&row("Page"), &[])?, []);
    let rules = [shown("cat ~/rust/SKILL.md", "No unwrap.\n")];
    assert_eq!(case.lays(&row("Core"), &[])?, rules);
    assert_eq!(case.lays(&row("Core"), &[])?, []);
    Ok(())
}

/// Break: give up the review with its rules, and the chat reads nothing of either.
#[test]
fn a_review_is_opened_where_the_rules_do_not_read() -> Outcome {
    let case = Case::open()?;
    let code = [shown("co pr take 7", "diff --git a/a.rs b/a.rs\n")];
    assert_eq!(case.lays("developer/review/xgreenx/co#7", &code)?, code);
    Ok(())
}
