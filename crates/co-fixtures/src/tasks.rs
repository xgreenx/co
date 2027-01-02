//! A plain folder of tasks for the suites that act on one: the build's templates and routing, a clock that stands
//! at [`AT`] until the test moves it, and a task staffed and in execution.

use std::{
    collections::BTreeMap,
    fs,
    path::Path,
    sync::Arc,
};

use co_core::{
    Assigned,
    Blocker,
    Body,
    Build,
    ChangeId,
    ChangeOpened,
    ChangeShown,
    Clock,
    Config,
    Created,
    Decision,
    Fix,
    PrLinked,
    PullRequestRef,
    Repo,
    Resolved,
    RouteName,
    Routed,
    Routing,
    Sha,
    StepTaken,
    Subject,
    Tags,
    TakeSaid,
    Taken,
    Trigger,
    Verdict,
};
use co_store::{
    roster::Session,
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
use indexmap::IndexMap;
use jiff::Timestamp;

use crate::{
    Prepared,
    Suite,
    clock::Hands,
};

/// The account of [`REPO`], as a literal `concat!` takes.
#[macro_export]
macro_rules! account {
    () => {
        "ada"
    };
}

/// The name of [`REPO`], as a literal `concat!` takes.
#[macro_export]
macro_rules! name {
    () => {
        "company"
    };
}

/// The link of a PR of [`REPO`] by its number: `pr!(9)`.
#[macro_export]
macro_rules! pr {
    ($number:literal) => {
        concat!(
            "https://github.com/",
            $crate::account!(),
            "/",
            $crate::name!(),
            "/pull/",
            $number
        )
    };
}

/// The repo every task here is opened on.
pub const REPO: &str = concat!(account!(), "/", name!());
/// The PR the staffed task's author linked.
pub const URL: &str = pr!(9);
/// The tip of the base branch that [`verdict_of`] names, and that a fake GitHub gives a PR it is told of.
pub const BASE_TIP: &str = "babababababababababababababababababababa";
/// The head [`verdict_of`] names.
pub const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
/// The moment every event here records, unless the test moves the folder's clock.
pub const AT: &str = "2026-12-17T10:00:00+00:00";

/// A clock stopped at [`AT`].
pub struct Stopped;

impl Clock for Stopped {
    fn now(&self) -> Timestamp {
        AT.parse().expect("a moment")
    }
}

/// A plain folder of tasks, the build's templates and routing, and the sessions that write.
pub struct TaskFolder {
    suite: Suite,
    store: Arc<Store>,
    build: Build,
    routing: Routing,
    clock: Hands,
}

/// A store in which a test opens tasks.
pub trait OpensTasks {
    /// A new task `title` on the company's repo, opened by `session` under the company's routing and build; refused as the
    /// store refuses it.
    fn open_task(
        &self,
        title: &str,
        session: &Session,
        company: (&Routing, &Build),
    ) -> Result<Task, LoadError>;
}

impl OpensTasks for Store {
    fn open_task(
        &self,
        title: &str,
        session: &Session,
        (routing, build): (&Routing, &Build),
    ) -> Result<Task, LoadError> {
        let mut writer = Writer {
            session,
            routing,
            carry: &mut NoCarry,
        };
        self.write(|write| {
            let created = Created {
                title: title.to_owned(),
                repos: vec![REPO.into()],
                differs: None,
            };
            write.create(created, "", writer.again(), build)
        })
    }
}

impl TaskFolder {
    /// A new empty folder under a temporary suite, its clock at [`AT`].
    pub fn open() -> TaskFolder {
        TaskFolder::of(Suite::open().expect("a temporary folder"))
    }

    /// A copy of the folder of tasks `part` in `prepared`, its clock at [`AT`].
    pub fn copied(prepared: &Prepared, part: &str) -> TaskFolder {
        let suite = Suite::open().expect("a temporary folder");
        prepared
            .copy_part(part, &suite.root().join("tasks"))
            .expect("the prepared tasks");
        TaskFolder::of(suite)
    }

    fn of(suite: Suite) -> TaskFolder {
        let clock = Hands::at(Stopped.now());
        let store = Store::folder(suite.root().join("tasks")).with_clock(clock.clone());
        let build = Build::compiled();
        let routing = Config::load(&build).expect("the build's config").routing;
        TaskFolder {
            suite,
            store: Arc::new(store),
            build,
            routing,
            clock,
        }
    }

    /// The clock whose moment each event records.
    pub fn clock(&self) -> &Hands {
        &self.clock
    }

    /// The folder's own path.
    pub fn root(&self) -> &Path {
        self.store.root()
    }

    /// A new task `title` on the company's repo, opened by `session`.
    pub fn create(&self, title: &str, session: &Session) -> Task {
        self.store
            .open_task(title, session, (&self.routing, &self.build))
            .expect("a new task")
    }

    /// Tasks `title` opened by `session` until one is `id`, which none may have yet.
    pub fn create_up_to(&self, id: &str, title: &str, session: &Session) {
        loop {
            let made = self.create(title, session).id;
            if made == id {
                return;
            }
            assert!(*made < *id, "{id} is passed: {made}");
        }
    }

    /// `body` appended to `task_id` by `session`, with `text` for its thread.
    pub fn append(
        &self,
        task_id: &str,
        session: &Session,
        body: Body,
        text: Option<&str>,
    ) -> Result<Task, LoadError> {
        let writer = Writer {
            session,
            routing: &self.routing,
            carry: &mut NoCarry,
        };
        self.store
            .append(task_id, |_| Ok::<_, LoadError>(body.clone()), writer, text)
    }

    /// [`URL`] shows the change `C-0001` of `task_id`, which `member` opened.
    pub fn numbers(&self, task_id: &str, member: &str) {
        for body in numbered(URL) {
            self.append(task_id, &session(member), body, None)
                .expect("a change with its request");
        }
    }

    /// The store the folder is.
    pub fn store(&self) -> &Store {
        &self.store
    }

    /// The store the folder is, as the company hands it to what keeps it: the staff, a command's desk.
    pub fn shared(&self) -> &Arc<Store> {
        &self.store
    }

    /// The build whose templates new tasks get.
    pub fn build(&self) -> &Build {
        &self.build
    }

    /// The build's routing, which every writer here carries.
    pub fn routing(&self) -> &Routing {
        &self.routing
    }

    /// The temporary suite the folder lives in.
    pub fn suite(&self) -> &Suite {
        &self.suite
    }

    /// A task in execution with its manager, an author, a peer bound to it, a team lead, a
    /// security auditor who agreed the route and an architect, each named `dry-` and its key; the author linked PR 9.
    pub fn staffed(&self) -> Task {
        let manager = session("local_manager");
        let task = self.create("Gate dry run", &manager);
        let positions = [
            ("developer", "developer", ""),
            ("peer", "developer", "local_developer"),
            ("team-lead", "team-lead", ""),
            ("security-auditor", "security-auditor", ""),
            ("architect", "architect", ""),
        ];
        let assigned = positions.map(|(key, role, reviews)| Assigned {
            role: role.into(),
            member: format!("local_{key}"),
            name: format!("dry-{key}"),
            repo: None,
            reviews: reviews.into(),
        });
        let routed = Routed {
            route: RouteName::Direct,
            answers: IndexMap::from([("security".to_owned(), true)]),
            agree: vec!["security-auditor".into()],
            note: String::new(),
        };
        let route = Verdict {
            subject: Subject::Route.into(),
            sha: None,
            ..verdict_of("security-auditor", Decision::Approve)
        };
        let mut bodies: Vec<(&str, Body)> = assigned
            .into_iter()
            .map(|a| ("local_manager", a.into()))
            .collect();
        bodies.extend([
            ("local_manager", step(Step::Triage, "")),
            ("local_manager", routed.into()),
            ("local_security-auditor", route.into()),
            ("local_manager", step(Step::Execution, "")),
            (
                "local_developer",
                PrLinked {
                    url: pull(URL).into(),
                    author: String::new(),
                }
                .into(),
            ),
        ]);
        for (writer, body) in bodies {
            self.append(&task.id, &session(writer), body, None)
                .expect("a write");
        }
        self.store.load(&task.id).expect("the task")
    }

    /// The text of `name` in `task_id`'s folder.
    pub fn file(&self, task_id: &str, name: &str) -> String {
        fs::read_to_string(self.root().join(task_id).join(name)).expect("the task's file")
    }
}

/// The pull request at `url`.
pub fn pull(url: &str) -> PullRequestRef {
    url.parse().expect("a pull request")
}

/// The repositories of `names`, as a task holds them.
pub fn repositories(names: &[&str]) -> Vec<Repo> {
    let names = names.iter().map(|name| name.parse());
    names.collect::<Result<_, _>>().expect("repositories")
}

/// The subject `text` names.
pub fn subject(text: &str) -> Subject {
    text.parse().expect("a subject")
}

/// The commit `text` names; a short one is filled up with zeros.
pub fn commit_id(text: &str) -> Sha {
    format!("{text:0<40}").parse().expect("a commit's name")
}

/// A session named `id`, with no Claude transcript.
pub fn session(id: &str) -> Session {
    Session {
        id: id.into(),
        claude: None,
    }
}

/// `step` taken, with `note`.
pub fn step(step: Step, note: &str) -> Body {
    StepTaken {
        step: step.name().into(),
        note: note.into(),
    }
    .into()
}

/// `member`, called `name`, in `role`.
pub fn assigned(role: &str, member: &str, name: &str) -> Body {
    Assigned {
        role: role.into(),
        member: member.into(),
        name: name.into(),
        repo: None,
        reviews: String::new(),
    }
    .into()
}

/// The staffed task's developer takes `row`.
pub fn takes(row: &str) -> Body {
    Taken {
        role: "developer".to_owned(),
        member: "local_developer".to_owned(),
        name: "dry-developer".to_owned(),
        row: row.to_owned(),
        repos: Vec::new(),
        word: None,
        leaves: None,
        said: TakeSaid::default(),
    }
    .into()
}

/// The pull request at `url`, linked to the task.
pub fn linked(url: &str) -> Body {
    PrLinked {
        url: pull(url).into(),
        author: String::new(),
    }
    .into()
}

/// The change `C-0001`, opened, then shown by the pull request at `url`.
pub fn numbered(url: &str) -> [Body; 2] {
    let (change, url) = (ChangeId::after(0), pull(url));
    let opened = ChangeOpened {
        change,
        repo: url.repo.clone(),
        branch: "brakes".into(),
        base: commit_id(BASE_TIP),
        head: commit_id(HEAD),
    };
    [opened.into(), ChangeShown { change, url }.into()]
}

/// The team lead's blocker `id` to the manager.
pub fn blocker(id: &str, what: &str) -> Blocker {
    Blocker {
        id: id.into(),
        role: "team-lead".into(),
        what: what.into(),
        to: "manager".into(),
        options: Vec::new(),
        recommend: String::new(),
        details: None,
    }
}

/// The decision that ends blocker `id`.
pub fn resolved(id: &str) -> Resolved {
    Resolved {
        blocker: id.into(),
        decision: "Answered.".into(),
    }
}

/// A finding of a review that says no severity.
pub fn found() -> Tags {
    Tags {
        place: "a.txt:3".into(),
        severity: None,
        mend: None,
        goes_out: None,
        trigger: Trigger::Realistic,
        fix: Fix::Small,
        rule: "none".into(),
        text: "drops the row.".into(),
    }
}

/// `role`'s `decision` on [`URL`] at [`HEAD`], read on [`BASE_TIP`].
pub fn verdict_of(role: &str, decision: Decision) -> Verdict {
    Verdict {
        subject: subject(URL).into(),
        sha: Some(commit_id(HEAD)),
        role: role.into(),
        decision,
        checks: Vec::new(),
        note: String::new(),
        required: Default::default(),
        name: String::new(),
        base_sha: Some(commit_id(BASE_TIP)),
        findings: Vec::new(),
        read: None,
        since_base: None,
        since: None,
        since_bytes: 0,
        unled: false,
        beside: None,
        lifts: BTreeMap::new(),
        judged: Vec::new(),
        answered: Vec::new(),
        back: Vec::new(),
        act: None,
        taken: None,
        rounds: Vec::new(),
        from_summary: false,
    }
}
