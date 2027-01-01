//! The requests that people open: which make a review task, what stands in it, and how a lead lets in an older one.

use std::{
    fs,
    path::Path,
    sync::Arc,
};

use co_core::{
    Body,
    Build,
    Config,
    Created,
    Decision,
    PrCoworkers,
    PrLinked,
    PrSettled,
    PrState,
    PullRequestRef,
    PushLetGo,
    PushRef,
    Refusal,
    StaffLimits,
    Verdict,
};
use co_fixtures::{
    github::{
        FakeGitHub,
        OWNER_LOGIN,
        app,
        head_by,
    },
    settings::settings,
    tasks::{
        BASE_TIP,
        HEAD,
        REPO,
        TaskFolder,
        commit_id,
        pull,
        session,
        step,
        subject,
        verdict_of,
    },
};
use co_github::{
    Association,
    Head,
    Login,
    SearchHit,
    SearchKind,
    github::pull_request::Account,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        record::{
            PrHold,
            Record,
        },
        room::Room,
    },
};
use co_store::{
    roster::Session,
    settings::{
        Settings,
        SettingsSet,
    },
    store::{
        Store,
        Writer,
    },
    task::{
        LoadError,
        NoCarry,
        Step,
        Task,
        Tasks as _,
    },
};
use co_watch::theirs::{
    OpensReviews,
    TheirRequests,
    Unread,
};
use jiff::SignedDuration;
use tempfile::TempDir;

/// A request that no task links.
const NEW: &str = "https://github.com/acme/site/pull/31";

/// Opens a task in the store that links the request, led as asked.
pub(crate) struct Opens(pub(crate) Arc<Store>);

impl Opens {
    /// The messages of a company where nobody wrote one yet, in `folder`.
    pub(crate) fn room(folder: &Path) -> Arc<Room> {
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let started = "2026-12-17T08:00:00+00:00".parse().unwrap();
        fs::create_dir_all(folder).unwrap();
        let own = TempDir::new_in(folder).unwrap().keep();
        let mailroom = Mailroom::start(&own.join("messages"), &history, started);
        Arc::new(Room::of(mailroom.unwrap()))
    }

    /// The folder `from` with all it holds, at `to`.
    fn copies(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let (from, to) = (entry.path(), to.join(entry.file_name()));
            match from.is_dir() {
                true => Opens::copies(&from, &to),
                false => drop(fs::copy(&from, &to).unwrap()),
            }
        }
    }

    /// The settings of the build, by which the requests of `account` make a task from 08:00 of 17 December on.
    pub(crate) fn settings(root: &Path, account: &str) -> Build {
        let copy = root.join("settings");
        Opens::copies(Build::compiled().path(), &copy);
        let reviews = copy.join("reviews.toml");
        let text = fs::read_to_string(&reviews).unwrap();
        let theirs = format!(
            "{text}\n[theirs]\norganisations = [\"{account}\"]\nsince = \"2026-12-17T08:00:00+00:00\"\n"
        );
        fs::write(&reviews, theirs).unwrap();
        Build::at(copy)
    }
}

impl OpensReviews for Opens {
    fn opens(
        &self,
        pr: &PullRequestRef,
        head: &Head,
        (_, lead): (&str, &str),
    ) -> Result<Option<String>, Refusal> {
        assert_eq!(lead, "local_team-lead");
        let set = settings(StaffLimits::default()).now();
        let created = Created {
            title: head.title.clone(),
            repos: vec![pr.repo.to_string()],
            differs: None,
        };
        let linked = PrLinked {
            url: pr.clone().into(),
            author: head.author.to_string(),
        };
        let watcher = Session::watcher();
        self.0
            .write(|write| {
                let mut carry = NoCarry;
                let writer = Writer {
                    session: &watcher,
                    routing: &set.config.routing,
                    carry: &mut carry,
                };
                let id = write
                    .create(created.clone(), "It is read.", writer, &set.build)?
                    .id;
                let writer = Writer {
                    session: &watcher,
                    routing: &set.config.routing,
                    carry: &mut NoCarry,
                };
                write.append(&id, linked.clone().into(), writer, None)?;
                Ok::<_, LoadError>(Some(id))
            })
            .map_err(Refusal::of)
    }
}

struct Reviews {
    folder: TaskFolder,
    room: Arc<Room>,
    theirs: TheirRequests,
}

impl Reviews {
    fn new() -> Reviews {
        let folder = TaskFolder::open();
        let standing = folder.staffed().id;
        let account = REPO.split('/').next().unwrap();
        let build = Opens::settings(folder.suite().root(), account);
        let room = Opens::room(folder.suite().root());
        let store = Arc::clone(folder.shared());
        let theirs = TheirRequests {
            staff: Arc::new(KeptStaff::of(Arc::clone(store.reading()))),
            opens: Arc::new(Opens(store)),
            room: Arc::clone(&room),
            settings: Settings::from(SettingsSet {
                config: Config::load(&build).unwrap(),
                build,
                limits: StaffLimits::default(),
            }),
            standing: Some(standing).into(),
        };
        Reviews {
            folder,
            room,
            theirs,
        }
    }

    /// A task that linked it is closed, with a verdict on the commit `read`, after the request itself closed.
    fn closed(&self, read: &str) {
        let manager = session("local_manager");
        let task = self.folder.create("An older review", &manager).id;
        let linked = PrLinked {
            url: new().into(),
            author: "bo".to_owned(),
        };
        let judged = Verdict {
            subject: subject(&new().to_string()).into(),
            sha: Some(commit_id(read)),
            ..verdict_of("developer", Decision::Approve)
        };
        let settled = PrSettled {
            url: new().into(),
            state: PrState::Closed,
        };
        for body in [
            linked.into(),
            PrCoworkers { url: new() }.into(),
            judged.into(),
            settled.into(),
            step(Step::Done, "its review is over"),
        ] {
            self.folder.append(&task, &manager, body, None).unwrap();
        }
    }

    fn held(&self) {
        let hold = PrHold {
            pr: new(),
            by: "local_manager".into(),
            at: "2026-12-17T10:00:00+00:00".parse().unwrap(),
            reason: "It waits for a word.".into(),
            finder: None,
        };
        self.room.add(vec![Record::PrHeld(hold)]).unwrap();
    }

    fn refuses(&self, head: Head) -> String {
        let refused = self.theirs.begins(&Reviews::shown(head), &new());
        refused.unwrap_err().to_string()
    }

    fn takes(&self, head: &Head) -> bool {
        self.theirs.takes(&new(), head).unwrap()
    }

    fn made(&self) -> Vec<Task> {
        let listing = self.folder.store().tasks().unwrap();
        let made = listing.iter().filter(|task| task.prs.contains_key(&new()));
        made.cloned().collect()
    }

    /// What GitHub shows of it.
    fn shown(head: Head) -> FakeGitHub {
        let mut github = FakeGitHub::new();
        github.head_states.insert(new().to_string(), head);
        github
    }
}

/// The request, in the repository of the settings.
fn new() -> PullRequestRef {
    pull(&NEW.replace("acme/site", REPO))
}

/// Breaks: make a second task at the second event; or leave out the owner's own requests.
#[test]
fn a_persons_request_makes_one_task() {
    for author in ["bo", OWNER_LOGIN] {
        let reviews = Reviews::new();
        let head = head_by(author, HEAD);
        assert!(reviews.takes(&head));
        assert!(!reviews.takes(&head), "a task links it");
        assert_eq!(reviews.made().len(), 1);
    }
}

/// Breaks: make a task of a draft, of what is over, of a stranger's, a bot's or our own request, of one that somebody holds, or of
/// one that was ready before the switch.
#[test]
fn no_other_request_makes_a_task_by_itself() {
    let bo = || head_by("bo", HEAD);
    let none = [
        Head {
            draft: true,
            ..bo()
        },
        Head {
            state: PrState::Merged,
            ..bo()
        },
        Head {
            member: false,
            ..bo()
        },
        Head {
            author: app(),
            ..bo()
        },
        Head {
            author: Login::from("dependabot[bot]"),
            ..bo()
        },
        Head {
            ready_since: "2026-12-17T07:59:00+00:00".parse().unwrap(),
            ..bo()
        },
    ];
    let reviews = Reviews::new();
    for head in none {
        assert!(!reviews.takes(&head), "{head:?}");
    }
    let owners = head_by(OWNER_LOGIN, HEAD);
    let gone = PushLetGo {
        push: PushRef {
            repo: REPO.parse().unwrap(),
            branch: owners.branch.clone(),
        },
        sha: commit_id(HEAD),
        base: commit_id(HEAD),
    };
    let standing = reviews.theirs.standing.now().as_ref().clone().unwrap();
    reviews
        .folder
        .append(&standing, &session("local_manager"), Body::from(gone), None)
        .unwrap();
    assert!(!reviews.takes(&owners), "we pushed it");
    reviews.held();
    assert!(!reviews.takes(&bo()), "it is held");
    assert!(reviews.made().is_empty());
}

/// Breaks: refuse a lead the request that was there before the switch; or let in one of a stranger.
#[test]
fn a_lead_lets_in_an_older_request_and_no_strangers() {
    let reviews = Reviews::new();
    let older = Head {
        ready_since: "2026-12-01T10:00:00+00:00".parse().unwrap(),
        ..head_by("bo", HEAD)
    };
    let stranger = Head {
        member: false,
        ..older.clone()
    };
    let refused = reviews
        .theirs
        .begins(&Reviews::shown(stranger), &new())
        .unwrap_err()
        .to_string();
    assert!(refused.contains("the owner's yes"), "{refused}");
    assert!(!reviews.takes(&older));
    let told = reviews
        .theirs
        .begins(&Reviews::shown(older), &new())
        .unwrap();
    assert!(told.contains("free reviewers are called"), "{told}");
    assert_eq!(reviews.made().len(), 1);
}

/// Breaks: read a request once in its life, and what its author pushed before they opened it again is read by nobody; or read the
/// same commit twice.
#[test]
fn a_request_that_opened_again_is_read_again_at_a_new_commit() {
    let ready = Head {
        ready_since: "2026-12-01T10:00:00+00:00".parse().unwrap(),
        ..head_by("bo", HEAD)
    };
    let reviews = Reviews::new();
    reviews.closed(HEAD);
    assert!(!reviews.takes(&ready), "its commit was read");
    let reviews = Reviews::new();
    reviews.closed(BASE_TIP);
    assert!(reviews.takes(&ready));
    assert_eq!(reviews.made().len(), 2);
}

/// Breaks: open the review that was called off again at the author's next push, or once they close and open the request; keep a
/// lead from letting it in; or hold what was called off once against a review that ended since.
#[test]
fn a_review_that_was_called_off_comes_back_by_a_leads_hand_alone() {
    let reviews = Reviews::new();
    let ends = |note: &str| {
        let made = reviews.made();
        let open = made.iter().find(|task| task.open()).unwrap();
        let lead = session("local_team-lead");
        let settled = PrSettled {
            url: new().into(),
            state: PrState::Closed,
        };
        for body in [
            PrCoworkers { url: new() }.into(),
            settled.into(),
            step(Step::Done, note),
        ] {
            reviews.folder.append(&open.id, &lead, body, None).unwrap();
        }
        reviews.folder.clock().pass(SignedDuration::from_hours(1));
        open.id.clone()
    };
    assert!(reviews.takes(&head_by("bo", HEAD)));
    let stopped = ends("stopped: its author asks when they want it");
    let pushed = head_by("bo", BASE_TIP);
    assert!(!reviews.takes(&pushed));
    assert_eq!(reviews.made().len(), 1);

    let why = Unread::CalledOff(stopped.parse().unwrap()).to_string();
    assert!(why.ends_with(&stopped), "{why}");
    let told = reviews
        .theirs
        .begins(&Reviews::shown(pushed.clone()), &new())
        .unwrap();
    assert!(told.contains("free reviewers are called"), "{told}");
    assert_eq!(reviews.made().len(), 2);
    ends("finished: its review is over");
    assert!(reviews.takes(&pushed), "the last review was not called off");
}

/// Break: ask first whether a closed task read it, and a lead lets in what a stranger opened, what is over or what somebody holds.
#[test]
fn an_earlier_review_opens_no_way_in() {
    let reviews = Reviews::new();
    reviews.closed(HEAD);
    let bo = || head_by("bo", HEAD);
    let stranger = Head {
        member: false,
        ..bo()
    };
    let merged = Head {
        state: PrState::Merged,
        ..bo()
    };
    for head in [stranger, merged] {
        let refused = reviews.refuses(head);
        assert!(refused.contains("the owner's yes"), "{refused}");
    }
    reviews.held();
    let refused = reviews.refuses(bo());
    assert!(refused.contains("somebody holds it"), "{refused}");
    assert_eq!(reviews.made().len(), 1);
}

/// Breaks: list them in another order than the last active first; without why; with those that a task reviews or a stranger opened; or
/// say that each has its task where GitHub did not tell of one.
#[test]
fn a_lead_reads_which_requests_no_task_reviews_and_why() {
    let reviews = Reviews::new();
    let url = |number: u64| format!("https://github.com/{REPO}/pull/{number}");
    let hit = |number: u64, active: &str| SearchHit {
        url: url(number),
        title: "Keys".into(),
        author: Account { login: "bo".into() },
        author_association: Association::Outside,
        created_at: active.parse().unwrap(),
        updated_at: active.parse().unwrap(),
        labels: Vec::new(),
        assignees: Vec::new(),
        is_draft: false,
    };
    let older = Head {
        ready_since: "2026-12-01T10:00:00+00:00".parse().unwrap(),
        ..head_by("bo", HEAD)
    };
    let stranger = Head {
        member: false,
        ..older.clone()
    };
    let told = |numbers: &[u64], is_paused: bool| {
        let days = [31, 41, 42, 43, 44]
            .iter()
            .zip(["10", "14", "13", "12", "11"]);
        let hits = days
            .filter(|(number, _)| numbers.contains(number))
            .map(|(number, day)| hit(*number, &format!("2026-12-{day}T10:00:00+00:00")));
        let search = (SearchKind::Prs, "--draft=false --sort=updated".to_owned());
        let mut github = FakeGitHub::new();
        github.found = [(search, hits.collect())].into();
        for (number, head) in [(31, &older), (41, &older), (42, &stranger), (43, &older)]
        {
            github.head_states.insert(url(number), head.clone());
        }
        if is_paused {
            github.paused.insert(new().repo.owner().to_owned());
        }
        reviews.theirs.lists(&github).unwrap()
    };
    let linked = PrLinked {
        url: pull(&url(43)).into(),
        author: "bo".to_owned(),
    };
    let standing = reviews.theirs.standing.now().as_ref().clone().unwrap();
    let manager = session("local_manager");
    reviews
        .folder
        .append(&standing, &manager, linked.into(), None)
        .unwrap();

    let list = told(&[31, 41, 42, 43], false);
    let lines: Vec<&str> = list.lines().collect();
    let [first, second, how] = lines[..] else {
        panic!("{list}")
    };
    assert!(
        first.starts_with(&format!("- {}, by bo", url(41))),
        "{list}"
    );
    assert!(
        second.starts_with(&format!("- {}, by bo", url(31))),
        "{list}"
    );
    assert!(first.contains("before these reviews began"), "{list}");
    assert!(how.contains("lets one in"), "{list}");
    let all = "Each open request of a person there has its task.";
    assert!(told(&[43], false).starts_with(all));
    let unread = told(&[41, 43], true);
    assert!(
        unread.contains("GitHub did not tell of some") && !unread.contains(all),
        "{unread}"
    );
}
