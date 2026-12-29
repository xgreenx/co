//! Whom the daemon hands a token of the App, and for what.

use std::{
    fs,
    process,
    sync::{
        Arc,
        Mutex,
    },
};

use co_cli::cmd::daemon::{
    installed::Installed,
    tokens::Tokens,
};
use co_command::ghapp::{
    Age,
    AppError,
    Mint,
    Scope,
    handed::{
        ForgetRoute,
        Handed,
        Refused,
        Secret,
        TokenRoute,
        Wanted,
    },
};
use co_core::{
    Build,
    Refusal,
    daemon::{
        Caller,
        Handler as _,
        Reply,
        Route,
    },
};
use co_github::{
    CountedCall,
    Counts,
    Payer,
};
use co_messages::answer::{
    Asking,
    Identify,
};
use co_sys::Process;
use serde_json::value::to_raw_value;
use tempfile::TempDir;

use crate::other_program::OtherProgram;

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

/// Mints a token named for what it is asked, on the account `ada`: it is installed on no other.
#[derive(Clone, Default)]
struct App {
    forgot: Arc<Mutex<Vec<(String, String)>>>,
}

impl Mint for App {
    fn token(&self, repo: &str, scope: Scope) -> Result<String, AppError> {
        Ok(format!("{scope:?} {repo}"))
    }

    fn reading(&self, account: &str, age: Age) -> Result<String, AppError> {
        if !account.eq_ignore_ascii_case("ada") {
            return Err(AppError::NotInstalled {
                owner: account.to_owned(),
                installed: vec!["ada".to_owned()],
            });
        }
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
    counts: Counts,
    app: App,
    build: TempDir,
}

impl Desk {
    fn new(callers: Roster) -> Desk {
        let build = tempfile::tempdir().expect("a build folder");
        fs::write(build.path().join("app.toml"), "").expect("the App's settings");
        let app = App::default();
        let counts = Counts::default();
        Desk {
            counts: counts.clone(),
            tokens: Tokens {
                mint: Arc::new(app.clone()),
                build: Build::at(build.path()),
                installed: Installed {
                    identify: Arc::new(callers),
                },
                counts,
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
            Reply::Answer(answer) => {
                Ok(serde_json::from_str(answer.get()).expect("an answer"))
            }
            Reply::Refused(why) => Err(why),
        }
    }
}

fn pushes() -> Wanted {
    Wanted::Repo {
        repo: "ada/company".to_owned(),
        scope: Scope::Push,
        call: None,
    }
}

/// Break: mint for another repository, scope or age, or forget another token.
#[test]
fn a_member_s_co_gets_the_token_it_asks_for() {
    let desk = Desk::new(Roster::Member);
    let own = process::id();
    let handed =
        |wanted: &Wanted| desk.ask::<TokenRoute>(own, wanted).expect("an answer");
    let token = |token: &str| Handed::Token(Secret(token.to_owned()));
    assert_eq!(handed(&pushes()), token("Push ada/company"));
    let reads = Wanted::Account {
        account: "ada".to_owned(),
        age: Age::New,
        call: None,
    };
    assert_eq!(handed(&reads), token("New ada"));
    let refused = Refused {
        repo: "ada/company".to_owned(),
        token: Secret("old".to_owned()),
    };
    desk.ask::<ForgetRoute>(own, &refused)
        .expect("it is forgotten");
    let forgot = desk.app.forgot.lock().expect("the list").clone();
    assert_eq!(forgot, [("ada/company".to_owned(), "old".to_owned())]);
}

/// Breaks: count a call for nobody, for another account, or where it got no token; or count git's use of a token, which takes
/// from no limit.
#[test]
fn a_call_that_a_token_is_for_is_counted_for_its_member() {
    let view = CountedCall::by(&["pr", "view"]);
    let comment = CountedCall::by(&["pr", "comment"]);
    let calls = |callers: Roster| {
        let desk = Desk::new(callers);
        let reads = Wanted::Account {
            account: "Ada".to_owned(),
            age: Age::Kept,
            call: Some(view.clone()),
        };
        let writes = |scope: Scope| Wanted::Repo {
            repo: "ada/company".to_owned(),
            scope,
            call: Some(comment.clone()),
        };
        let own = process::id();
        for wanted in [&reads, &reads, &writes(Scope::Talk), &pushes()] {
            desk.ask::<TokenRoute>(own, wanted).expect("an answer");
        }
        let elsewhere = Wanted::Account {
            account: "bob".to_owned(),
            age: Age::Kept,
            call: Some(view.clone()),
        };
        let none = desk.ask::<TokenRoute>(own, &elsewhere);
        assert!(matches!(none, Ok(Handed::NotInstalled { .. })), "{none:?}");
        fs::remove_file(desk.build.path().join("app.toml")).expect("no App");
        let none = desk.ask::<TokenRoute>(own, &writes(Scope::Push));
        assert!(matches!(none, Ok(Handed::None(_))), "{none:?}");
        let counted = desk.counts.take().into_iter().map(|(counted, times)| {
            assert_eq!(counted.payer, Payer::App("ada".to_owned()));
            (
                counted.part.to_string(),
                counted.route.to_string(),
                times.calls,
            )
        });
        counted.collect::<Vec<_>>()
    };
    let of = |member: &str| {
        [("pr comment", 1), ("pr view", 2)]
            .map(|(route, calls)| (format!("member {member}"), route.to_owned(), calls))
    };
    assert_eq!(calls(Roster::Member), of("dev-1"));
    assert_eq!(calls(Roster::Nobody), of("without a session"));
}

/// A run's own process has no session above it any more. Break: end at the walk's refusal.
#[test]
fn a_co_that_outlived_its_session_gets_one() {
    let desk = Desk::new(Roster::Nobody);
    let handed = desk
        .ask::<TokenRoute>(process::id(), &pushes())
        .expect("an answer");
    assert_eq!(handed, Handed::Token(Secret("Push ada/company".to_owned())));
}

/// Break: answer without a look at the caller's program.
#[test]
fn no_other_program_gets_one() {
    let refused = Refused {
        repo: "ada/company".to_owned(),
        token: Secret("old".to_owned()),
    };
    let other = OtherProgram::runs();
    let desk = Desk::new(Roster::Member);
    let why = desk
        .ask::<TokenRoute>(other.id(), &pushes())
        .expect_err("a refusal");
    let forgets = desk.ask::<ForgetRoute>(other.id(), &refused);
    assert!(why.contains("the installed co alone"), "{why}");
    assert!(forgets.is_err() && desk.app.forgot.lock().expect("the list").is_empty());
}

/// Break: mint a push where the owner's login pushes.
#[test]
fn a_push_that_is_not_the_app_s_gets_none() {
    let desk = Desk::new(Roster::Member);
    fs::remove_file(desk.build.path().join("app.toml")).expect("no App");
    let handed = desk
        .ask::<TokenRoute>(process::id(), &pushes())
        .expect("an answer");
    assert_eq!(
        handed,
        Handed::None("the App does not push to ada/company".to_owned())
    );
}
