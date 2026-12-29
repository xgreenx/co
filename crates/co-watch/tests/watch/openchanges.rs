//! Which changes are open for review in a company whose code no server holds.

use std::sync::Arc;

use co_core::{
    Body,
    ChangeId,
    ChangeOpened,
    PrSettled,
    PrState,
    Repo,
    Sha,
    StaffLimits,
    company::Place,
};
use co_fixtures::{
    github::{
        FakeGitHub,
        REPO,
        TRUNK,
        ci_at,
    },
    settings::settings,
    tasks::{
        TaskFolder,
        commit_id,
        linked,
        session,
    },
};
use co_github::{
    Carry,
    Ci,
    GitHub as _,
    KeptCarry,
    Known,
    Login,
};
use co_messages::{
    members::KeptStaff,
    messages::room::{
        Part,
        Room,
    },
};
use co_store::task::KeptFiles;
use co_watch::{
    callersindex::{
        ReviewBase,
        Reviewed as _,
        UnderReview,
    },
    openchanges::{
        Here,
        OpenChanges,
        ReviewName,
    },
    standings::{
        OpenRequests,
        RequestSources,
    },
};

use crate::moves::room;

/// The repository `this.computer/shop`, one task of its company, and no pull request anywhere.
pub(crate) struct Shop {
    tasks: TaskFolder,
    task: String,
    /// Where the changes of the tasks count.
    pub(crate) room: Arc<Room>,
    /// What GitHub told.
    pub(crate) requests: Arc<OpenRequests>,
    /// What tells the open changes.
    pub(crate) open: Arc<OpenChanges>,
}

impl Shop {
    pub(crate) fn new() -> Shop {
        let tasks = TaskFolder::open();
        let task = tasks.create("Brakes", &session("local_manager")).id;
        let room = room(&tasks.suite().root().join("room"));
        let requests = Arc::new(OpenRequests::of(Arc::clone(&room)));
        let place = Place {
            repo: Shop::repo(),
            checkout: "shop".to_owned(),
            main: "trunk".to_owned(),
        };
        Shop {
            open: Arc::new(OpenChanges {
                requests: Arc::clone(&requests),
                staff: Arc::new(KeptStaff::of(Arc::clone(tasks.shared().reading()))),
                here: Here {
                    places: vec![place],
                },
            }),
            tasks,
            task,
            room,
            requests,
        }
    }

    pub(crate) fn repo() -> Repo {
        "this.computer/shop".parse().expect("a repository")
    }

    /// The daemon looks at GitHub, where nothing is.
    pub(crate) fn looks(&self) {
        self.looks_at(FakeGitHub::new());
    }

    pub(crate) fn looks_at(&self, github: impl Into<Arc<FakeGitHub>>) -> RequestSources {
        let github = github.into();
        let reading = Arc::clone(&github);
        let known = self.tasks.suite().root().join("known");
        let looks = RequestSources {
            store: Arc::clone(self.tasks.shared().reading()),
            settings: settings(StaffLimits::default()),
            github: github.clone(),
            carry: Arc::new(KeptCarry::new(
                github,
                Known::new(&known),
                Carry::monotonic(),
            )),
            checks: Box::new(move |prs| reading.checks(prs)),
        };
        self.requests
            .look(&looks, &KeptFiles::default())
            .expect("a look");
        looks
    }

    pub(crate) fn write(&self, body: Body) {
        self.tasks
            .append(&self.task, &session("local_developer"), body, None)
            .expect("an event");
        self.room.moved(Part::Store);
    }

    /// The author opens the change `C-0001` at `head`.
    pub(crate) fn opens(&self, head: &Sha) {
        let opened = ChangeOpened {
            change: ChangeId::after(0),
            repo: Shop::repo(),
            branch: "brakes".to_owned(),
            base: commit_id("a"),
            head: head.clone(),
        };
        self.write(opened.into());
    }

    fn told(&self) -> Vec<UnderReview> {
        let told = self.open.under_review(&Shop::repo());
        told.expect("the tasks read")
    }
}

/// Breaks, each in turn: tell the head of the first opening; compare it with a branch, whose newest commit may hold it; or
/// go on telling a change that is merged.
#[test]
fn a_change_is_told_at_its_newest_head_until_it_is_merged() {
    let shop = Shop::new();
    assert_eq!(shop.told(), []);
    let (first, second) = (commit_id("b"), commit_id("c"));
    shop.opens(&first);
    shop.opens(&second);
    let expected = UnderReview {
        name: ReviewName::Change(Shop::repo(), ChangeId::after(0)),
        head: second,
        base: ReviewBase::Commit(commit_id("a")),
        below: None,
        ours: true,
        branch: None,
        draft: false,
        pushed: None,
    };
    assert_eq!(shop.told(), [expected]);
    let merged = PrSettled {
        url: ChangeId::after(0).into(),
        state: PrState::Merged,
    };
    shop.write(merged.into());
    assert_eq!(shop.told(), []);
}

/// Breaks: let a branch stand on a request that a stranger opened, on one from a fork, or on one that goes into the branch of
/// another.
#[test]
fn a_branch_stands_only_on_one_of_ours_that_goes_into_the_default_branch() {
    let shop = Shop::new();
    let mut github = FakeGitHub::new();
    let onto = |base: &str| ci_at("d", None, "wheels", base);
    let cases = [
        (onto(TRUNK), Some("wheels".to_owned())),
        (onto("frames"), None),
        (
            Ci {
                opener: Login::from("passer-by"),
                ..onto(TRUNK)
            },
            None,
        ),
        (
            Ci {
                cross: true,
                ..onto(TRUNK)
            },
            None,
        ),
    ];
    for (number, (ci, _)) in (1..).zip(&cases) {
        let request = format!("https://github.com/{REPO}/pull/{number}");
        shop.write(linked(&request));
        github.ci.insert(request, ci.clone());
    }
    let looks = shop.looks_at(github);
    shop.requests.list_open(&looks);
    let told = shop
        .requests
        .under_review(&REPO.parse().expect("a repository"));
    let below = told.expect("a look").into_iter().map(|one| one.below);
    let expected = cases.map(|(_, below)| below);
    assert_eq!(below.collect::<Vec<_>>(), expected);
}

/// What the builds left of a repository that is not named is removed. Break: name the repositories of this computer while
/// the requests at GitHub are not known, and each start removes all that was built for those.
#[test]
fn no_repository_is_named_before_the_first_look_at_github() {
    let shop = Shop::new();
    assert_eq!(shop.open.repositories(), [].into());
    shop.looks();
    assert_eq!(shop.open.repositories(), [Shop::repo()].into());
}

/// The files of the daemon name what is under review by these texts. Break: write a request otherwise than by its link.
#[test]
fn a_name_reads_as_it_is_written() {
    let request = "https://github.com/o/r/pull/7";
    for text in [request, "C-0012 of this.computer/shop"] {
        let name: ReviewName = text.parse().expect("a name");
        assert_eq!(name.to_string(), text);
        assert_eq!(name.pull_request().is_some(), text == request);
    }
    for text in ["", "C-0012", "C-0012 of ", "7 of o/r", "C-0012 of o/r of x"] {
        assert!(text.parse::<ReviewName>().is_err(), "{text:?}");
    }
}
