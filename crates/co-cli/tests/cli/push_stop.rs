//! The owner's stop on a push, as `co git` asks it: a push of a request or of a member's one row that the owner's
//! stop holds is refused, and one to a request from the conversation of its review; one it lets go on, one it cannot place, and every other git command go.

use std::{
    collections::BTreeSet,
    fs,
    path::PathBuf,
    process::{
        Command,
        Output,
    },
};

use co_command::ghapp::handed::{
    Handed,
    Secret,
    Wanted,
};
use co_core::{
    At,
    PrMends,
    PrRow,
    daemon::{
        Request,
        Route as _,
    },
};
use co_fixtures::{
    Program as _,
    github::Repo,
    tasks::{
        TaskFolder,
        linked,
        pull,
        session,
    },
};
use co_github::{
    Cause,
    GitHubReadRoute,
    Told,
};
use co_review::own_piece::{
    ActOn,
    GoesOn,
    Piece,
    Strange,
    StrangeRoute,
};
use co_store::{
    action::Action,
    log::LogRow as _,
    roster::{
        Began,
        Change,
        FOLDER,
        Holds,
    },
    store::{
        StoreError,
        Write,
    },
    task::TaskFile,
};
use serde::de::IgnoredAny;
use tempfile::TempDir;

use crate::{
    ran::short_home,
    stand_in::{
        Answer,
        StandIn,
    },
};

/// The request of the branch `lights`.
const REQUEST: &str = "https://github.com/ada/engine/pull/7";

/// The request of the branch `spare`, linked for no row.
const SPARE: &str = "https://github.com/ada/engine/pull/8";

/// A request that grace links in the tests that need one of hers.
const OWN: &str = "https://github.com/ada/engine/pull/11";

/// The request of the branch `brakes`, which one test links for `Brakes`.
const BRAKES: &str = "https://github.com/ada/engine/pull/9";

/// The address of a repository that has no request.
const OTHER: &str = "https://github.com/ada/other.git";

/// The setting by which git takes [`OTHER`] for the engine's address.
const REWRITES: &str =
    "url.https://github.com/ada/engine.insteadOf=https://github.com/ada/other";

/// The same for a push alone.
const PUSH_REWRITES: &str =
    "url.https://github.com/ada/engine.pushInsteadOf=https://github.com/ada/other";

/// The setting that makes [`OTHER`] the name of a remote at the engine's address.
const NAMED_AS_OTHER: &str =
    "remote.https://github.com/ada/other.git.url=https://github.com/ada/engine.git";

/// The setting by which git reaches GitHub through a host that only the user's ssh settings know.
const BY_SSH_HOST: &str = "url.git@github-work:.insteadOf=https://github.com/";

/// The same, which takes [`OTHER`] for the engine there.
const OTHER_BY_SSH_HOST: &str =
    "url.git@github-work:ada/engine.insteadOf=https://github.com/ada/other";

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
            home: short_home(),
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
            url: pull(REQUEST).into(),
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
        clone.run(&[
            "remote",
            "add",
            "origin",
            "https://github.com/ada/engine.git",
        ]);
        let gh = format!(
            "#!/bin/sh\ncase \"$*\" in\n*pulls*head=ada%3Alights*) echo '[{{\"html_url\":\"{REQUEST}\"}}]' ;;\n\
             *pulls*head=ada%3Aspare*) echo '[{{\"html_url\":\"{SPARE}\"}}]' ;;\n\
             *pulls*head=ada%3Abrakes*) echo '[{{\"html_url\":\"{BRAKES}\"}}]' ;;\n\
             *pulls*) echo '[]' ;;\n*) echo \"no stand-in for gh $*\" >&2; exit 1 ;;\nesac\n"
        );
        case.path("bin/gh").stand_in(&gh).expect("the stand-in gh");
        // It sends and commits nothing, and answers each question as the real one, the next on PATH: what a push would
        // send, by the folder that stands in for the origin.
        let git = format!(
            "#!/bin/sh\nPATH=${{PATH#*:}}\ncase \" $* \" in\n*' push '*'--dry-run '*) exec git -c {} \"$@\" ;;\n\
             *' push '* | *' commit '*) exit 0 ;;\nesac\nexec git \"$@\"\n",
            case.origin()
        );
        case.path("bin/git").script(&git).expect("the stand-in git");
        case
    }

    fn path(&self, name: &str) -> PathBuf {
        self.home.path().join(name)
    }

    /// The setting by which git reaches a folder of this case for the origin's address.
    fn origin(&self) -> String {
        let folder = self.path("origin.git");
        format!(
            "url.{}.insteadOf=https://github.com/ada/engine.git",
            folder.display()
        )
    }

    /// The origin has the branches `names`, and the clone's branch of each is a commit ahead of it.
    fn has_there(&self, names: &[&str]) {
        let (clone, origin) = (self.path("clone"), self.origin());
        fs::create_dir(self.path("origin.git")).expect("a folder");
        self.path("origin.git").run(&["init", "-q", "--bare"]);
        fs::write(clone.join("a.txt"), "one\n").expect("a file");
        clone.commit_paths(&["a.txt"], "one");
        for name in names {
            clone.run(&["checkout", "-q", "-B", name]);
            clone.run(&["-c", &origin, "push", "-q", "origin", name]);
        }
        for name in names {
            clone.run(&["checkout", "-q", name]);
            fs::write(clone.join("a.txt"), name).expect("a file");
            clone.commit_paths(&["a.txt"], name);
        }
    }

    /// The chat of ada, who linked [`BRAKES`], runs `conversation`, which holds the review of that request and was `begun`
    /// for it.
    fn reviews_brakes(&self, conversation: &str, begun: bool) {
        let session = session("local_ada").id;
        self.staff(Change::Began(Began {
            at: at(),
            session: session.clone(),
            conversation: conversation.to_owned(),
            empty: true,
        }));
        self.staff(Change::Holds(Holds {
            at: at(),
            session,
            conversation: conversation.to_owned(),
            actions: vec![Action::review("developer", pull(BRAKES).into())],
            begun,
            given: Vec::new(),
        }));
    }

    /// How `co git -- <words>` of ada ends in `conversation`, and what it says.
    fn asks_in(&self, conversation: &str, words: &[&str]) -> (Option<i32>, String) {
        let words = [&["git", "--"], words].concat();
        let mut co = self.command("ada", &words);
        let asked = co.env("CLAUDE_CODE_SESSION_ID", conversation).output();
        let asked = asked.expect("co runs");
        let said = String::from_utf8(asked.stderr).expect("text");
        (asked.status.code(), said)
    }

    fn staff(&self, change: Change) {
        let line = change.line().expect("a line");
        self.folder
            .store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))
            .expect("a write");
    }

    /// The row `row` is done.
    fn ends(&self, row: &str) {
        let done = |plan: &str| -> Result<String, StoreError> {
            let line = |line: &str| match line.contains(row) {
                true => line.replace("| open |", "| done |") + "\n",
                false => format!("{line}\n"),
            };
            Ok(plan.lines().map(line).collect())
        };
        let write = |write: &mut Write<'_>| {
            write.replace(&self.task, TaskFile::Plan, done, "plan")
        };
        self.folder.store().write(write).expect("a plan");
    }

    /// The owner stops all work but the rows `except` of the task.
    fn holds_but(&self, except: &[&str]) {
        self.holds(
            except
                .iter()
                .map(|row| format!("{}/{row}", self.task))
                .collect(),
        );
    }

    /// The owner stops all work but `except`.
    fn holds(&self, except: BTreeSet<String>) {
        self.staff(Change::Held {
            at: at(),
            entry: "0a1b2c3d-0000-4000-8000-000000000003".to_owned(),
            words: "stop all work but these".to_owned(),
            except: except.into(),
        });
    }

    /// `co git -- <words>` by the member `name`, in the clone.
    fn ask(&self, name: &str, words: &[&str]) -> Output {
        let words = [&["git", "--"], words].concat();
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

    /// The words of standard error where git ran.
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
        assert_eq!(asked.status.code(), Some(1), "{words:?}: {said}");
        said
    }
}

fn at() -> At {
    "2026-12-17T10:00:00+00:00".parse().expect("a moment")
}

/// Breaks: let `held` answer none for a linked request; leave the stop out of `co git`.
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

/// Break: start gh without the empty settings: it answers nothing, and the push goes.
#[test]
fn a_push_is_refused_while_gh_s_login_is_closed() {
    let case = Case::new();
    case.holds_but(&["Brakes"]);
    case.path("bin/gh")
        .login_closes(case.home.path())
        .expect("it closes");
    let stand_in = StandIn {
        home: case.home.path(),
        tasks: case.folder.root(),
    };
    stand_in.serve(|_: Request<Wanted>| {
        Answer::of(&Handed::Token(Secret("a-token".to_owned())))
    });
    let refused = case.refused("grace", &["push", "origin", "lights"]);
    assert!(refused.contains("nothing was sent"), "{refused}");
}

/// Breaks: place a push by `origin` alone, or by the first of its addresses.
#[test]
fn a_push_is_placed_by_the_address_of_the_remote_it_goes_to() {
    let case = Case::new();
    case.holds_but(&["Brakes"]);
    let clone = case.path("clone");
    let engine = "https://github.com/ada/engine.git";
    clone.run(&[
        "remote",
        "set-url",
        "origin",
        "https://github.com/ada/shed.git",
    ]);
    clone.run(&["remote", "add", "engine", engine]);
    clone.run(&["remote", "add", "split", "https://github.com/ada/shed.git"]);
    clone.run(&["remote", "set-url", "--push", "split", engine]);
    let shed = "https://github.com/ada/shed.git";
    clone.run(&["remote", "add", "team/engine", engine]);
    clone.run(&["remote", "add", "both", shed]);
    clone.run(&[
        "remote",
        "set-url",
        "--add",
        "--push",
        "both",
        "https://example.com/engine.git",
    ]);
    clone.run(&["remote", "set-url", "--add", "--push", "both", engine]);
    let ends = "is for rows Lights of";
    for remote in ["engine", "split", "both", "team/engine", engine] {
        let refused = case.refused("ada", &["push", remote, "lights"]);
        assert!(refused.contains(ends), "{remote}: {refused}");
    }
    assert_eq!(
        case.goes("ada", &["push", "origin", "lights"]),
        "",
        "nothing is held in the shed"
    );
    assert_eq!(case.goes("ada", &["push"]), "");
    fs::write(clone.join("a.txt"), "one\n").expect("a file");
    clone.commit_paths(&["a.txt"], "one");
    clone.run(&["config", "remote.pushDefault", "engine"]);
    assert!(case.refused("ada", &["push"]).contains(ends));
    clone.run(&["config", "--unset", "remote.pushDefault"]);
    for remote in ["origin", "split", "both", "team/engine"] {
        clone.run(&["remote", "remove", remote]);
    }
    assert!(
        case.refused("ada", &["push"]).contains(ends),
        "the only remote"
    );
    clone.run(&["config", "remote.engine.url", shed]);
    clone.run(&["config", "branch.lights.remote", engine]);
    assert!(
        case.refused("ada", &["push"]).contains(ends),
        "an address in place of a remote"
    );
    let told = case.goes("ada", &["push", "nowhere", "lights"]);
    assert!(
        told.contains("its remote is no GitHub repository co knows"),
        "{told}"
    );
}

/// A gh that fails, and leaves the file `asked` beside itself.
const FAILS: &str =
    "#!/bin/sh\ntouch \"$0.asked\"\necho 'gh: Server Error (HTTP 500)' >&2\nexit 1\n";

/// Breaks: let it go where a request of the pusher is held, or its one row; or refuse whoever has neither.
#[test]
fn an_error_of_github_refuses_the_push_of_a_member_whose_own_work_is_held() {
    let case = Case::new();
    case.path("bin/gh")
        .stand_in(FAILS)
        .expect("a gh that fails");
    case.holds_but(&["Brakes"]);
    let push = ["push", "origin", "lights"];
    let row = format!("your one open row, Lights of {}", case.task);
    let said = case.goes("ada", &push);
    assert!(
        said.contains("the stop is not asked, so the push goes"),
        "{said}"
    );
    case.folder
        .append(&case.task, &session("local_ada"), linked(OWN), None)
        .expect("a link");
    for (name, own) in [("ada", OWN), ("grace", &row)] {
        let refused = case.refused(name, &push);
        for part in [
            "nothing was sent",
            own,
            "could not be asked",
            "HTTP 500",
            "`git push` again",
        ] {
            assert!(refused.contains(part), "{part}: {refused}");
        }
    }
}

/// Break: ask GitHub where the stop holds nothing that the push can be for.
#[test]
fn github_is_not_asked_where_nothing_there_is_held() {
    let case = Case::new();
    case.path("bin/gh")
        .stand_in(FAILS)
        .expect("a gh that fails");
    let push = ["push", "origin", "lights"];
    assert_eq!(case.goes("grace", &push), "", "nothing is stopped");
    case.holds(BTreeSet::from([case.task.clone()]));
    assert_eq!(case.goes("grace", &push), "");
    assert!(!case.path("bin/gh.asked").exists());
}

/// Break: refuse a push for an answer that is only late.
#[test]
fn a_push_goes_where_the_answer_takes_too_long() {
    let case = Case::new();
    let grace = session("local_grace");
    case.folder
        .append(&case.task, &grace, linked(OWN), None)
        .expect("a link");
    case.holds_but(&["Brakes"]);
    case.path("bin/gh")
        .login_closes(case.home.path())
        .expect("it closes");
    let stand_in = StandIn {
        home: case.home.path(),
        tasks: case.folder.root(),
    };
    stand_in.serve(|asked: Request<IgnoredAny>| match asked.route.as_str() {
        GitHubReadRoute::NAME => Answer::of(&Told::Unread(Cause {
            why: "gh ran past 20s and was ended".to_owned(),
            answered: false,
            limited: false,
            late: true,
        })),
        _ => Answer::refused("not this one"),
    });
    let said = case.goes("grace", &["push", "origin", "lights"]);
    assert!(
        said.contains("the stop is not asked, so the push goes"),
        "{said}"
    );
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
    assert!(
        refused.contains(&format!("{REQUEST} is for rows Lights")),
        "{refused}"
    );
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
        url: pull(REQUEST).into(),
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
        url: pull(BRAKES).into(),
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

/// Break: judge the push by the pusher's own rows, or by those that are open.
#[test]
fn a_push_of_a_repair_goes_where_the_ended_row_that_it_repairs_goes_on() {
    for (goes_on, passes) in [("Lights", true), ("Brakes", false)] {
        let case = Case::new();
        case.ends("Lights");
        let ada = session("local_ada");
        let row = PrRow {
            url: pull(BRAKES).into(),
            row: "Lights".to_owned(),
            beside: Vec::new(),
        };
        let mends = PrMends {
            url: pull(BRAKES).into(),
            mends: pull(REQUEST).into(),
        };
        for body in [linked(BRAKES), row.into(), mends.into()] {
            case.folder
                .append(&case.task, &ada, body, None)
                .expect("the repair");
        }
        case.holds_but(&[goes_on]);
        let push = ["push", "origin", "brakes"];
        if passes {
            assert_eq!(case.goes("ada", &push), "");
        } else {
            let refused = case.refused("ada", &push);
            assert!(
                refused.contains(&format!("{BRAKES} is for rows Lights")),
                "{refused}"
            );
        }
    }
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
    assert!(
        told.contains("the stop could not place this push"),
        "{told}"
    );
}

#[test]
fn a_commit_a_deletion_and_a_push_without_a_stop_go() {
    let case = Case::new();
    assert_eq!(case.goes("grace", &["push", "origin", "lights"]), "");
    case.holds_but(&["Brakes"]);
    assert_eq!(case.goes("grace", &["commit", "-m", "lights"]), "");
    assert_eq!(
        case.goes("grace", &["push", "origin", "--delete", "lights"]),
        ""
    );
    assert_eq!(case.goes("grace", &["push", "origin", "refs/tags/v1"]), "");
}

/// Breaks: let the author of a request push to it from the conversation that was begun for its review; read the branch off
/// the words, where git sends another one for them; or refuse a push of another branch from there, one from the
/// conversation of the work, or one that sends no branch.
#[test]
fn a_push_from_the_conversation_of_its_review_is_refused() {
    let case = Case::new();
    let ada = session("local_ada");
    case.folder
        .append(&case.task, &ada, linked(BRAKES), None)
        .expect("a link");
    case.has_there(&["lights", "brakes"]);
    let clone = case.path("clone");
    let push = ["push", "origin", "brakes"];
    case.reviews_brakes("c-work", false);
    let (code, said) = case.asks_in("c-work", &push);
    assert_eq!(code, Some(0), "{said}");

    case.reviews_brakes("c-review", true);
    let refused = |words: &[&str]| {
        let (code, said) = case.asks_in("c-review", words);
        assert_eq!(code, Some(1), "{words:?}: {said}");
        let why = format!("this conversation was begun for the review of {BRAKES}");
        assert!(said.contains(&why), "{said}");
        said
    };
    for words in [
        &push[..],
        &["push", "--all", "origin"],
        &["push", "origin", "HEAD"],
        &["push", "origin", "@"],
        &["push", "origin", ":"],
        &["push", "origin", "heads/brakes"],
        &["push", "origin", "HEAD:heads/brakes"],
    ] {
        let said = refused(words);
        assert!(!said.contains("could not be asked"), "{words:?}: {said}");
    }
    let unread = refused(&["push", "origin", "none-such"]);
    assert!(unread.contains("could not be asked"), "{unread}");
    for words in [&["push", "origin", "lights"][..], &["status"]] {
        let (code, said) = case.asks_in("c-review", words);
        assert_eq!(code, Some(0), "{words:?}: {said}");
    }
    clone.run(&["checkout", "-q", "-b", "mine"]);
    for (key, value) in [
        ("push.default", "upstream"),
        ("branch.mine.remote", "origin"),
        ("branch.mine.merge", "refs/heads/brakes"),
    ] {
        clone.run(&["config", key, value]);
    }
    refused(&["push"]);
}

/// Breaks: send the commits of another piece than the chat works on; or ask of a push that goes nowhere or takes a branch away.
#[test]
fn a_push_of_another_piece_is_refused() {
    let case = Case::new();
    case.has_there(&["lights", "brakes"]);
    let stand_in = StandIn {
        home: case.home.path(),
        tasks: case.folder.root(),
    };
    stand_in.serve(|asked: Request<Option<ActOn>>| {
        let of_lights = |on: &ActOn| on.branches.iter().any(|(_, name)| name == "lights");
        match (asked.route.as_str(), asked.ask) {
            (StrangeRoute::NAME, Some(on)) => Answer::of(&match of_lights(&on) {
                true => GoesOn::Elsewhere(Strange {
                    to: Piece::Row("T-0001/Lights".parse().expect("a row")),
                    does: on.does,
                    stays: None,
                }),
                false => GoesOn::Here,
            }),
            _ => Answer::refused("not this one"),
        }
    });
    for words in [
        &["push", "origin", "lights"][..],
        &["push", "origin", "HEAD:lights"],
    ] {
        let refused = case.refused("ada", words);
        assert!(refused.contains("`co take T-0001 Lights`"), "{refused}");
    }
    for words in [
        &["push", "origin", "brakes"][..],
        &["push", "--dry-run", "origin", "lights"],
        &["push", "origin", "--delete", "lights"],
    ] {
        case.goes("ada", words);
    }
}

/// Break: take `@` or `heads/<name>` for a branch of that name, or a push of each branch that both sides have for none.
#[test]
fn the_stop_places_a_push_that_names_its_branch_otherwise() {
    let case = Case::new();
    case.holds_but(&["Brakes"]);
    for refspec in ["@", "heads/lights", "HEAD:heads/lights"] {
        let refused = case.refused("grace", &["push", "origin", refspec]);
        let why = format!("{REQUEST} is for rows Lights of");
        assert!(refused.contains(&why), "{refspec}: {refused}");
    }
    let told = case.goes("grace", &["push", "origin", ":"]);
    assert!(
        told.contains("the stop could not place this push"),
        "{told}"
    );
}

/// Break: let a refspec that names no branch take the held one beside it out of the stop's sight.
#[test]
fn a_held_branch_beside_a_bare_colon_is_refused_by_the_stop() {
    let case = Case::new();
    case.holds_but(&["Brakes"]);
    let refused = case.refused("grace", &["push", "origin", ":", "lights"]);
    assert!(
        refused.contains(&format!("{REQUEST} is for rows Lights of")),
        "{refused}"
    );
}

/// Break: read where a push goes without the settings that its own words give git, or let go one to an address that is not
/// read as a repository.
#[test]
fn a_push_from_the_review_to_a_remote_of_its_own_words_is_refused() {
    let case = Case::new();
    case.folder
        .append(&case.task, &session("local_ada"), linked(BRAKES), None)
        .expect("a link");
    case.has_there(&["lights", "brakes"]);
    case.reviews_brakes("c-review", true);
    let named = "remote.there.url=https://github.com/ada/engine.git";
    let moved = "remote.origin.pushurl=https://github.com/ada/engine.git";
    case.path("clone").run(&[
        "remote",
        "set-url",
        "origin",
        "https://github.com/ada/other.git",
    ]);
    let mut went = Vec::new();
    for words in [
        &["-c", named, "push", "there", "brakes"][..],
        &["-c", moved, "push", "origin", "brakes"],
        &["push", "git@github-work:ada/engine.git", "brakes"],
        &["-c", REWRITES, "push", OTHER, "brakes"],
        &["-c", PUSH_REWRITES, "push", OTHER, "brakes"],
        &["-c", NAMED_AS_OTHER, "push", OTHER, "brakes"],
        &["-c", OTHER_BY_SSH_HOST, "push", OTHER, "brakes"],
    ] {
        let (code, said) = case.asks_in("c-review", words);
        if code != Some(1) {
            went.push(format!("{} -> {code:?} {said}", words.join(" ")));
        }
    }
    assert_eq!(went, [""; 0], "sent to the request under review");
}

/// Breaks: take a remote that only the call's own settings name, or an address that they rewrite, for the address itself; or
/// ask git for it by the name of a remote that they give another address; or let one go whose address, typed or saved, they
/// rewrite to a host that is not GitHub's by name.
#[test]
fn the_stop_places_a_push_by_the_settings_of_its_own_words() {
    let case = Case::new();
    case.holds_but(&["Brakes"]);
    let engine = "https://github.com/ada/engine.git";
    let url = "remote.there.url=https://github.com/ada/engine.git";
    let pushurl = "remote.there.pushurl=https://github.com/ada/engine.git";
    for (setting, remote) in [
        (url, "there"),
        (pushurl, "there"),
        (REWRITES, OTHER),
        (PUSH_REWRITES, OTHER),
        (NAMED_AS_OTHER, OTHER),
        (BY_SSH_HOST, engine),
        (BY_SSH_HOST, "origin"),
        ("remote.co-asks.pushurl=https://example.com/a.git", engine),
    ] {
        let refused = case.refused("grace", &["-c", setting, "push", remote, "lights"]);
        let why = format!("{REQUEST} is for rows Lights of");
        assert!(refused.contains(&why), "{setting}: {refused}");
    }
}

/// Breaks: pair each address that git pushes to with the one at its place in the settings, though git leaves some of those out; or
/// take one that an empty one took back, or the empty one, for an address of the remote.
#[test]
fn the_stop_places_a_push_that_goes_to_a_part_of_a_remotes_addresses() {
    const BY_SSH_HOST_FOR_A_PUSH: &str =
        "url.git@github-work:.pushInsteadOf=https://github.com/";
    let case = Case::new();
    case.holds_but(&["Brakes"]);
    let mirror = "remote.both.url=https://gitlab.com/ada/mirror.git";
    let engine = "remote.both.url=https://github.com/ada/engine.git";
    for (settings, remote) in [
        (&[mirror, engine, BY_SSH_HOST_FOR_A_PUSH][..], "both"),
        (&[mirror, engine, BY_SSH_HOST], "both"),
        (&[mirror, "remote.both.url=", engine, BY_SSH_HOST], "both"),
        (&["remote.origin.pushurl=", BY_SSH_HOST], "origin"),
    ] {
        let mut words: Vec<&str> = settings
            .iter()
            .flat_map(|setting| ["-c", setting])
            .collect();
        words.extend(["push", remote, "lights"]);
        let refused = case.refused("grace", &words);
        let why = format!("{REQUEST} is for rows Lights of");
        assert!(refused.contains(&why), "{settings:?}: {refused}");
    }
}
