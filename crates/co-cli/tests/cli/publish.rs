//! `co publish` as each write starts it: a publish that refuses still tells the managers through the daemon.

use std::{
    collections::BTreeMap,
    ffi::OsString,
    fs,
    sync::mpsc::{
        self,
        Receiver,
    },
};

use co_cli::{
    Company,
    Context,
    cmd::task::TaskArgs,
};
use co_core::{
    Build,
    Env,
    SystemClock,
    company::remote,
    daemon::{
        Request,
        Route as _,
    },
};
use co_fixtures::{
    github::Repo,
    renamed::Renamed,
    tasks::TaskFolder,
};
use co_messages::envelope::{
    UnpublishedAsk,
    UnpublishedRoute,
};
use co_store::publish::Stall;
use tempfile::TempDir;

use crate::{
    ran::short_home,
    stand_in::{
        Answer,
        StandIn,
    },
};

/// A store, a home short enough for the daemon's socket, and a main checkout with no App settings, where the
/// publisher refuses before its run.
struct Case {
    folder: TaskFolder,
    home: TempDir,
    main: TempDir,
}

impl Case {
    fn open() -> Case {
        let main = TempDir::new().expect("a checkout");
        main.path().init("main");
        fs::create_dir_all(main.path().join("build")).expect("the build folder");
        let folder = TaskFolder::open();
        folder.staffed();
        Case {
            folder,
            home: short_home(),
            main,
        }
    }

    /// A daemon at the store's socket that refuses each ask, as one does a backlog not yet late: what it was asked.
    fn daemon(&self) -> Receiver<Request<UnpublishedAsk>> {
        let stand_in = StandIn {
            home: self.home.path(),
            tasks: self.folder.root(),
        };
        let (asked, asks) = mpsc::channel();
        stand_in.serve(move |request| {
            asked.send(request).ok();
            Answer::refused("not late")
        });
        asks
    }

    /// `co publish` on this case's store, run in-process.
    fn publish(&self) -> Result<(), String> {
        let env = Env(BTreeMap::from([
            (
                OsString::from("CO_STORE"),
                self.folder.root().as_os_str().to_owned(),
            ),
            (
                OsString::from("HOME"),
                self.home.path().as_os_str().to_owned(),
            ),
        ]));
        let mut out = Vec::new();
        let mut ctx = Context {
            company: Company::new(
                &env,
                Build::at(self.main.path().join("build")),
                SystemClock,
            ),
            out: &mut out,
        };
        ctx.run(TaskArgs::Publish)
            .map(drop)
            .map_err(|e| e.to_string())
    }
}

/// Without the App's settings no push starts, so every write's publisher refuses the same way: each refusal asks the
/// daemon to tell the managers of a failing publish, which it does once the backlog is late.
#[test]
fn a_publish_refused_before_its_run_asks_the_daemon_to_tell_the_managers() {
    let case = Case::open();
    let asks = case.daemon();

    let refused = case.publish().expect_err("no App settings");

    assert!(refused.contains(".claude/settings.json"), "{refused}");
    let asked = asks.try_recv().expect("an ask before the refusal");
    assert_eq!(asked.route, UnpublishedRoute::NAME);
    assert_eq!(
        asked.ask,
        UnpublishedAsk {
            stall: Stall::Failing
        }
    );
    assert!(asks.try_recv().is_err(), "one ask");
}

/// The suite runs this again as a program of a company without a repository on GitHub. Break: refuse there for want of an
/// App, or tell the managers of a push that nobody owes.
#[test]
fn a_company_without_a_remote_has_nothing_to_publish() {
    if remote() {
        let alone = Renamed::alone().expect("the company");
        let test = "publish::a_company_without_a_remote_has_nothing_to_publish";
        return alone.passes(&[test]).expect("it runs");
    }
    let case = Case::open();
    let asks = case.daemon();

    assert_eq!(case.publish(), Ok(()));

    assert!(asks.try_recv().is_err(), "nobody is told");
}
