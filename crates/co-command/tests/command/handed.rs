//! The App's tokens as the daemon hands them out, and what a program does where it hands out none.

use std::{
    cell::{
        Cell,
        RefCell,
    },
    path::PathBuf,
    time::Duration,
};

use co_command::ghapp::{
    Age,
    AppError,
    Elsewhere,
    Mint,
    Scope,
    handed::{
        ByDaemon,
        ForgetRoute,
        Handed,
        Refused,
        Secret,
        TokenRoute,
        Wanted,
    },
};
use co_core::daemon::{
    Daemon,
    Reply,
    Route as _,
    Unanswered,
};
use co_github::CountedCall;
use serde_json::value::{
    RawValue,
    to_raw_value,
};

/// A daemon that answers each ask of a token alike; none for one that refuses the caller.
struct Hands {
    answer: Option<Handed>,
    wanted: RefCell<Vec<Wanted>>,
    forgot: RefCell<Vec<Refused>>,
}

impl Hands {
    fn new(answer: Option<Handed>) -> Hands {
        Hands {
            answer,
            wanted: RefCell::default(),
            forgot: RefCell::default(),
        }
    }
}

impl Daemon for &Hands {
    fn ask_line(
        &self,
        route: &str,
        ask: &RawValue,
        _: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        let Some(answer) = &self.answer else {
            return Ok(to_raw_value(&Reply::<()>::Refused(
                "another program".to_owned(),
            ))?);
        };
        match route {
            TokenRoute::NAME => {
                self.wanted
                    .borrow_mut()
                    .push(serde_json::from_str(ask.get())?);
                Ok(to_raw_value(&Reply::Answer(answer))?)
            }
            ForgetRoute::NAME => {
                self.forgot
                    .borrow_mut()
                    .push(serde_json::from_str(ask.get())?);
                Ok(to_raw_value(&Reply::Answer(()))?)
            }
            other => panic!("no route {other}"),
        }
    }
}

/// What mints beside the key, which this program may read or not.
#[derive(Default)]
struct Own {
    closed: bool,
    asked: Cell<usize>,
}

impl Own {
    fn mint(&self) -> Result<String, AppError> {
        self.asked.set(self.asked.get() + 1);
        match self.closed {
            true => Err(AppError::KeyUnread {
                key: PathBuf::from("app.pem"),
                source: std::io::ErrorKind::PermissionDenied.into(),
            }),
            false => Ok("own".to_owned()),
        }
    }
}

impl Mint for &Own {
    fn token(&self, _: &str, _: Scope) -> Result<String, AppError> {
        self.mint()
    }

    fn reading(&self, _: &str, _: Age) -> Result<String, AppError> {
        self.mint()
    }

    fn forget(&self, _: &str, _: &str) -> Result<(), AppError> {
        self.mint().map(drop)
    }
}

/// Break: mint first, or ask for another repository, scope or age than the call's; or leave out what it asks.
#[test]
fn the_daemon_hands_the_token_and_the_key_is_not_touched() {
    let daemon = Hands::new(Some(Handed::Token(Secret("handed".to_owned()))));
    let own = Own::default();
    let call = CountedCall::by(&["pr", "view"]);
    let app = ByDaemon {
        daemon: Some(&daemon),
        own: &own,
        call: Some(call.clone()),
    };
    assert_eq!(
        app.token("ada/company", Scope::Push).expect("a token"),
        "handed"
    );
    assert_eq!(app.reading("ada", Age::New).expect("a token"), "handed");
    app.forget("ada/company", "handed")
        .expect("it is forgotten");
    assert_eq!(
        daemon.wanted.take(),
        [
            Wanted::Repo {
                repo: "ada/company".to_owned(),
                scope: Scope::Push,
                call: Some(call.clone()),
            },
            Wanted::Account {
                account: "ada".to_owned(),
                age: Age::New,
                call: Some(call),
            },
        ]
    );
    let refused = Refused {
        repo: "ada/company".to_owned(),
        token: Secret("handed".to_owned()),
    };
    assert_eq!(daemon.forgot.take(), [refused]);
    assert_eq!(own.asked.get(), 0);
}

/// Break: mint where the daemon says no, or lose whether another try may help.
#[test]
fn the_daemon_s_no_stands_and_keeps_its_kind() {
    let no = |error: AppError| {
        let daemon = Hands::new(Some(Err(error).into()));
        let own = Own::default();
        let app = ByDaemon {
            daemon: Some(&daemon),
            own: &own,
            call: None,
        };
        let answered = (
            app.reads("ada", Age::Kept, Elsewhere::Nothing),
            app.token("ada/company", Scope::Talk),
        );
        assert_eq!(own.asked.get(), 0);
        (answered.0, answered.1.expect_err("no token"))
    };
    let not_installed = AppError::NotInstalled {
        owner: "ada".to_owned(),
        installed: vec!["acme".to_owned()],
    };
    let (reads, error) = no(not_installed);
    assert!(reads.expect("no error").is_none(), "gh's own login reads");
    assert!(matches!(error, AppError::NotInstalled { .. }), "{error}");
    let (reads, error) = no(AppError::NoKey(PathBuf::from("app.pem")));
    assert!(
        matches!(reads, Err(AppError::NoKey(_))),
        "a missing key is told"
    );
    assert!(matches!(error, AppError::NoKey(_)), "{error}");
    let (_, error) = no(AppError::Unreached {
        method: "POST".to_owned(),
        url: "u".to_owned(),
        said: "no network".to_owned(),
    });
    assert!(
        error.unanswered() && error.to_string().ends_with("POST u: no network"),
        "{error}"
    );
    let (_, error) = no(AppError::NoEnd);
    assert!(
        !error.unanswered() && error.to_string().ends_with("names no expires_at"),
        "{error}"
    );
}

/// Where the daemon refuses or none runs, the program mints where the key is open to it, and else says
/// what the daemon said. Break: end at the daemon's refusal, or say that the key does not read.
#[test]
fn where_the_daemon_answers_no_token_the_key_s_reader_mints() {
    let refuses = Hands::new(None);
    let own = Own::default();
    for daemon in [Some(&refuses), None] {
        let app = ByDaemon {
            daemon,
            own: &own,
            call: None,
        };
        assert_eq!(
            app.token("ada/company", Scope::Push).expect("a token"),
            "own"
        );
        assert_eq!(app.reading("ada", Age::Kept).expect("a token"), "own");
        app.forget("ada/company", "own").expect("it is forgotten");
    }
    let closed = Own {
        closed: true,
        ..Own::default()
    };
    let app = ByDaemon {
        daemon: Some(&refuses),
        own: &closed,
        call: None,
    };
    let error = app
        .token("ada/company", Scope::Push)
        .expect_err("no token")
        .to_string();
    assert_eq!(error, "the co daemon hands out no token: another program");
}

/// Break: derive its `Debug`.
#[test]
fn no_log_of_an_answer_holds_the_token() {
    let handed = Handed::Token(Secret("ghs_1".to_owned()));
    let refused = Refused {
        repo: "ada/company".to_owned(),
        token: Secret("ghs_1".to_owned()),
    };
    let told = format!("{handed:?} {refused:?}");
    assert!(
        !told.contains("ghs_1") && told.contains("ada/company"),
        "{told}"
    );
}
