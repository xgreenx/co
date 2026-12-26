//! Whose reads on the owner's login the daemon runs, and what it says to the others.

use std::fs;
use std::process::{self, Command as Program, Stdio};
use std::sync::{Arc, Mutex};

use co_cli::cmd::daemon::installed::Installed;
use co_cli::cmd::daemon::reads::{OwnersReads, TellsLead};
use co_command::reads::{Answered, OwnersGh, ReadRoute, Shown};
use co_core::daemon::{Caller, Handler as _, Reply, Route as _};
use co_core::{Build, Command, CommandRunner, Done, Refusal, RunError, SystemClock};
use co_fixtures::github::{Answer, ScriptedGh};
use co_github::{GitHubRoute, Read, Told};
use co_messages::answer::{Asking, Identify};
use co_sys::Process;
use serde_json::value::to_raw_value;
use tempfile::TempDir;

/// No caller has a session.
struct Nobody;

impl Identify for Nobody {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        Err(Refusal::new("nobody's session"))
    }
}

/// The settings of an App on ada's account alone.
const APP: &str = "id = 1\nkey = \"/no/key.pem\"\n\n[installations]\nada = 2\n";

/// A gh that prints its words.
struct Echo;

impl CommandRunner for Echo {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        Ok(Done {
            program: "gh".to_owned(),
            code: Some(0),
            signal: None,
            stdout: command.argv().join(" ").into_bytes(),
            stderr: Vec::new(),
        })
    }
}

/// A team lead, and what it heard.
#[derive(Default)]
struct Lead(Mutex<Vec<String>>);

impl TellsLead for Lead {
    fn hears(&self, text: &str) -> Result<(), Refusal> {
        self.0.lock().expect("the messages").push(text.to_owned());
        Ok(())
    }
}

/// The daemon's handler, in a company with an App.
struct Desk {
    reads: OwnersReads<Echo, SystemClock>,
    build: TempDir,
    lead: Arc<Lead>,
    /// Its program goes with it.
    _github: ScriptedGh,
}

impl Desk {
    fn new() -> Desk {
        let build = tempfile::tempdir().expect("a build folder");
        fs::write(build.path().join("app.toml"), APP).expect("the App's settings");
        let lead = Arc::<Lead>::default();
        let github = ScriptedGh::new(&[Answer::ok(r#"{"default_branch": "main"}"#)]);
        Desk {
            reads: OwnersReads {
                lead: lead.clone(),
                gh: Some(Arc::new(OwnersGh::of(
                    Echo,
                    SystemClock,
                    "gh".into(),
                    "/home/ada".into(),
                ))),
                github: github.gh(),
                build: Build::at(build.path()),
                installed: Installed {
                    identify: Arc::new(Nobody),
                },
            },
            build,
            lead,
            _github: github,
        }
    }

    /// The reply to `words` of the process `pid`.
    fn ask(&self, pid: u32, words: &[&str]) -> Result<Answered, String> {
        let caller = Caller {
            pid: pid.cast_signed(),
            pid_version: Process(pid.cast_signed()).version().unwrap_or(0),
        };
        let ask = to_raw_value(words).expect("an ask");
        match self.reads.handle(&caller, ReadRoute::NAME, &ask) {
            Reply::Answer(answer) => Ok(serde_json::from_str(answer.get()).expect("an answer")),
            Reply::Refused(why) => Err(why),
        }
    }
}

impl Desk {
    /// The reply to the read `read` of co's own, by the process `pid`.
    fn own(&self, pid: u32, read: &Read) -> Result<Told, String> {
        let caller = Caller {
            pid: pid.cast_signed(),
            pid_version: Process(pid.cast_signed()).version().unwrap_or(0),
        };
        let ask = to_raw_value(read).expect("an ask");
        match self.reads.handle(&caller, GitHubRoute::NAME, &ask) {
            Reply::Answer(answer) => Ok(serde_json::from_str(answer.get()).expect("an answer")),
            Reply::Refused(why) => Err(why),
        }
    }
}

/// The main branch of `repo`.
fn trunk(repo: &str) -> Read {
    Read::RepoDefaultBranch {
        repo: repo.parse().expect("a repository"),
    }
}

const VIEW: [&str; 5] = ["pr", "view", "9", "-R", "ada/company"];

/// Break: answer another program, or run words that are no read.
#[test]
fn the_installed_co_alone_gets_a_read() {
    let desk = Desk::new();
    let shown = Answered::Shown(Shown {
        out: "gh pr view --repo=ada/company -- 9".to_owned(),
        err: String::new(),
        code: 0,
        told: None,
    });
    assert_eq!(desk.ask(process::id(), &VIEW), Ok(shown));
    let merge = desk.ask(process::id(), &["pr", "merge", "9", "-R", "ada/company"]);
    assert!(
        merge.as_ref().is_err_and(|why| why.contains("no `gh pr merge`")),
        "{merge:?}"
    );

    let mut other = Program::new("/bin/cat")
        .stdin(Stdio::piped())
        .spawn()
        .expect("another program");
    let refused = desk.ask(other.id(), &VIEW);
    drop(other.stdin.take());
    other.wait().expect("it ends");
    let why = refused.expect_err("a refusal");
    assert!(why.contains("the installed co alone"), "{why}");
}

/// Its own gh then reads, where the login is open to it. Break: answer [`Answered::Spent`], which is the last word.
#[test]
fn a_daemon_that_reads_nothing_leaves_it_to_the_caller() {
    let mut desk = Desk::new();
    let outside = desk.ask(process::id(), &["repo", "list", "someone"]);
    assert!(
        outside.as_ref().is_err_and(|why| why.contains("someone")),
        "{outside:?}"
    );
    fs::remove_file(desk.build.path().join("app.toml")).expect("no App");
    assert!(desk.ask(process::id(), &VIEW).is_err());
    fs::write(desk.build.path().join("app.toml"), APP).expect("the App's settings");
    desk.reads.gh = None;
    assert!(desk.ask(process::id(), &VIEW).is_err());
}

/// Break: count each process without a session by itself, take co's own limits for the company's, or have its own gh go on
/// where the settings stop a read.
#[test]
fn the_settings_say_how_many_reads_there_are_and_whether_more_are_refused() {
    let desk = Desk::new();
    let settings = |stops: bool| {
        let text = format!("[reads]\nan_hour = 2\nstops = {stops}\n");
        fs::write(desk.build.path().join("budget.toml"), text).expect("the settings");
    };
    let told = || match desk.ask(process::id(), &VIEW) {
        Ok(Answered::Shown(shown)) => shown.told,
        other => panic!("{other:?}"),
    };
    settings(false);
    assert_eq!((told(), told()), (None, None));
    let past = told().expect("a word to the member");
    assert!(past.contains("past the 2 reads an hour"), "{past}");
    assert!(told().is_some());
    let heard = desk.lead.0.lock().expect("the messages").clone();
    assert!(
        matches!(heard.as_slice(), [one] if one.contains("the callers without a session") && one.ends_with(&past)),
        "{heard:?}"
    );

    settings(true);
    let spent = desk.ask(process::id(), &VIEW).expect("an answer");
    assert!(
        matches!(&spent, Answered::Spent(why) if why.contains("past the 2 reads an hour")),
        "{spent:?}"
    );
}

/// Break: answer another program, or a read of which one repository is neither ours nor public.
#[test]
fn a_read_of_cos_own_has_the_same_bounds() {
    let desk = Desk::new();
    let own = desk.own(process::id(), &trunk("ada/company"));
    assert!(matches!(own, Ok(Told::Read { .. })), "{own:?}");
    let outside = desk.own(process::id(), &trunk("eve/secret"));
    assert!(
        outside.as_ref().is_err_and(|why| why.contains("eve/secret")),
        "{outside:?}"
    );
    let links = [
        "https://github.com/ada/company/pull/1",
        "https://github.com/eve/secret/pull/1",
    ];
    let prs = links.map(|link| link.parse().expect("a link")).into();
    let mixed = desk.own(process::id(), &Read::Checks { prs });
    assert!(mixed.as_ref().is_err_and(|why| why.contains("eve/secret")), "{mixed:?}");

    let mut other = Program::new("/bin/cat")
        .stdin(Stdio::piped())
        .spawn()
        .expect("another program");
    let refused = desk.own(other.id(), &trunk("ada/company"));
    drop(other.stdin.take());
    other.wait().expect("it ends");
    let why = refused.expect_err("a refusal");
    assert!(why.contains("the installed co alone"), "{why}");
}

/// Break: give each route a count of its own, or let a member or a lead not hear of a limit that a read is past.
#[test]
fn both_routes_share_a_members_reads() {
    let desk = Desk::new();
    let settings = |stops: bool| {
        let text = format!("[reads]\nan_hour = 2\nstops = {stops}\n");
        fs::write(desk.build.path().join("budget.toml"), text).expect("the settings");
    };
    let past = || match desk.own(process::id(), &trunk("ada/company")) {
        Ok(Told::Read { past, .. }) => past,
        other => panic!("{other:?}"),
    };
    settings(false);
    assert!(matches!(desk.ask(process::id(), &VIEW), Ok(Answered::Shown(_))));
    assert_eq!(past(), None);
    let told = past().expect("a word to the member");
    assert!(told.contains("past the 2 reads an hour"), "{told}");
    assert!(past().is_some());
    let heard = desk.lead.0.lock().expect("the messages").clone();
    assert!(matches!(heard.as_slice(), [one] if one.ends_with(&told)), "{heard:?}");

    settings(true);
    let spent = desk.own(process::id(), &trunk("ada/company"));
    assert!(
        matches!(&spent, Ok(Told::Spent(why)) if why.contains("past the 2 reads an hour")),
        "{spent:?}"
    );
}
