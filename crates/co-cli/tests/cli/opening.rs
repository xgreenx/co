//! What the daemon opens for the chat of a reader, whose requests its own count as meanwhile, and the rules that it lays into
//! a chat before what opens the chat's action.

use std::{
    error::Error,
    fs,
    process,
    slice,
    sync::{
        Arc,
        atomic::{
            AtomicUsize,
            Ordering,
        },
    },
};

use co_cli::cmd::daemon::opening::{
    OwnSeat,
    Reader,
    TakesReviews,
    WithOwnSeat,
    WithRules,
};
use co_core::{
    Build,
    ChangeName,
    Env,
    Home,
    Refusal,
    daemon::Caller,
};
use co_messages::{
    answer::Identify,
    envelope::Asking,
    messages::record::{
        Record,
        Sent,
    },
    msg::runs::Runs,
};
use co_session::shown::ShownCall;
use co_store::{
    action::Action,
    roster::{
        Began,
        Change,
        Holds,
        Roster,
    },
    settings::Settings,
};
use co_sys::Process;
use co_watch::conversations::exchange::{
    Came,
    LaidCalls,
    Opened,
    Opens,
};

use crate::{
    exchanged::{
        BEGAN,
        Case,
        DEV,
        Outcome,
        RUNS,
    },
    hearing::Company,
};

/// The author of the change that is reviewed.
const PEER: &str = "local_peer";
/// When the seat of its review was taken.
const TOOK: &str = "2026-01-01T08:00:00+00:00";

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

impl Case {
    /// The daemon's own opener over the case, whose member has the seat of the review of `change`.
    fn opener(&self, change: &ChangeName) -> Outcome<TakesReviews> {
        self.has_seats_of(change, PEER, &[TOOK.parse()?])?;
        let seats = self.seat_takes()?;
        let build = Build::at(self.folder.suite().root().join("settings"));
        let env = [("HOME", self.home.path()), ("CO_STORE", self.folder.root())];
        let env = env.map(|(name, value)| (name.into(), value.into()));
        Ok(TakesReviews {
            runs: Runs {
                room: Arc::clone(&self.room),
                staff: Arc::clone(&self.staff),
                seats: Arc::new(seats.clone()),
                settings: Settings::of(&build)?,
                turn: Arc::default(),
            },
            seats,
            reader: Reader {
                store: Arc::clone(self.folder.shared()),
                build,
                env: Env(env.into_iter().collect()),
            },
            seat: OwnSeat::default(),
        })
    }
}

/// What the member's chat comes to.
trait Comes {
    /// The member's chat in its conversation.
    fn comes(&self) -> Came<'_>;
}

impl Comes for Action {
    fn comes(&self) -> Came<'_> {
        Came {
            session: DEV,
            conversation: RUNS,
            folder: "/work/dev",
            action: self,
        }
    }
}

/// Breaks: leave out the asks that wait at the review; or count an opening that was not laid as the reader's first take, or
/// one that was laid as none.
#[test]
fn a_review_is_opened_with_its_asks_and_costs_its_reader_no_time() -> Outcome {
    let case = Case::open()?;
    let change: ChangeName = "C-0001".parse()?;
    let action = Action::review("developer", change.clone());
    case.logs(Change::Began(Began {
        at: BEGAN.parse()?,
        session: DEV.to_owned(),
        conversation: RUNS.to_owned(),
        empty: true,
    }))?;
    case.logs(Change::Holds(Holds {
        at: BEGAN.parse()?,
        session: DEV.to_owned(),
        conversation: RUNS.to_owned(),
        actions: vec![action.clone()],
        begun: true,
        given: vec![action.clone()],
    }))?;
    let opener = case.opener(&change)?;
    let id = case.room.read(|mailroom| mailroom.next_id());
    let ask = Sent {
        id,
        asks_back: true,
        ..Company::sent(PEER, "Does the page need a title?").at_piece(&action)
    };
    case.room.add(vec![Record::Sent(ask)])?;
    opener.runs.tell()?;
    assert_eq!(case.room.mark_read(DEV, &[id], BEGAN.parse()?)?, [id]);

    let asking = Asking {
        name: "dry-developer".parse()?,
        member: DEV.parse()?,
        session: DEV.parse()?,
    };
    let takes = || {
        let taken = opener
            .seats
            .take(&asking, &RUNS.to_owned(), Some(change.clone()));
        taken.map(|taken| taken.said).map_err(|why| why.to_string())
    };
    let opened = opener.opens(action.comes())?;
    let [call] = &opened.calls[..] else {
        return Err(format!("{:?}", opened.calls).into());
    };
    assert_eq!(call.command, "co change take C-0001");
    assert!(
        call.printed.contains("Does the page need a title?"),
        "{}",
        call.printed
    );
    drop(opened);

    let longer = Ok(format!("{change} stays yours."));
    let first = opener.opens(action.comes())?;
    assert!(
        !first.calls[0].printed.contains("stays yours"),
        "nothing was laid before: {}",
        first.calls[0].printed
    );
    opener.lands(action.comes(), &first.laid())?;
    assert_eq!(takes(), longer, "it stands there");
    assert!(takes().is_err(), "it is asked once");
    Ok(())
}

/// Break: lay a review into a conversation that knows other work, though its chat goes on with it in another one.
#[test]
fn a_review_that_goes_on_elsewhere_is_not_opened() -> Outcome {
    let case = Case::open()?;
    case.runs()?;
    let change: ChangeName = "C-0001".parse()?;
    let action = Action::review("developer", change.clone());
    let opener = case.opener(&change)?;
    let Err(why) = opener.opens(action.comes()) else {
        return Err("it is opened".into());
    };
    assert!(
        why.to_string().ends_with("goes on in another conversation"),
        "{why}"
    );
    Ok(())
}

/// Opens each action with these calls, and counts how often they were written down.
#[derive(Default)]
struct Gives {
    calls: Vec<ShownCall>,
    landed: AtomicUsize,
}

impl Opens for Gives {
    fn opens(&self, _: Came<'_>) -> Result<Opened, Refusal> {
        Ok(Opened {
            calls: self.calls.clone(),
            ..Opened::default()
        })
    }

    fn lands(&self, _: Came<'_>, _: &LaidCalls) -> Result<(), Refusal> {
        self.landed.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

/// What is laid in a chat whose transcript has one byte then.
trait Laid {
    fn laid(&self) -> LaidCalls;
}

impl Laid for Opened {
    fn laid(&self) -> LaidCalls {
        LaidCalls {
            marks: self.marks.clone(),
            length: 1,
        }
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
        let opens = self.behind_rules(calls);
        let action: Action = action.parse()?;
        let opened = opens.opens(action.comes())?;
        opens.lands(action.comes(), &opened.laid())?;
        Ok(opened.calls)
    }

    /// Opens each action with `calls` behind its rules.
    fn behind_rules(&self, calls: &[ShownCall]) -> WithRules<Gives> {
        WithRules {
            opens: Gives {
                calls: calls.to_vec(),
                ..Gives::default()
            },
            store: Arc::clone(self.folder.shared()),
            build: Build::at(self.home.path()),
            home: Home::at(self.home.path()),
        }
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

/// Breaks: write the marks of the rules first, and one that does not write leaves out that the chat holds its review; or
/// stop at that one, and the chat reads the other rules again.
#[test]
fn a_review_is_written_down_where_a_rule_s_mark_does_not_write() -> Outcome {
    let case = with_rules()?;
    let action: Action = "developer/review/xgreenx/co#7".parse()?;
    let opens = case.behind_rules(&[shown("co pr take 7", "diff --git a/a.rs b/a.rs\n")]);
    let mut laid = opens.opens(action.comes())?.laid();
    // No file can have this name.
    laid.marks.rules.insert(0, "x".repeat(300));
    opens.lands(action.comes(), &laid)?;
    assert_eq!(opens.opens.landed.load(Ordering::Relaxed), 1);
    assert_eq!(opens.opens(action.comes())?.calls.len(), 1);
    Ok(())
}
