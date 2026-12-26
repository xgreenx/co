//! The authors of requests beyond as many as a repository may have: who hears of which, and how often.

use std::fs;
use std::sync::Arc;

use co_core::{At, Build};
use co_fixtures::github::{FakeGitHub, ci_at};
use co_fixtures::pr;
use co_fixtures::tasks::{HEAD, REPO, URL, linked, pull, session};
use co_github::{OpenPull, RollupState};
use co_messages::members::KeptStaff;
use co_watch::crowded::Crowded;
use co_watch::duty::Passed;

use crate::duties::Desk;

const TASK: &str = "T-0001";
const NOW: &str = "2026-12-17T10:05:00Z";
const LEAD: &str = "local_team-lead";
/// The team lead's requests.
const LEADS: &str = pr!(12);
const OLDEST: &str = pr!(5);

/// A repository that GitHub does not show.
const HIDDEN: &str = "acme/hidden";

/// The request `n`, which changes `file`, opened in the order of the numbers.
fn open(n: u64, file: &str) -> OpenPull {
    let opened = format!("2026-12-16T00:00:{n:02}+00:00");
    OpenPull {
        pr: pull(&format!("https://github.com/{REPO}/pull/{n}")),
        title: format!("Change {n}"),
        body: String::new(),
        draft: false,
        opened: opened.parse::<At>().expect("a time"),
        branch: format!("change-{n}"),
        fork: false,
        files: vec![file.to_owned()],
        passed: None,
    }
}

/// The staffed task, whose developer wrote PR 9 and whose team lead wrote PR 5 and PR 12, and the duty over its repository, where
/// two may be ready.
struct Crowding {
    desk: Desk,
    duty: Crowded<FakeGitHub>,
}

impl Crowding {
    fn new(requests: Vec<OpenPull>) -> Crowding {
        let desk = Desk::planned(&[]);
        desk.at(NOW);
        for request in [LEADS, OLDEST] {
            desk.tasks
                .append(TASK, &session(LEAD), linked(request), None)
                .expect("the link");
        }
        let build = desk.tasks.root().join("build");
        fs::create_dir_all(&build).expect("the settings' folder");
        let row = |repo: &str| {
            format!(
                "[[main]]\nrepo = \"{repo}\"\nbranch = \"main\"\nworkflows = {{}}\nrepair = \"30m\"\nmost_ready = 2\n"
            )
        };
        fs::write(build.join("runs.toml"), row(HIDDEN) + &row(REPO)).expect("the rows");
        let duty = Crowded {
            build: Build::at(build),
            staff: Arc::new(KeptStaff::of(Arc::clone(desk.store.reading()))),
            github: Arc::default(),
        };
        let mut crowding = Crowding { desk, duty };
        crowding.github(requests);
        crowding
    }

    fn github(&mut self, requests: Vec<OpenPull>) {
        let mut github = FakeGitHub::default();
        for one in requests.iter().filter(|one| one.passed.is_some()) {
            let ci = ci_at(HEAD, Some(RollupState::Success), &one.branch, "main");
            github.ci.insert(one.pr.to_string(), ci);
        }
        github.open_in.insert(REPO.to_owned(), requests);
        github.hidden.insert(HIDDEN.parse().expect("a repository"));
        self.duty.github = Arc::new(github);
    }

    /// Whom this turn told what.
    fn told(&mut self) -> Vec<(String, String)> {
        let Passed::Told(ids) = self.desk.duties.turn(&mut self.duty) else {
            panic!("the turn did not run")
        };
        let sent = ids.into_iter().map(|id| self.desk.room.logged(id));
        sent.map(|sent| (sent.to.join(" "), sent.text)).collect()
    }
}

/// Breaks: tell the author of the oldest; name a younger one to join; leave its author out; tell at each pass; or end the
/// pass at a repository that does not read.
#[test]
fn the_author_of_the_youngest_hears_once_which_older_one_to_join() {
    let mut crowding = Crowding::new(vec![open(12, "a.rs"), open(9, "a.rs"), open(5, "b.rs")]);
    let text = format!(
        "**{LEADS} goes into another request:** {REPO} has 3 that are ready or finished, and at most 2 may be.\n- **Nearest:** \
         {URL} (Change 9), dry-developer's; it changes `a.rs` too.\n- **Join it:** `co pr join {URL}`, from the folder of \
         your branch, puts your commits there, tells its author and closes yours.\n- Does yours merge within minutes, or that \
         one? Then leave it. This comes once."
    );
    assert_eq!(crowding.told(), [(LEAD.to_owned(), text)]);
    assert_eq!(crowding.told(), []);
}

/// Breaks: count a draft somebody still works on, or one that stands alone; or pass over a finished draft.
#[test]
fn only_what_is_done_and_may_be_joined_counts() {
    let draft = OpenPull {
        draft: true,
        ..open(12, "a.rs")
    };
    let with = |last: OpenPull| vec![open(5, "b.rs"), open(9, "a.rs"), last];
    let mut crowding = Crowding::new(with(draft.clone()));
    assert_eq!(crowding.told(), [], "its checks did not pass yet");
    crowding.github(with(OpenPull {
        body: "Alone: main is red".to_owned(),
        ..open(12, "a.rs")
    }));
    assert_eq!(crowding.told(), [], "it says why it stands alone");
    let passed = Some("2026-12-17T09:54:00+00:00".parse().expect("a time"));
    crowding.github(with(OpenPull { passed, ..draft }));
    assert_eq!(crowding.told().len(), 1, "nobody pushed for eleven minutes");
}
