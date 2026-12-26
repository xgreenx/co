//! Whom the daemon hands a token of the App, and for what.

use std::fs;
use std::process::{self, Command, Stdio};
use std::sync::{Arc, Mutex};

use co_cli::cmd::daemon::installed::Installed;
use co_cli::cmd::daemon::tokens::Tokens;
use co_command::ghapp::handed::{ForgetRoute, Handed, Refused, Secret, TokenRoute, Wanted};
use co_command::ghapp::{Age, AppError, Mint, Scope};
use co_core::daemon::{Caller, Handler as _, Reply, Route};
use co_core::{Build, Refusal};
use co_messages::answer::{Asking, Identify};
use co_sys::Process;
use serde_json::value::to_raw_value;
use tempfile::TempDir;

/// Every caller is a member, or none is.
enum Roster {
    Member,
    Nobody,
}

impl Identify for Roster {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        match self {
            Roster::Member => Ok(Asking {
                name: "dev-1".parse().expect("a name"),
                member: "local_1".parse().expect("a session"),
                session: "local_1".parse().expect("a session"),
            }),
            Roster::Nobody => Err(Refusal::new("nobody's session")),
        }
    }
}

/// Mints a token named for what it is asked.
#[derive(Clone, Default)]
struct App {
    forgot: Arc<Mutex<Vec<(String, String)>>>,
}

impl Mint for App {
    fn token(&self, repo: &str, scope: Scope) -> Result<String, AppError> {
        Ok(format!("{scope:?} {repo}"))
    }

    fn reading(&self, account: &str, age: Age) -> Result<String, AppError> {
        Ok(format!("{age:?} {account}"))
    }

    fn forget(&self, repo: &str, token: &str) -> Result<(), AppError> {
        self.forgot
            .lock()
            .expect("the list")
            .push((repo.to_owned(), token.to_owned()));
        Ok(())
    }
}

/// The daemon's handler, in a company with an App.
struct Desk {
    tokens: Tokens,
    app: App,
    build: TempDir,
}

impl Desk {
    fn new(callers: Roster) -> Desk {
        let build = tempfile::tempdir().expect("a build folder");
        fs::write(build.path().join("app.toml"), "").expect("the App's settings");
        let app = App::default();
        Desk {
            tokens: Tokens {
                mint: Arc::new(app.clone()),
                build: Build::at(build.path()),
                installed: Installed {
                    identify: Arc::new(callers),
                },
            },
            app,
            build,
        }
    }

    /// The reply to `ask` of the process `pid`.
    fn ask<R: Route>(&self, pid: u32, ask: &R::Ask) -> Result<R::Answer, String> {
        let caller = Caller {
            pid: pid.cast_signed(),
            pid_version: Process(pid.cast_signed()).version().unwrap_or(0),
        };
        let ask = to_raw_value(ask).expect("an ask");
        match self.tokens.handle(&caller, R::NAME, &ask) {
            Reply::Answer(answer) => Ok(serde_json::from_str(answer.get()).expect("an answer")),
            Reply::Refused(why) => Err(why),
        }
    }
}

fn pushes() -> Wanted {
    Wanted::Repo {
        repo: "ada/company".to_owned(),
        scope: Scope::Push,
    }
}

/// Break: mint for another repository, scope or age, or forget another token.
#[test]
fn a_member_s_co_gets_the_token_it_asks_for() {
    let desk = Desk::new(Roster::Member);
    let own = process::id();
    let handed = |wanted: &Wanted| desk.ask::<TokenRoute>(own, wanted).expect("an answer");
    let token = |token: &str| Handed::Token(Secret(token.to_owned()));
    assert_eq!(handed(&pushes()), token("Push ada/company"));
    let reads = Wanted::Account {
        account: "ada".to_owned(),
        age: Age::New,
    };
    assert_eq!(handed(&reads), token("New ada"));
    let refused = Refused {
        repo: "ada/company".to_owned(),
        token: Secret("old".to_owned()),
    };
    desk.ask::<ForgetRoute>(own, &refused).expect("it is forgotten");
    let forgot = desk.app.forgot.lock().expect("the list").clone();
    assert_eq!(forgot, [("ada/company".to_owned(), "old".to_owned())]);
}

/// Break: hand out a token that starts, starts again and ends workflow runs.
#[test]
fn no_member_s_co_gets_a_token_that_acts_on_runs() {
    let desk = Desk::new(Roster::Member);
    let runs = Wanted::Repo {
        repo: "ada/company".to_owned(),
        scope: Scope::Runs,
    };
    let handed = desk.ask::<TokenRoute>(process::id(), &runs).expect("an answer");
    assert!(matches!(handed, Handed::None(why) if why.contains("a manager's order alone")));
}

/// A run's own process has no session above it any more. Break: end at the walk's refusal.
#[test]
fn a_co_that_outlived_its_session_gets_one() {
    let desk = Desk::new(Roster::Nobody);
    let handed = desk.ask::<TokenRoute>(process::id(), &pushes()).expect("an answer");
    assert_eq!(handed, Handed::Token(Secret("Push ada/company".to_owned())));
}

/// Break: answer without a look at the caller's program.
#[test]
fn no_other_program_gets_one() {
    let refused = Refused {
        repo: "ada/company".to_owned(),
        token: Secret("old".to_owned()),
    };
    let mut other = Command::new("/bin/cat")
        .stdin(Stdio::piped())
        .spawn()
        .expect("another program");
    let desk = Desk::new(Roster::Member);
    let why = desk.ask::<TokenRoute>(other.id(), &pushes()).expect_err("a refusal");
    let forgets = desk.ask::<ForgetRoute>(other.id(), &refused);
    drop(other.stdin.take());
    other.wait().expect("it ends");
    assert!(why.contains("the installed co alone"), "{why}");
    assert!(forgets.is_err() && desk.app.forgot.lock().expect("the list").is_empty());
}

/// Break: mint a push where the owner's login pushes.
#[test]
fn a_push_that_is_not_the_app_s_gets_none() {
    let desk = Desk::new(Roster::Member);
    fs::remove_file(desk.build.path().join("app.toml")).expect("no App");
    let handed = desk.ask::<TokenRoute>(process::id(), &pushes()).expect("an answer");
    assert_eq!(handed, Handed::None("the App does not push to ada/company".to_owned()));
}
