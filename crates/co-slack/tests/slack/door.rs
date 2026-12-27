//! The door to the team: what passes it, and who may knock.

use std::{
    collections::VecDeque,
    sync::Mutex,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    RunError,
    daemon::{
        Caller,
        Daemon,
        Handler,
        Reply,
        Route,
        Unanswered,
    },
};
use co_slack::{
    Door,
    Doorkeeper,
    News,
    NewsId,
    NewsKind,
    NewsRoute,
    RulesRoute,
    SettingsRoute,
    Team,
};
use serde_json::value::{
    RawValue,
    to_raw_value,
};

use crate::{
    office::SETTINGS,
    say::posted,
};

/// A team that gives each ask of one route the next of its answers.
struct Gives<R: Route>(Mutex<VecDeque<R::Answer>>);

impl<R: Route> Gives<R> {
    fn these(answers: impl IntoIterator<Item = R::Answer>) -> Gives<R> {
        Gives(Mutex::new(answers.into_iter().collect()))
    }
}

impl<R: Route> Daemon for Gives<R> {
    fn ask_line(
        &self,
        route: &str,
        ask: &RawValue,
        _: Duration,
    ) -> Result<Box<RawValue>, Unanswered> {
        assert_eq!(route, R::NAME);
        let reply = R::reply(ask, |_| {
            self.0
                .lock()
                .expect("the answers")
                .pop_front()
                .ok_or("no more")
        });
        Ok(to_raw_value(&reply)?)
    }
}

/// Break: drop the arm that keeps the last settings.
#[test]
fn settings_that_do_not_read_leave_the_last_that_did() {
    let door = Door::at(Gives::<SettingsRoute>::these([
        SETTINGS.to_owned(),
        "[limits".to_owned(),
    ]));
    let first = door.settings().expect("settings");
    assert_eq!(door.settings().expect("the same"), first);
}

#[test]
fn without_settings_that_ever_read_there_are_none() {
    let door = Door::at(Gives::<SettingsRoute>::these(["[limits".to_owned()]));
    let shut = door.settings().expect_err("no settings");
    assert!(shut.0.starts_with("its settings do not read: "), "{shut}");
}

/// The team answers "none" once it has waited long enough; the application hears of nothing before there is news.
/// Break: return the first answer.
#[test]
fn news_is_asked_for_again_until_there_is_any() {
    let news = News {
        id: NewsId(7),
        what: NewsKind::Forget {
            message: posted("T0EXAMPLE/C0SHOP"),
        },
    };
    let door = Door::at(Gives::<NewsRoute>::these([
        vec![],
        vec![],
        vec![news.clone()],
    ]));
    assert_eq!(door.news(Some(NewsId(6))).expect("news"), [news]);
}

/// launchd's answer for the application's job.
struct Launchd(i32, &'static str);

impl CommandRunner for Launchd {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        Ok(Done {
            program: command.argv()[0].clone(),
            code: Some(self.0),
            signal: None,
            stdout: self.1.into(),
            stderr: Vec::new(),
        })
    }
}

/// The team behind the keeper.
struct Rules;

impl Handler for Rules {
    fn routes(&self) -> &'static [&'static str] {
        &[RulesRoute::NAME]
    }

    fn handle(&self, _: &Caller, _: &str, ask: &RawValue) -> Reply<Box<RawValue>> {
        RulesRoute::reply(ask, |()| Ok::<_, String>("Name the unit.".to_owned()))
    }
}

/// What the process `pid` hears at the door while launchd answers `launchd`.
fn knocks(pid: i32, launchd: Launchd) -> Reply<Box<RawValue>> {
    let keeper = Doorkeeper {
        label: "com.acme.slack".to_owned(),
        runner: launchd,
        handler: Rules,
    };
    let caller = Caller {
        pid,
        pid_version: 1,
    };
    keeper.handle(
        &caller,
        RulesRoute::NAME,
        &to_raw_value(&()).expect("an ask"),
    )
}

/// Break: answer without asking launchd.
#[test]
fn the_door_opens_for_the_process_launchd_runs_and_for_nobody_else() {
    const RUNNING: &str = "\tpid = 4711\n";
    assert!(matches!(
        knocks(4711, Launchd(0, RUNNING)),
        Reply::Answer(_)
    ));
    for (pid, launchd) in [
        (4712, Launchd(0, RUNNING)),
        (4711, Launchd(0, "\tstate = not running\n")),
        (4711, Launchd(113, RUNNING)),
    ] {
        let Reply::Refused(why) = knocks(pid, launchd) else {
            panic!("{pid} got in")
        };
        assert!(
            why.starts_with("this door is for com.acme.slack alone: "),
            "{why}"
        );
    }
}
