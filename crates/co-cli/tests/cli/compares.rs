//! What a command asks the daemon of two commits, and whom it asks where the daemon tells nothing.

use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use co_core::Home;
use co_core::daemon::{Request, Socket, StoreId, StoreKind};
use co_fixtures::github::{FakeGitHub, REPO, Repo as _, TRUNK};
use co_fixtures::tasks::commit_id;
use co_github::carry::AsksDaemon;
use co_github::{Between, Compare, TellsCompares as _, ToldCompare};
use tempfile::TempDir;

use crate::ran::short_home;
use crate::stand_in::{Answer, StandIn};

/// Breaks: ask GitHub beside a daemon that tells, and the hourly limit goes; take its failed fetch for no answer, and
/// GitHub's shorter list decides; ask a daemon again that gave no answer, and each compare waits for it; or
/// refuse where no daemon is there or an older one knows no such question.
#[test]
fn a_command_asks_the_daemon_and_github_only_where_none_tells() {
    let origin = TempDir::new().expect("a folder");
    origin.path().init(TRUNK);
    let commit = |text: &str| {
        fs::write(origin.path().join("a.txt"), text).expect("a file");
        commit_id(&origin.path().commit_all(text))
    };
    let (base, head) = (commit("one\n"), commit("two\n"));
    let github = FakeGitHub::cloned(origin.path());
    let told = Compare {
        files: Vec::new(),
        merge_base: "the daemon's".to_owned(),
    };
    let cases: BTreeMap<&str, Option<Answer>> = BTreeMap::from([
        ("told", Some(Answer::of(&ToldCompare::Compared(told)))),
        (
            "never",
            Some(Answer::of(&ToldCompare::Never("no such commit".to_owned()))),
        ),
        (
            "not now",
            Some(Answer::of(&ToldCompare::NotNow("GitHub is away".to_owned()))),
        ),
        ("older", Some(Answer::refused("no route github.compare"))),
        ("none", None),
    ]);
    for (case, answer) in cases {
        let (home, tasks) = (short_home(), TempDir::new().expect("a store"));
        let questions = Arc::new(AtomicUsize::new(0));
        if let Some(answer) = answer {
            let stand_in = StandIn {
                home: home.path(),
                tasks: tasks.path(),
            };
            let (base, head, questions) = (base.clone(), head.clone(), Arc::clone(&questions));
            stand_in.serve(move |asked: Request<Between>| {
                assert_eq!((&asked.ask.base, &asked.ask.head), (&base, &head));
                questions.fetch_add(1, Ordering::Relaxed);
                answer.clone()
            });
        }
        let at = Home::at(home.path());
        let id = StoreId::of(tasks.path()).expect("the store's id");
        let daemon = AsksDaemon::at(Socket::of(&id, StoreKind::Copy(&at)).expect("a socket"));
        let compared = daemon.compare(&github, &REPO.parse().expect("a repository"), (&base, &head));
        match (case, compared) {
            ("told", Ok(compare)) => assert_eq!(compare.merge_base, "the daemon's"),
            ("never", Err(error)) => assert!(error.answered(), "{error}"),
            ("not now", Err(error)) => assert!(!error.answered(), "{error}"),
            ("older" | "none", Ok(compare)) => {
                assert_eq!(compare.merge_base, base.as_str());
                let again = daemon.compare(&github, &REPO.parse().expect("a repository"), (&base, &head));
                assert_eq!(again.expect("GitHub tells").merge_base, base.as_str());
                assert!(questions.load(Ordering::Relaxed) <= 1, "it asks that daemon once");
            }
            (case, compared) => panic!("{case}: {compared:?}"),
        }
    }
}
