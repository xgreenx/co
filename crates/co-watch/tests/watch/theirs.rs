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
    PrLinked,
    PrState,
    PullRequestRef,
    PushLetGo,
    PushRef,
    Refusal,
    StaffLimits,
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
        HEAD,
        REPO,
        TaskFolder,
        commit_id,
        pull,
        session,
    },
};
use co_github::{
    Head,
    Login,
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
        Task,
        Tasks as _,
    },
};
use co_watch::theirs::{
    OpensReviews,
    TheirRequests,
};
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
    let hold = PrHold {
        pr: new(),
        by: "local_manager".into(),
        at: "2026-12-17T10:00:00+00:00".parse().unwrap(),
        reason: "It waits for a word.".into(),
        finder: None,
    };
    reviews.room.add(vec![Record::PrHeld(hold)]).unwrap();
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
