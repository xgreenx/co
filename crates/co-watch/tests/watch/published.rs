//! The releases that rows wait for: which are asked of GitHub, and what the log says of one that is out.

use std::sync::Arc;

use co_core::{Build, Config, ReleaseRef, WATCHER};
use co_fixtures::github::{Asked, FakeGitHub};
use co_fixtures::tasks::{TaskFolder, session};
use co_store::store::Store;
use co_store::task::{TaskFile, Tasks as _};
use co_watch::duty::Duty as _;
use co_watch::published::Releases;

const TASK: &str = "T-0001";
const OUT: &str = "https://github.com/ada/engine/releases/tag/v1.2.0";
const DRAFT: &str = "https://github.com/ada/engine/releases/tag/v1.3.0";

fn release(link: &str) -> ReleaseRef {
    link.parse().expect("a release's page")
}

/// A task whose rows wait for releases, and the duty that asks a GitHub for them.
struct Desk {
    tasks: TaskFolder,
    duty: Releases<FakeGitHub>,
}

impl Desk {
    /// One row for each release of `named`, on `github`.
    fn open(named: &[&str], github: FakeGitHub) -> Desk {
        let tasks = TaskFolder::open();
        tasks.create("a tool", &session("local_lead"));
        let rows: String = named
            .iter()
            .enumerate()
            .map(|(n, link)| format!("| Row{n} | dry-peer | {link} | waiting |\n"))
            .collect();
        let text = format!("| task | owner | after | state |\n|---|---|---|---|\n{rows}");
        let plan = tasks.root().join(TASK).join(TaskFile::Plan.to_string());
        std::fs::write(plan, text).expect("a plan");
        let config = Config::load(&Build::compiled()).expect("the build's config");
        let duty = Releases {
            store: Arc::new(Store::folder(tasks.root())),
            github: Arc::new(github),
            routing: config.routing,
        };
        Desk { tasks, duty }
    }

    /// One pass, which tells nobody; the releases that the task's log has as out then.
    fn pass(&mut self) -> Vec<ReleaseRef> {
        let now = "2026-12-22T14:00:00Z".parse().expect("a moment");
        let tells = self.duty.pass(&mut (), now).expect("a pass");
        assert!(tells.is_empty(), "the duty of the rows that waited tells: {tells:?}");
        let task = Store::folder(self.tasks.root()).load(TASK).expect("the task");
        assert!(task.events.iter().skip(1).all(|event| event.session == WATCHER));
        task.published.into_iter().collect()
    }
}

/// Breaks: record a release that is no more than a draft; ask for one again whose log has it, and each hour writes it
/// once more.
#[test]
fn a_release_is_recorded_once_it_is_out() {
    let github = FakeGitHub {
        published: [release(OUT)].into(),
        ..FakeGitHub::new()
    };
    let mut desk = Desk::open(&[OUT, DRAFT], github);
    assert_eq!(desk.pass(), [release(OUT)]);
    assert_eq!(desk.pass(), [release(OUT)]);
    let of = |link| desk.duty.github.count(&Asked::Published(release(link)));
    assert_eq!((of(OUT), of(DRAFT)), (1, 2));
}

/// Break: take a read that failed for a release that is out.
#[test]
fn a_release_that_does_not_read_is_not_out() {
    let github = FakeGitHub {
        published: [release(OUT)].into(),
        fail_after: Some(0),
        ..FakeGitHub::new()
    };
    assert_eq!(Desk::open(&[OUT], github).pass(), []);
}
