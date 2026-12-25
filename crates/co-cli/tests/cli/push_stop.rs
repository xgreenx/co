//! `co push-stop`, which the git shim asks before a push: a push of a request or of a member's one row that the owner's
//! stop holds is refused; one it lets go on, one it cannot place, and every other git command go.

use std::fs;
use std::path::PathBuf;
use std::process::{Command, Output};

use co_cli::NO;
use co_core::{At, PrRow};
use co_fixtures::Program as _;
use co_fixtures::github::Repo;
use co_fixtures::tasks::{TaskFolder, linked, pull, session};
use co_store::log::LogRow as _;
use co_store::roster::{Change, FOLDER};
use co_store::store::{StoreError, Write};
use co_store::task::TaskFile;
use tempfile::TempDir;

/// The request of the branch `lights`.
const REQUEST: &str = "https://github.com/ada/engine/pull/7";

/// The request of the branch `spare`, linked for no row.
const SPARE: &str = "https://github.com/ada/engine/pull/8";

/// The request of the branch `brakes`, which one test links for `Brakes`.
const BRAKES: &str = "https://github.com/ada/engine/pull/9";

/// A company with two developers, a task whose plan gives ada `Brakes` and `Wheels` and grace `Lights`, the request
/// of `lights` linked for `Lights`, a clone of ada/engine, and a gh that knows that one request.
struct Case {
    folder: TaskFolder,
    home: TempDir,
    task: String,
}

impl Case {
    fn new() -> Case {
        let folder = TaskFolder::open();
        let task = folder.create("Engine", &session("local_manager")).id;
        let case = Case {
            folder,
            home: tempfile::tempdir().expect("a home"),
            task,
        };
        for name in ["ada", "grace"] {
            case.staff(Change::Hired {
                at: at(),
                session: format!("local_{name}"),
                name: name.to_owned(),
                role: "developer".to_owned(),
                harness: "claude".to_owned(),
            });
        }
        let plan = "| task | owner | after | points | feature | state |\n|---|---|---|---|---|---|\n\
                    | Brakes: its part | ada |  | 1 |  | open |\n\
                    | Wheels: its part | ada |  | 1 |  | open |\n\
                    | Lights: its part | grace |  | 1 |  | open |\n";
        let write = |write: &mut Write<'_>| {
            write.replace(
                &case.task,
                TaskFile::Plan,
                |_| Ok::<_, StoreError>(plan.to_owned()),
                "plan",
            )
        };
        case.folder.store().write(write).expect("a plan");
        let lead = session("local_manager");
        case.folder
            .append(&case.task, &lead, linked(REQUEST), None)
            .expect("a link");
        let row = PrRow {
            url: pull(REQUEST),
            row: "Lights".to_owned(),
            beside: Vec::new(),
        };
        case.folder
            .append(&case.task, &lead, row.into(), None)
            .expect("its row");
        case.folder
            .append(&case.task, &lead, linked(SPARE), None)
            .expect("a link");
        for folder in ["bin", "clone"] {
            fs::create_dir(case.path(folder)).expect("a folder");
        }
        let clone = case.path("clone");
        clone.init("lights");
        clone.run(&["remote", "add", "origin", "https://github.com/ada/engine.git"]);
        let gh = format!(
            "#!/bin/sh\ncase \"$*\" in\n*pulls*head=ada%3Alights*) echo '[{{\"html_url\":\"{REQUEST}\"}}]' ;;\n\
             *pulls*head=ada%3Aspare*) echo '[{{\"html_url\":\"{SPARE}\"}}]' ;;\n\
             *pulls*head=ada%3Abrakes*) echo '[{{\"html_url\":\"{BRAKES}\"}}]' ;;\n\
             *pulls*) echo '[]' ;;\n*) echo \"no stand-in for gh $*\" >&2; exit 1 ;;\nesac\n"
        );
        case.path("bin/gh").script(&gh).expect("the stand-in gh");
        case
    }

    fn path(&self, name: &str) -> PathBuf {
        self.home.path().join(name)
    }

    fn staff(&self, change: Change) {
        let line = change.line().expect("a line");
        self.folder
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line]))
            .expect("a write");
    }

    /// The owner stops all work but the rows `except` of the task.
    fn holds_but(&self, except: &[&str]) {
        self.staff(Change::Held {
            at: at(),
            entry: "0a1b2c3d-0000-4000-8000-000000000003".to_owned(),
            words: "stop all work but these".to_owned(),
            except: except.iter().map(|row| format!("{}/{row}", self.task)).collect(),
        });
    }

    /// `co push-stop -- <words>` by the member `name`, in the clone.
    fn ask(&self, name: &str, words: &[&str]) -> Output {
        let words = [&["push-stop", "--"], words].concat();
        self.command(name, &words).output().expect("co runs")
    }

    /// `co <words>` by the member `name`, in the clone.
    fn command(&self, name: &str, words: &[&str]) -> Command {
        let path = std::env::var("PATH").expect("a PATH");
        let mut co = Command::new(env!("CARGO_BIN_EXE_co"));
        co.args(words)
            .current_dir(self.path("clone"))
            .env_clear()
            .env("PATH", format!("{}:{path}", self.path("bin").display()))
            .env("HOME", self.home.path())
            .env("CO_STORE", self.folder.root())
            .env("CLAUDE_CODE_HOST_SESSION_ID", format!("local_{name}"));
        co
    }

    /// The words of standard error where `co push-stop` let the push go.
    #[track_caller]
    fn goes(&self, name: &str, words: &[&str]) -> String {
        let asked = self.ask(name, words);
        let said = String::from_utf8(asked.stderr).expect("text");
        assert!(asked.status.success(), "{words:?}: {said}");
        said
    }

    /// The words of the refusal.
    #[track_caller]
    fn refused(&self, name: &str, words: &[&str]) -> String {
        let asked = self.ask(name, words);
        let said = String::from_utf8(asked.stderr).expect("text");
        assert_eq!(asked.status.code(), Some(i32::from(NO)), "{words:?}: {said}");
        said
    }
}

fn at() -> At {
    "2026-12-17T10:00:00+00:00".parse().expect("a moment")
}

/// Break: let `held` answer none for a linked request.
#[test]
fn a_push_of_a_request_whose_rows_the_stop_holds_is_refused() {
    let case = Case::new();
    case.holds_but(&["Brakes"]);
    for words in [
        &["push"][..],
        &["push", "origin", "lights"],
        &["push", "-u", "origin", "HEAD:refs/heads/lights"],
    ] {
        let refused = case.refused("grace", words);
        assert!(refused.contains("nothing was sent"), "{refused}");
        assert!(
            refused.contains(&format!("{REQUEST} is for rows Lights of {}", case.task)),
            "{refused}"
        );
    }
}

/// Break: leave the stop out of `co git`, and git tries to send the branch.
#[test]
fn co_git_sends_no_push_that_the_stop_holds() {
    let case = Case::new();
    case.holds_but(&["Brakes"]);
    let mut words = vec!["git", "--", "push", "origin", "lights"];
    let asked = case.command("grace", &words).output().expect("co runs");
    let said = String::from_utf8(asked.stderr).expect("text");
    assert_eq!(asked.status.code(), Some(1), "{said}");
    assert!(said.starts_with("co: nothing was sent: "), "{said}");
    words[2..].copy_from_slice(&["branch", "--list", "lights"]);
    let asked = case.command("grace", &words).output().expect("co runs");
    assert_eq!(String::from_utf8(asked.stdout).expect("text").trim(), "* lights");
}

/// Break: answer none for a stop of every row.
#[test]
fn a_push_under_a_stop_of_all_work_is_refused() {
    let case = Case::new();
    case.holds_but(&[]);
    let refused = case.refused("grace", &["push", "origin", "lights"]);
    assert!(
        refused.contains(&format!("{REQUEST} is for rows Lights of {}", case.task)),
        "{refused}"
    );
}

/// Break: end the look at the first branch the stop cannot place.
#[test]
fn a_held_branch_is_refused_beside_one_the_stop_cannot_place() {
    let case = Case::new();
    case.holds_but(&["Brakes"]);
    let refused = case.refused("ada", &["push", "origin", "other", "lights"]);
    assert!(refused.contains(&format!("{REQUEST} is for rows Lights")), "{refused}");
}

/// Break: leave the way out off the refusal.
#[test]
fn a_push_of_a_request_linked_for_no_row_names_the_link_for_a_row_that_goes_on() {
    let case = Case::new();
    case.holds_but(&["Brakes"]);
    let refused = case.refused("ada", &["push", "origin", "spare"]);
    let way_out = format!("`co pr link {} {SPARE} --row Brakes`", case.task);
    assert!(refused.contains(&way_out), "{refused}");
}

/// The way out of a request for a held row and one that goes on is a request of its own for the one that goes on,
/// since a link of this one that drops the held row is refused. Break: name a link of this request, or leave the held
/// row or the way out off the refusal.
#[test]
fn a_push_of_a_request_for_a_held_row_and_one_that_goes_on_names_a_request_of_its_own() {
    let case = Case::new();
    case.holds_but(&["Brakes"]);
    let lead = session("local_manager");
    let rows = PrRow {
        url: pull(REQUEST),
        row: "Lights".to_owned(),
        beside: vec!["Brakes".to_owned()],
    };
    case.folder
        .append(&case.task, &lead, rows.into(), None)
        .expect("its rows");
    let refused = case.refused("grace", &["push", "origin", "lights"]);
    let way_out = format!(
        "; Lights waits, and this request with it: push the work of Brakes on a branch of its own and link its \
         request for it alone: `co pr link {} <its request> --row Brakes`",
        case.task
    );
    assert!(refused.contains(&way_out), "{refused}");
    assert!(
        !refused.contains(&format!("co pr link {} {REQUEST}", case.task)),
        "{refused}"
    );

    case.folder
        .append(&case.task, &lead, linked(BRAKES), None)
        .expect("a link");
    let row = PrRow {
        url: pull(BRAKES),
        row: "Brakes".to_owned(),
        beside: Vec::new(),
    };
    case.folder
        .append(&case.task, &lead, row.into(), None)
        .expect("its row");
    case.goes("grace", &["push", "origin", "brakes"]);
}

#[test]
fn a_push_of_a_request_whose_rows_go_on_goes() {
    let case = Case::new();
    case.holds_but(&["Lights"]);
    assert_eq!(case.goes("ada", &["push", "origin", "lights"]), "");
}

/// Break: answer none where no linked request has the branch.
#[test]
fn a_push_of_the_pusher_s_one_held_row_is_refused_and_one_of_several_rows_is_told() {
    let case = Case::new();
    case.holds_but(&["Brakes"]);
    let refused = case.refused("grace", &["push", "origin", "other"]);
    assert!(
        refused.contains("other is for your one open row, Lights of"),
        "{refused}"
    );
    let told = case.goes("ada", &["push", "origin", "other"]);
    assert!(told.contains("the stop could not place this push"), "{told}");
}

#[test]
fn a_commit_a_deletion_and_a_push_without_a_stop_go() {
    let case = Case::new();
    assert_eq!(case.goes("grace", &["push", "origin", "lights"]), "");
    case.holds_but(&["Brakes"]);
    assert_eq!(case.goes("grace", &["commit", "-m", "lights"]), "");
    assert_eq!(case.goes("grace", &["push", "origin", "--delete", "lights"]), "");
    assert_eq!(case.goes("grace", &["push", "origin", "refs/tags/v1"]), "");
}
