//! Which reviews an open request needs, as each part of the daemon names them while the settings change.

use std::{
    sync::Arc,
    time::Duration,
};

use co_core::{
    Config,
    Decision,
    Globs,
    Group,
    PathRule,
    StaffLimits,
    daemon::Serves as _,
};
use co_fixtures::{
    github::{
        FakeGitHub,
        open_state,
    },
    settings::configured,
    tasks::{
        URL,
        pull,
    },
};
use co_github::{
    GitHub as _,
    MergeStatus,
    NoCarry,
};
use co_store::{
    Mover,
    settings::Settings,
    task::{
        KeptFiles,
        Tasks as _,
    },
};
use co_watch::{
    queues::Queues,
    standings::{
        OpenRequests,
        RequestSources,
        TurnsNow,
    },
};

use crate::calls::{
    ARCHITECT,
    AUTHOR,
    FIRST,
    LEAD,
    PASSED,
    Seats,
};

/// PR 9 as each part of the daemon reads it.
struct Parts {
    seats: Seats,
    github: Arc<FakeGitHub>,
    requests: Arc<OpenRequests>,
    files: KeptFiles,
}

impl Parts {
    /// PR 9 with every review that the sample settings ask for.
    fn approved() -> Parts {
        let seats = Seats::of(PASSED);
        for (by, role) in [
            (AUTHOR, "developer"),
            (FIRST, "developer"),
            (LEAD, "team-lead"),
        ] {
            seats.verdict(by, role, Decision::Approve);
        }
        let mut github = FakeGitHub::from(PASSED);
        let state = open_state(MergeStatus::Clean);
        github.merge_state.insert(URL.to_owned(), state);
        Parts {
            requests: Arc::new(OpenRequests::of(Arc::clone(&seats.desk.room))),
            github: Arc::new(github),
            files: KeptFiles::default(),
            seats,
        }
    }

    /// The daemon goes by `config` from now on, and its thread looks at GitHub once.
    fn goes_by(&mut self, config: Config) -> Settings {
        let settings = configured(config, StaffLimits::default());
        self.seats.duty.settings = settings.clone();
        let github = Arc::clone(&self.github);
        let looks = RequestSources {
            store: Arc::clone(self.seats.desk.store.reading()),
            settings: settings.clone(),
            github: self.github.clone(),
            carry: self.seats.desk.carry(&self.github),
            checks: Box::new(move |prs| github.checks(prs)),
        };
        let look = || self.requests.look(&looks, &self.files).expect("a look");
        look();
        self.requests
            .list(&looks, &self.files, self.requests.changes());
        settings
    }

    /// Whether the last look found it at its merge.
    fn is_at_merge(&self) -> bool {
        let told = self.requests.told();
        told.of(&pull(URL)).is_some_and(|one| one.merge.is_some())
    }

    /// The reviews that wait: by the turn that the page and `co next` show, and in the queue.
    fn waits(&self, settings: &Settings) -> [Vec<Group>; 2] {
        let now = TurnsNow {
            told: self.requests.told(),
            set: settings.now(),
        };
        let store = self.seats.desk.store.reading();
        let listing = store.tasks().expect("the tasks");
        let task = listing.iter().next().expect("a task");
        let Ok(turn) = task.turns(&mut NoCarry).by(&now).turn(&pull(URL));
        let turn = match turn.expect("an open request").mover(store.now().into()) {
            Some(Mover::Reviewers(groups)) => groups,
            None => Vec::new(),
            other => panic!("{other:?} has the move"),
        };
        let queues = Queues {
            store: Arc::clone(store),
            standings: Arc::clone(&self.requests),
            settings: settings.clone(),
        };
        let queued = queues.serve(()).expect("the queue").queue;
        [
            turn,
            queued.lines.into_iter().map(|line| line.roles).collect(),
        ]
    }
}

/// Breaks: go by what the last verdict wrote down, in the turn or in the queue, and nobody there waits for the architect
/// who is called; keep a task's reading while the settings change, and the request stays at its merge; or let files that
/// came after a look wait for the next one's time.
#[test]
fn a_changed_rule_calls_the_reader_whom_the_page_and_the_queue_name() {
    let mut parts = Parts::approved();
    let mut config = parts.seats.duty.settings.now().config.clone();
    let settings = parts.goes_by(config.clone());
    let soon = Duration::from_secs(15);
    assert_eq!(parts.requests.told().rest(), soon, "its files are new");
    assert_eq!(parts.seats.called(), Vec::<String>::new());
    assert!(parts.is_at_merge());
    assert_eq!(parts.waits(&settings), [Vec::<Group>::new(), Vec::new()]);

    config.routing.paths.push(PathRule {
        repo: "*".to_owned(),
        globs: Globs::new(vec!["src/**".to_owned()]).expect("a glob"),
        importance: "design".to_owned(),
    });
    let settings = parts.goes_by(config);
    assert!(parts.requests.told().rest() > soon, "its files are known");
    assert_eq!(parts.seats.called(), [ARCHITECT]);
    assert!(!parts.is_at_merge());
    let architect = vec![vec!["architect".to_owned()]];
    assert_eq!(parts.waits(&settings), [architect.clone(), architect]);
}
