//! The releases that rows wait for: which are asked of GitHub, and what the log says of one that is out.

use std::{
    collections::BTreeSet,
    sync::Arc,
};

use co_core::{
    ReleaseRef,
    StaffLimits,
    WATCHER,
};
use co_fixtures::{
    github::{
        Asked,
        FakeGitHub,
    },
    settings::settings,
    tasks::{
        TaskFolder,
        session,
    },
};
use co_store::{
    Need,
    What,
    store::Store,
    task::{
        TaskFile,
        Tasks as _,
    },
};
use co_watch::{
    duty::{
        Duty as _,
        Tell,
    },
    published::Releases,
};

use crate::duties;

const TASK: &str = "T-0001";
const OUT: &str = "https://github.com/ada/engine/releases/tag/v1.2.0";
const DRAFT: &str = "https://github.com/ada/engine/releases/tag/v1.3.0";

fn release(link: &str) -> ReleaseRef {
    match Need::of(link).what {
        What::Release(release) => release,
        other => panic!("{link} is no release's page: {other:?}"),
    }
}

/// A task whose rows wait for releases, and the duty that asks a GitHub for them.
struct Desk {
    tasks: TaskFolder,
    /// Whose messages the asks are.
    company: duties::Desk,
    duty: Releases<FakeGitHub>,
    /// What the duty told before.
    told: BTreeSet<ReleaseRef>,
}

impl Desk {
    /// One row for each release of `named`, on `github`.
    fn open(named: &[&str], github: FakeGitHub) -> Desk {
        let (tasks, company) = (TaskFolder::open(), duties::Desk::new());
        tasks.create("a tool", &session("local_lead"));
        let rows: String = named
            .iter()
            .enumerate()
            .map(|(n, link)| format!("| Row{n} | dry-peer | {link} | waiting |\n"))
            .collect();
        let text = format!("| task | owner | after | state |\n|---|---|---|---|\n{rows}");
        let plan = tasks.root().join(TASK).join(TaskFile::Plan.to_string());
        std::fs::write(plan, text).expect("a plan");
        let duty = Releases {
            store: Arc::new(Store::folder(tasks.root())),
            github: Arc::new(github),
            room: Arc::clone(&company.room),
            settings: settings(StaffLimits::default()),
        };
        Desk {
            tasks,
            company,
            duty,
            told: BTreeSet::new(),
        }
    }

    /// What one pass tells.
    fn tells(&mut self) -> Vec<Tell> {
        let now = "2026-12-22T14:00:00Z".parse().expect("a moment");
        self.duty.pass(&mut self.told, now).expect("a pass")
    }

    /// One pass, which tells nobody; the releases that the task's log has as out then.
    fn pass(&mut self) -> Vec<ReleaseRef> {
        let tells = self.tells();
        assert!(
            tells.is_empty(),
            "the duty of the rows that waited tells: {tells:?}"
        );
        let task = Store::folder(self.tasks.root())
            .load(TASK)
            .expect("the task");
        assert!(
            task.events
                .iter()
                .skip(1)
                .all(|event| event.session == WATCHER)
        );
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

/// Breaks: ask only for the releases that rows name, and an ask parked until another stays out for good; return one whose
/// release is a draft still.
#[test]
fn an_ask_parked_until_a_release_no_row_names_comes_back_once_it_is_out_or_hidden() {
    let github = FakeGitHub {
        published: [release(OUT)].into(),
        hidden: ["ada/secret".parse().expect("a repository")].into(),
        ..FakeGitHub::new()
    };
    let mut desk = Desk::open(&[], github);
    let secret = "https://github.com/ada/secret/releases/tag/v1";
    let [out, _, hidden] = [("M-200101", OUT), ("M-200102", DRAFT), ("M-200103", secret)]
        .map(|(id, need)| desk.company.parks(id, need));
    assert_eq!(desk.company.queue(), []);
    assert_eq!(desk.pass(), [], "no task records it");
    assert_eq!(desk.company.queue(), [out, hidden]);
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

/// Breaks, each in turn: tell nobody, and the row waits for good unheard; tell it at each pass; or keep quiet where the
/// repository was shown in between.
#[test]
fn a_lead_hears_once_of_a_release_whose_repository_github_hides() {
    let hiding = || FakeGitHub {
        hidden: ["ada/engine".parse().expect("a repository")].into(),
        ..FakeGitHub::new()
    };
    let mut desk = Desk::open(&[OUT], hiding());
    let told = desk.tells();
    let [
        Tell {
            text,
            notice: false,
            ..
        },
    ] = &told[..]
    else {
        panic!("one question: {told:?}");
    };
    assert!(
        text.starts_with(TASK) && text.contains("`release:ada/engine@v1.2.0`"),
        "{text}"
    );
    assert_eq!(desk.tells(), []);
    desk.duty.github = Arc::new(FakeGitHub::new());
    assert_eq!(desk.tells(), []);
    desk.duty.github = Arc::new(hiding());
    assert_eq!(desk.tells(), told);
}
