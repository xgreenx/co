//! co-fixtures' staffed task, or a task on a `tasks` branch, the build's config, and the company each member acts
//! through; and git in a folder of the test's.

use std::{
    cell::{
        Cell,
        OnceCell,
        RefCell,
    },
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    fs,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    At,
    Blocker,
    Body,
    Build,
    ChangeName,
    Clock,
    CompanyRoles,
    Config,
    Decision,
    ForWhom,
    Globs,
    MANAGER,
    MergeTable,
    PathRule,
    PinnedLine,
    PrJoined,
    PullRequestRef,
    QuestionId,
    Refusal,
    Repo,
    ReposAdded,
    SECURITY_AUDITOR,
    ScopeRule,
    Sha,
    TakeSaid,
    Taken,
    TaskId,
    UnreadFiles,
    Verdict,
    company::OWNER_WORD,
};
use co_fixtures::{
    store::Clones,
    tasks::{
        OpensTasks as _,
        REPO,
        TaskFolder,
        URL,
        subject,
        verdict_of,
    },
};
use co_github::Carry;
use co_ledger::stages::{
    Stages,
    Standing,
};
use co_lints::Gap;
use co_messages::{
    question,
    queue::HeldPr,
};
use co_review::{
    answers::{
        Answering,
        AsksOwner,
        GivenAnswers,
    },
    at_rest::{
        EachMoves,
        Moves,
        OpenQuestion,
    },
    company::{
        Company,
        CompanyError,
    },
    holds::{
        HeadLints,
        Holds,
        TellsMoves,
        TellsStages,
    },
    merge::{
        self,
        Asks,
        Files,
        HeadFiles,
        MergeRequest,
    },
    plan::{
        HandFile,
        Rewrite,
    },
    split::SplitAnswer,
    tested::{
        self,
        TellsTested,
        UncheckedHead,
    },
    wanted::Wanted,
    worded::WordAnswer,
};
use co_store::{
    Next,
    Stood,
    action::Action,
    difference::DifferenceStates,
    log::LogRow as _,
    order::Subtask,
    raised::{
        Answer,
        Raised,
        RaisedId,
        Stands,
        TaskQuestions,
        TellsQuestions,
    },
    roster::{
        self,
        Began,
        Change,
        FOLDER,
        Roster,
        Session,
        TellsConversation,
    },
    store::{
        Store,
        StoreError,
        Way,
        Writer,
        Writers,
    },
    task::{
        LoadError,
        NoCarry,
        Tasks,
    },
};
use jiff::Timestamp;
use serde::Serialize;
use tempfile::TempDir;

/// The repo a two-repo task adds to the company's: the owner merges there and moves its bases.
pub(crate) const SECOND_REPO: &str = "acme/infra";

/// The developer's blocker `B1`, which `to` answers.
pub(crate) fn stuck(to: &str) -> Blocker {
    Blocker {
        id: "B1".to_owned(),
        role: "developer".to_owned(),
        what: "stuck".to_owned(),
        to: to.to_owned(),
        options: Vec::new(),
        recommend: "wait".to_owned(),
        details: None,
    }
}

/// A test's result: any error fails it with its message.
pub(crate) type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// Longer ago than a wait keeps its member.
const LONG_AGO: &str = "2026-12-17T09:00:00+00:00";

/// An hour after a desk opens.
pub(crate) const LATER: &str = "2026-12-17T11:00:00+00:00";

/// The conversation of a session: the one it names, else the one that the staff log says it runs.
pub(crate) struct Runs(pub(crate) Session);

impl Runs {
    /// The conversation that the staff log says the session `id` runs.
    pub(crate) fn logged(id: String) -> Runs {
        Runs(Session { id, claude: None })
    }
}

impl TellsConversation for Runs {
    fn conversation(&self, roster: &Roster) -> Option<String> {
        let Runs(session) = self;
        let logged = || Some(roster.running.get(&session.id)?.conversation.clone());
        session.claude.clone().or_else(logged)
    }
}

/// A clock stopped at a moment.
struct Later(Timestamp);

impl Clock for Later {
    fn now(&self) -> Timestamp {
        self.0
    }
}

/// Where a desk's tasks live, removed with it.
enum Place {
    /// co-fixtures' plain folder.
    Folder(Box<TaskFolder>),
    /// A main checkout whose `.tasks` is the `tasks` branch.
    Branch { store: Box<Store>, clones: Clones },
}

/// The holds a test sets, each told for its own pull request; none, and nobody tells them.
pub(crate) struct Told(pub(crate) RefCell<Option<Vec<HeldPr>>>);

impl Told {
    /// The hold of dev-1 on PR 9.
    pub(crate) fn hold() -> Outcome<HeldPr> {
        Told::hold_on(URL)
    }

    /// The hold of dev-1 on `pr`.
    pub(crate) fn hold_on(pr: &str) -> Outcome<HeldPr> {
        Ok(HeldPr {
            pr: pr.parse()?,
            by: "dev-1".to_owned(),
            at: "2026-12-23T10:00:00+00:00".parse()?,
            reason: "it drops the old column".to_owned(),
            finder: None,
        })
    }
}

impl Holds for &Told {
    fn on(&self, pr: &PullRequestRef) -> Result<Vec<HeldPr>, Refusal> {
        let told = self.0.borrow().clone();
        let told = told
            .ok_or_else(|| Refusal::new(format!("nobody tells whether {pr} is held")))?;
        Ok(told.into_iter().filter(|hold| hold.pr == *pr).collect())
    }

    fn may_be(&self) -> bool {
        self.0.borrow().as_ref().is_none_or(|told| !told.is_empty())
    }
}

/// What the lints keep each request for in a test; nothing at first. A file let pass ends each fault of the tool or of the commit before.
#[derive(Default)]
pub(crate) struct Looked(pub(crate) RefCell<Option<Gap>>);

impl HeadLints for &Looked {
    fn stops(
        &self,
        _: &ChangeName,
        _: &Sha,
        passed: &UnreadFiles,
    ) -> Result<Option<Gap>, Refusal> {
        let gap = self.0.borrow().clone();
        Ok(gap.filter(|gap| {
            !matches!(gap, Gap::Tool(_) | Gap::Base(_)) || passed.0.is_empty()
        }))
    }
}

/// How the tests stand of each request that GitHub runs no check of: a run passed, until a test says otherwise.
pub(crate) struct RunsOf(
    pub(crate) RefCell<tested::Tested>,
    pub(crate) RefCell<Vec<UncheckedHead>>,
);

impl Default for RunsOf {
    fn default() -> RunsOf {
        RunsOf(
            RefCell::new(tested::Tested::Passed {
                runs: vec![7],
                left: None,
            }),
            RefCell::default(),
        )
    }
}

impl TellsTested for &RunsOf {
    fn tested(&self, head: &UncheckedHead) -> tested::Tested {
        self.1.borrow_mut().push(head.clone());
        self.0.borrow().clone()
    }
}

/// The questions a test sets, none and nobody tells them, how the ended ones were answered, and the task each one of
/// them was asked in where that is one task alone; the others are told of every task asked about.
pub(crate) struct AskedOf(
    pub(crate) RefCell<Option<Vec<Raised>>>,
    pub(crate) RefCell<Vec<(QuestionId, Answer)>>,
    pub(crate) RefCell<BTreeMap<QuestionId, TaskId>>,
    /// The rows that an ask waits at.
    pub(crate) RefCell<BTreeSet<Subtask>>,
    /// How the differences stand that were put to the owner.
    pub(crate) RefCell<DifferenceStates>,
);

/// `wanted` by a member that has another row in work: the mend of what it broke.
pub(crate) fn also(wanted: impl Into<Wanted>) -> Wanted {
    let mut wanted = wanted.into();
    wanted.said.mend = Some("the bell".to_owned());
    wanted
}

/// How far the rows are, as a test sets it.
#[derive(Default)]
pub(crate) struct StagesOf(pub(crate) RefCell<Option<Stages>>);

impl TellsStages for &StagesOf {
    fn stages(&self) -> Option<Stages> {
        self.0.borrow().clone()
    }
}

/// What moves the members' rows on, as a test says it.
#[derive(Default)]
pub(crate) struct MovesOf(pub(crate) RefCell<EachMoves>);

impl TellsMoves for &MovesOf {
    fn moves(&self) -> EachMoves {
        self.0.borrow().clone()
    }
}

/// The question `id` to the manager, which blocks nothing and `stands` so.
pub(crate) fn question(id: &str, stands: Stands) -> Outcome<Raised> {
    Ok(Raised {
        id: RaisedId::Question(id.parse()?),
        to: "manager".to_owned(),
        since: LATER.parse()?,
        blocks: false,
        stands,
    })
}

/// How a question stands that nobody ended.
pub(crate) fn unanswered() -> Stands {
    Stands::Open {
        asker: "local_asker".to_owned(),
        what: "Which colour?".to_owned(),
        beside: Vec::new(),
    }
}

impl TellsQuestions for AskedOf {
    fn of(&self, tasks: &[TaskId]) -> Result<TaskQuestions, Refusal> {
        let told = self.0.borrow().clone();
        let told = told.ok_or_else(|| Refusal::new("nobody tells the open questions"))?;
        let each = |task: &TaskId| {
            told.iter()
                .filter(|raised| {
                    let RaisedId::Question(id) = &raised.id else {
                        return true;
                    };
                    self.2
                        .borrow()
                        .get(id)
                        .is_none_or(|asked_in| asked_in == task)
                })
                .map(|raised| (task.clone(), raised.clone()))
                .collect::<Vec<_>>()
        };
        let told: TaskQuestions = tasks.iter().flat_map(each).collect();
        let told = told.answered(self.1.borrow().clone());
        Ok(told
            .with_asks_at(self.3.borrow().clone())
            .with_differences(self.4.borrow().clone()))
    }
}

/// What was put to the owner, the first as `Q-0101`.
#[derive(Default)]
pub(crate) struct PutToOwner(pub(crate) RefCell<Vec<question::Change>>);

impl AsksOwner for PutToOwner {
    fn change(&self, change: &question::Change) -> Result<QuestionId, Refusal> {
        let mut put = self.0.borrow_mut();
        put.push(change.clone());
        let id = format!("Q-{:04}", 100 + put.len());
        id.parse()
            .map_err(|_| Refusal::new(format!("{id} is no id")))
    }
}

/// A task, the config the company reads, and the build new tasks take their templates from.
pub(crate) struct Desk {
    place: Place,
    pub(crate) build: Build,
    config: Config,
    /// The holds on the pull requests.
    pub(crate) holds: Told,
    pub(crate) lints: Looked,
    /// What it tells of the tests, and of which heads it was asked.
    pub(crate) tests: RunsOf,
    /// The open questions of every task.
    pub(crate) questions: AskedOf,
    /// What was put to the owner.
    pub(crate) owner: PutToOwner,
    /// How far the rows are; nobody tells it until a test does.
    pub(crate) stages: StagesOf,
    /// What moves the rows of the members on; nothing until a test says.
    pub(crate) moves: MovesOf,
    /// Its store once [`Desk::later`].
    later: Option<Store>,
    /// The folder of its settings where a test changed them.
    settings: Option<TempDir>,
    /// The task's id.
    pub(crate) task: String,
    /// The same id once a test asked for it by [`Desk::id`]; a desk without a task has none.
    id: OnceCell<TaskId>,
}

/// A fake GitHub token, built here so no credential-shaped literal sits in the source.
pub(crate) fn token() -> String {
    format!("ghp_{}", "a".repeat(36))
}

/// The refusal of a text that holds [`token`], which shows only its start.
pub(crate) const HOLDS_TOKEN: &str = "the text holds a credential (ghp_aa…); task files are pushed to the tasks branch, so remove it.";

impl Desk {
    /// co-fixtures' staffed task, in a plain folder.
    pub(crate) fn open() -> Outcome<Desk> {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        Desk::at(Place::Folder(Box::new(folder)), task)
    }

    /// The sessions of the members with a row to work on now or a last look.
    pub(crate) fn busy(&self) -> Outcome<BTreeSet<String>> {
        let now = self.co("manager").each_now(&Roster::of(self.store())?)?;
        let busy = now.into_iter().filter(|(_, now)| !now.rests());
        Ok(busy.map(|(session, _)| session).collect())
    }

    /// A store in a plain folder that holds no task yet.
    pub(crate) fn empty() -> Outcome<Desk> {
        Desk::at(Place::Folder(Box::new(TaskFolder::open())), String::new())
    }

    /// A task the manager opened on the main checkout's `tasks` branch, whose commits decide what `co plan` last
    /// wrote.
    pub(crate) fn committed() -> Outcome<Desk> {
        let clones = Clones::open();
        let store = clones.store(&clones.clone("main"), Writers::Any);
        let mut desk = Desk::at(
            Place::Branch {
                store: Box::new(store),
                clones,
            },
            String::new(),
        )?;
        desk.task = desk.open_task("Gate dry run")?;
        Ok(desk)
    }

    fn at(place: Place, task: String) -> Outcome<Desk> {
        let build = Build::compiled();
        let mut config = Config::load(&build)?;
        config.approvals.merge = merges(BTreeMap::new(), vec![Tested::build()])?;
        Ok(Desk {
            place,
            build,
            config,
            holds: Told(RefCell::new(Some(Vec::new()))),
            lints: Looked::default(),
            tests: RunsOf::default(),
            questions: AskedOf(
                RefCell::new(Some(Vec::new())),
                RefCell::new(Vec::new()),
                RefCell::new(BTreeMap::new()),
                RefCell::default(),
                RefCell::default(),
            ),
            owner: PutToOwner::default(),
            stages: StagesOf::default(),
            moves: MovesOf::default(),
            later: None,
            settings: None,
            task,
            id: OnceCell::new(),
        })
    }

    /// `given` answers of an author, whose changed points reach [`Desk::owner`].
    pub(crate) fn answering<'a>(
        &'a self,
        given: Option<&'a GivenAnswers>,
    ) -> Option<Answering<'a>> {
        given.map(|answers| Answering {
            answers,
            owner: &self.owner,
        })
    }

    /// The task's id, as the company's functions take it.
    pub(crate) fn id(&self) -> &TaskId {
        self.id
            .get_or_init(|| self.task.parse().expect("a task's id"))
    }

    /// The same desk an hour later, at [`LATER`]: what it writes and reads from now on.
    pub(crate) fn later(mut self) -> Desk {
        self.go_to(LATER.parse().expect("a moment"));
        self
    }

    /// What it writes and reads from now on is at `moment`.
    pub(crate) fn go_to(&mut self, moment: Timestamp) {
        if let Place::Folder(folder) = &self.place {
            self.later = Some(Store::folder(folder.root()).with_clock(Later(moment)));
        }
    }

    /// Its writes go to whoever applies them by `way`.
    pub(crate) fn handing(&mut self, way: impl Way + 'static) {
        self.later = Some(Store::folder(self.store().root()).handing(way));
    }

    /// A desk of its own at the store in `root`, as another process has one.
    pub(crate) fn beside(root: &Path, task: &str) -> Outcome<Desk> {
        let mut desk = Desk::empty()?;
        desk.later = Some(Store::folder(root));
        task.clone_into(&mut desk.task);
        Ok(desk)
    }

    /// The task store.
    pub(crate) fn store(&self) -> &Store {
        if let Some(later) = &self.later {
            return later;
        }
        match &self.place {
            Place::Folder(folder) => folder.store(),
            Place::Branch { store, .. } => store,
        }
    }

    /// The settings folder.
    pub(crate) fn build(&self) -> &Build {
        &self.build
    }

    /// The company's config.
    pub(crate) fn config(&self) -> &Config {
        &self.config
    }

    /// A second task as far as this one, with the same members.
    pub(crate) fn staffed_beside(&self) -> Outcome<String> {
        match &self.place {
            Place::Folder(folder) => Ok(folder.staffed().id),
            Place::Branch { .. } => Err("a desk on a branch has one task".into()),
        }
    }

    /// A new task `title` on the company's repo, which the manager opens; its id.
    pub(crate) fn open_task(&self, title: &str) -> Outcome<String> {
        let company = (&self.config.routing, &self.build);
        let opened = self.store().open_task(title, &member("manager"), company)?;
        Ok(opened.id)
    }

    /// `body` appended to the staffed task by the member `key`, as the store takes it with no check.
    pub(crate) fn write_as(&self, key: &str, body: impl Into<Body>) -> Outcome {
        self.write_to(&self.task, key, body)
    }

    /// `body` appended to `task_id` by the member `key`, as the store takes it with no check.
    pub(crate) fn write_to(
        &self,
        task_id: &str,
        key: &str,
        body: impl Into<Body>,
    ) -> Outcome {
        let (writer, body) = (member(key), body.into());
        let writer = Writer {
            session: &writer,
            routing: &self.config.routing,
            carry: &mut NoCarry,
        };
        self.store().append(
            task_id,
            |_| Ok::<_, LoadError>(body.clone()),
            writer,
            None,
        )?;
        Ok(())
    }

    /// `lines` appended to the staffed task by the member `key` in one write.
    pub(crate) fn write_all_as(&self, key: &str, lines: &[Body]) -> Outcome {
        let session = member(key);
        let writer = Writer {
            session: &session,
            routing: &self.config.routing,
            carry: &mut NoCarry,
        };
        let mut lines = lines.iter().cloned();
        self.store()
            .advance::<LoadError>(&self.task, |_, _| Ok(lines.next()), writer)?;
        Ok(())
    }

    /// Its peer's and its team lead's approve of the PR `url` at [`HEAD`], all it needs.
    pub(crate) fn approved(self, url: &str) -> Outcome<Desk> {
        for (key, role) in [("peer", "developer"), ("team-lead", "team-lead")] {
            self.write_as(key, approve(url, role, &["developer", "team-lead"]))?;
        }
        Ok(self)
    }

    /// The same desk where every change needs the review of `role` too.
    pub(crate) fn also_reviewed_by(mut self, role: &str) -> Desk {
        self.config.routing.always.push(vec![role.to_owned()]);
        self
    }

    /// The same desk where a change needs the reviews of the merge gate alone, the team lead's.
    pub(crate) fn read_by_the_lead_alone(mut self) -> Desk {
        self.config.routing.always.clear();
        self
    }

    /// The same desk where the authors of `tasks` stand for the reviews every PR of the company's repo needs.
    pub(crate) fn on_own_checks(mut self, tasks: Vec<&str>) -> Outcome<Desk> {
        self.config.approvals.merge =
            merges(BTreeMap::from([(REPO, tasks)]), vec![Tested::build()])?;
        Ok(self)
    }

    /// The same desk whose settings ask for no review of a version that the daemon tried.
    pub(crate) fn taking_versions(mut self) -> Outcome<Desk> {
        let merge = &mut self.config.approvals.merge;
        merge.unreviewed_versions.push(REPO.parse()?);
        Ok(self)
    }

    /// The same desk where one of `requires` alone reviews a move of the line in `path` that names a commit of `of`,
    /// and none where it is empty.
    pub(crate) fn with_a_line_pinned(
        mut self,
        repo: &str,
        path: &str,
        of: &str,
        requires: &[&str],
    ) -> Outcome<Desk> {
        self.config.approvals.merge.pins.push(PinnedLine {
            repo: repo.parse()?,
            path: path.to_owned(),
            key: "commit".to_owned(),
            of: of.parse()?,
            requires: requires.iter().map(|role| (*role).to_owned()).collect(),
        });
        Ok(self)
    }

    /// The same desk in a company without a team lead.
    pub(crate) fn without_a_lead(mut self) -> Desk {
        self.config.roles = CompanyRoles::of(
            [MANAGER, "developer", "security-auditor"].map(|role| (role, false)),
        );
        self
    }

    /// The same desk where no change asks for a test run.
    pub(crate) fn asking_no_run(mut self) -> Outcome<Desk> {
        self.config.approvals.merge = merges(BTreeMap::new(), Vec::new())?;
        Ok(self)
    }

    /// [`Desk::asking_no_run`], where the settings check of a merge stands for a check on GitHub.
    pub(crate) fn asking_the_settings_check(mut self) -> Outcome<Desk> {
        let by_itself = SelfMerges {
            repos: Vec::new(),
            settings_check: true,
            by_hand: Vec::new(),
            by_hand_paths: Vec::new(),
        };
        self.config.approvals.merge = Table {
            by_itself: Some(by_itself),
            ..Table::of(BTreeMap::new(), Vec::new())
        }
        .read()?;
        Ok(self)
    }

    /// The same desk where the company names next pieces to `served`.
    pub(crate) fn naming(mut self, served: ForWhom) -> Desk {
        self.config.routing.next_piece = served;
        self
    }

    /// The same desk where the company names the news of their tasks to `served`.
    pub(crate) fn telling(mut self, served: ForWhom) -> Desk {
        self.config.routing.news = served;
        self
    }

    /// The same desk where the chats of `members` go on with a row in the conversation of that row.
    pub(crate) fn exchanging(self, members: &ForWhom) -> Outcome<Desk> {
        let members = match members {
            ForWhom::Members(names) => format!("{names:?}"),
            ForWhom::Every(_) => "\"all\"".to_owned(),
        };
        let set = format!("for = {members}\nbegins = \"exchange-begins.jsonl\"\n");
        let folder = TempDir::new()?;
        let mut desk = self.with_settings(folder.path(), "exchange.toml", &set)?;
        desk.settings = Some(folder);
        Ok(desk)
    }

    /// The same desk where a write that splits a plan anew says why no other split is faster.
    pub(crate) fn asking_split(mut self) -> Desk {
        self.config.routing.asks_split = true;
        self
    }

    /// The same desk where an order of the owner's gets a word before its work.
    pub(crate) fn asking_word(mut self) -> Desk {
        self.asks_word(true);
        self
    }

    /// The settings ask for a word on each order, or for none.
    pub(crate) fn asks_word(&mut self, asks: bool) {
        self.config.routing.asks_word = asks;
    }

    /// The same desk where a row without steps is offered to nobody.
    pub(crate) fn asking_steps(mut self) -> Desk {
        self.config.routing.asks_steps = true;
        self
    }

    /// The same desk where a row that names a member who has not begun it is open to the others of its role.
    pub(crate) fn sharing(mut self) -> Desk {
        self.config.routing.named_rows_free = Some(Timestamp::UNIX_EPOCH.into());
        self
    }

    /// The same desk where a change of a file that `glob` matches needs an approve of the security auditor.
    pub(crate) fn audited(self, glob: &str) -> Outcome<Desk> {
        self.read_by(SECURITY_AUDITOR, glob)
    }

    /// The same desk where a change of a file of `glob` needs the approve of `role`.
    pub(crate) fn read_by(mut self, role: &str, glob: &str) -> Outcome<Desk> {
        let routing = &mut self.config.routing;
        let importance = format!("read by {role}");
        routing
            .importance
            .insert(importance.clone(), vec![vec![role.to_owned()]]);
        routing.paths.push(PathRule {
            repo: "*".to_owned(),
            globs: Globs::new(vec![glob.to_owned()])?,
            importance,
        });
        Ok(self)
    }

    /// The same desk where the designs of rows lie in `repo`.
    pub(crate) fn with_designs(self, repo: &str) -> Outcome<Desk> {
        self.with_path((repo, "designs/**"), "design")
    }

    /// The same desk where a change of what `glob` of `repo` holds carries `importance`.
    pub(crate) fn with_path(
        mut self,
        (repo, glob): (&str, &str),
        importance: &str,
    ) -> Outcome<Desk> {
        self.config.routing.paths.push(PathRule {
            repo: repo.to_owned(),
            globs: Globs::new(vec![glob.to_owned()])?,
            importance: importance.to_owned(),
        });
        Ok(self)
    }

    /// The same desk where a change in `scope` of any repo carries `importance`.
    pub(crate) fn scoped(mut self, scope: &str, importance: &str) -> Outcome<Desk> {
        self.config.routing.scopes.push(ScopeRule {
            repo: "*".to_owned(),
            scope: scope.parse()?,
            importance: importance.to_owned(),
        });
        Ok(self)
    }

    /// The same desk where `role` reviews what carries `importance`.
    pub(crate) fn reviewed_by(mut self, role: &str, importance: &str) -> Desk {
        let groups = vec![vec![role.to_owned()]];
        self.config
            .routing
            .importance
            .insert(importance.to_owned(), groups);
        self
    }

    /// The same desk where a member may hold `points`.
    pub(crate) fn allowing(mut self, points: u8) -> Desk {
        self.config.routing.allowance = points;
        self
    }

    /// The same desk where a change of a workflow needs an approve of one of `roles` too.
    pub(crate) fn with_workflows_of(mut self, roles: &[&str]) -> Desk {
        let security = self
            .config
            .routing
            .importance
            .entry("security".to_owned())
            .or_default();
        security.push(roles.iter().map(|role| (*role).to_owned()).collect());
        self
    }

    /// The company has `roles` alone, each of which reviews.
    pub(crate) fn has_roles<'r>(&mut self, roles: impl IntoIterator<Item = &'r str>) {
        self.config.roles = CompanyRoles::of(roles.into_iter().map(|role| (role, false)));
    }

    /// The company calls `role` as `called` says, in a settings folder `at` that has every other file of the build.
    pub(crate) fn calling(self, at: &Path, role: &str, called: &str) -> Outcome<Desk> {
        let row = format!("[role.{role}]\n");
        let roles = self.build.text("roles.toml")?;
        let roles = roles.replacen(&row, &format!("{row}called = {called:?}\n"), 1);
        self.with_settings(at, "roles.toml", &roles)
    }

    /// The settings file `name` holds `text`, in a settings folder `at` that has every other file of the build.
    pub(crate) fn with_settings(
        mut self,
        at: &Path,
        name: &str,
        text: &str,
    ) -> Outcome<Desk> {
        for file in fs::read_dir(self.build.path())? {
            let file = file?;
            if file.file_name() != name {
                symlink(file.path(), at.join(file.file_name()))?;
            }
        }
        fs::write(at.join(name), text)?;
        self.build = Build::at(at);
        Ok(self)
    }

    /// The merge gate with `table` added to its approvals.toml.
    pub(crate) fn with_merge_table(mut self, table: &str) -> Outcome<Desk> {
        let approvals = format!("{}\n{table}", self.build.text("approvals.toml")?);
        self.config = self
            .config
            .with_merge_gate(&approvals, &self.build.text("routing.toml")?)?;
        Ok(self)
    }

    /// A manager judges each merge in `repo` that the merge gate does not name.
    pub(crate) fn judged_by_a_manager(mut self, repo: &str) -> Outcome<Desk> {
        let head = "[gate.merge.merger]\n";
        let row = format!("{head}{repo:?} = \"manager\"\n");
        let approvals = self.build.text("approvals.toml")?.replacen(head, &row, 1);
        self.config = self
            .config
            .with_merge_gate(&approvals, &self.build.text("routing.toml")?)?;
        Ok(self)
    }

    /// The same desk with the tested row of a new company, which asks each project for all its tests, and the rows `named`:
    /// the company's own repository has no row either.
    pub(crate) fn asking_every_test(mut self, named: &str) -> Outcome<Desk> {
        let shipped = self.build.text("approvals.toml")?;
        let (before, rest) =
            shipped.split_once("[[gate.merge.tested]]").ok_or("a row")?;
        let (_, after) = rest.split_once("\n[").ok_or("a table behind it")?;
        let sample = include_str!("../../../../sample/build/approvals.toml");
        let (_, every) = sample.split_once("[[gate.merge.tested]]").ok_or("a row")?;
        let (every, _) = every.split_once("\n\n").ok_or("a line behind it")?;
        let every = format!("[[gate.merge.tested]]{every}\n");
        let approvals = format!("{before}{every}{named}\n[{after}");
        self.config = self
            .config
            .with_merge_gate(&approvals, &self.build.text("routing.toml")?)?;
        Ok(self)
    }

    /// The staffed task on a second repo, [`SECOND_REPO`].
    pub(crate) fn with_second_repo(self) -> Outcome<Desk> {
        self.write_as(
            "manager",
            ReposAdded {
                repos: vec![SECOND_REPO.to_owned()],
            },
        )?;
        Ok(self)
    }

    /// `key` hired onto the staff as `role`, in `harness`, under the session `local_<key>` and the name `key`.
    pub(crate) fn hire(&self, key: &str, role: &str, harness: &str) -> Outcome {
        self.hire_as(key, key, role, harness)
    }

    /// The session `local_<key>` hired onto the staff as `name` in `role`, in `harness`.
    pub(crate) fn hire_as(
        &self,
        key: &str,
        name: &str,
        role: &str,
        harness: &str,
    ) -> Outcome {
        let hired = Change::Hired {
            at: "2026-12-17T10:00:00+00:00".parse::<At>()?,
            session: format!("local_{key}"),
            name: name.to_owned(),
            role: role.to_owned(),
            harness: harness.to_owned(),
        };
        self.staff(hired)
    }

    /// `change` on the staff log.
    pub(crate) fn staff(&self, change: Change) -> Outcome {
        let line = change.line()?;
        self.store()
            .log(FOLDER, "staff", |_| Ok::<_, StoreError>(vec![line.clone()]))?;
        Ok(())
    }

    /// The member `key` wrote a part of `pr`, by a row that went into it.
    pub(crate) fn writes_a_part(&self, key: &str, pr: &PullRequestRef) -> Outcome {
        let row = "Part".to_owned();
        let taken = Taken {
            role: "developer".to_owned(),
            member: format!("local_{key}"),
            name: format!("dry-{key}"),
            row: row.clone(),
            repos: Vec::new(),
            word: None,
            leaves: None,
            said: TakeSaid::default(),
        };
        self.write_as(key, taken)?;
        let joined = PrJoined {
            url: pr.clone().into(),
            rows: vec![row],
        };
        self.write_as(key, joined)
    }

    /// The daemon gives `key` the review of `pr` in `role`.
    pub(crate) fn seats(&self, key: &str, role: &str, pr: &PullRequestRef) -> Outcome {
        self.staff(Change::Assigned(roster::Assigned {
            at: "2026-12-17T10:00:00+00:00".parse()?,
            action: Action::review(role, pr.clone().into()),
            session: format!("local_{key}"),
            group: vec![role.to_owned()],
        }))
    }

    /// The chat of `key` runs a new conversation, which the daemon began for the review of `pr` in `role`.
    pub(crate) fn begins_review(
        &self,
        key: &str,
        role: &str,
        pr: &PullRequestRef,
    ) -> Outcome {
        let at = "2026-12-17T10:00:00+00:00".parse::<At>()?;
        let (session, conversation) = (format!("local_{key}"), "c-review".to_owned());
        self.staff(Change::Began(Began {
            at,
            session: session.clone(),
            conversation: conversation.clone(),
            empty: true,
        }))?;
        self.staff(Change::Holds(roster::Holds {
            at,
            session,
            conversation,
            actions: vec![Action::review(role, pr.clone().into())],
            begun: true,
            given: Vec::new(),
        }))
    }

    /// From now on a run of the member `key` goes on for `row` of the task, or for the task alone.
    pub(crate) fn runs_for(&self, key: &str, row: Option<&str>) -> Outcome {
        let runs = [(self.task.parse()?, row.map(str::to_owned))].into();
        self.moved_by(
            key,
            Moves {
                runs,
                ..Moves::default()
            },
        )
    }

    /// From now on a question that the member `key` asked long ago is open for `row` of the task, or for the task alone.
    pub(crate) fn asks_for(&self, key: &str, row: Option<&str>) -> Outcome {
        let asked = OpenQuestion {
            task: self.task.parse()?,
            row: row.map(str::to_owned),
            at: LONG_AGO.parse()?,
        };
        self.moved_by(
            key,
            Moves {
                questions: [asked].into(),
                ..Moves::default()
            },
        )
    }

    /// From now on the daemon tells that each of `rows` needs `next`.
    pub(crate) fn stand(&self, rows: &[&str], next: &Next) -> Outcome {
        let stood = Stood {
            next: next.clone(),
            merged: 0,
            requests: 1,
            moved: None,
            waits: false,
        };
        self.stand_so(rows, &stood)
    }

    /// The same, where all is given of how they stand.
    pub(crate) fn stand_so(&self, rows: &[&str], stood: &Stood) -> Outcome {
        let told = |row: &&str| {
            let row = Subtask {
                task: self.id().clone(),
                row: (*row).to_owned(),
            };
            (row, Standing::of(stood, &[], None, None))
        };
        self.stages.0.replace(Some(Stages {
            rows: rows.iter().map(told).collect(),
            failed: None,
            before: BTreeMap::new(),
            at: Some(LATER.parse()?),
        }));
        Ok(())
    }

    /// From now on `moves` goes on beside the work of the member `key`.
    pub(crate) fn moved_by(&self, key: &str, moves: Moves) -> Outcome {
        let session = member(key).id;
        *self.moves.0.borrow_mut() = EachMoves([(session, moves)].into());
        Ok(())
    }

    /// The company as the member `key` acts through it, with no GitHub to carry verdicts.
    pub(crate) fn co(&self, key: &str) -> Company<'_> {
        Company {
            config: &self.config,
            build: &self.build,
            store: self.store(),
            session: member(key),
            carry: Box::new(None::<Carry<'_>>),
            holds: Box::new(&self.holds),
            lints: Box::new(&self.lints),
            tests: Box::new(&self.tests),
            questions: Box::new(&self.questions),
            stages: Box::new(&self.stages),
            moves: Box::new(&self.moves),
            conversation: Box::new(Runs::logged(member(key).id)),
        }
    }

    /// The task's `name` as it stands now, empty when there is none: the base a `co plan` body is built from.
    pub(crate) fn held(&self, name: &str) -> Outcome<String> {
        Ok(self.store().text_at(&format!("{}/{name}", self.task))?)
    }

    /// The task's `name` on disk.
    pub(crate) fn file(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap_or_default()
    }

    /// The task's `name` on disk, where a test writes it by hand.
    pub(crate) fn path(&self, name: &str) -> PathBuf {
        self.store().root().join(&self.task).join(name)
    }

    /// The plan `co plan` last wrote, as the branch's commits hold it.
    pub(crate) fn planned(&self) -> Outcome<String> {
        Ok(self.store().snapshot()?.planned(&self.task)?)
    }

    /// A rewrite of this task's `file` to `text`, built from `base`.
    pub(crate) fn rewrite<'a>(
        &'a self,
        file: HandFile,
        text: &'a str,
        base: Option<&'a str>,
    ) -> Rewrite<'a> {
        Rewrite {
            task_id: self.id(),
            file,
            text,
            base,
            same: &[],
            split: SplitAnswer::Missing,
            word: WordAnswer::Missing,
            steps: &[],
        }
    }

    /// A folder outside the store, removed with the suite.
    pub(crate) fn outside(&self) -> Outcome<PathBuf> {
        let suite: &Path = match &self.place {
            Place::Folder(folder) => folder.suite().root(),
            Place::Branch { clones, .. } => clones.dir(),
        };
        let folder = suite.join("outside");
        fs::create_dir_all(&folder)?;
        Ok(folder)
    }
}

/// The test run [`Desk`]'s merge table asks for a change of `build/`.
pub(crate) const RUN: &str = "cargo test -p company";

/// A row of `[[gate.merge.asked]]`.
#[derive(Serialize)]
struct Asked {
    repos: Vec<&'static str>,
    globs: Vec<&'static str>,
    role: &'static str,
    check: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    lines: Option<&'static str>,
}

/// A row of `[[gate.merge.tested]]`.
#[derive(Serialize)]
struct Tested {
    repo: &'static str,
    globs: Vec<&'static str>,
    run: &'static str,
}

impl Tested {
    /// A change of `build/` in [`REPO`] asks for [`RUN`].
    fn build() -> Tested {
        Tested {
            repo: REPO,
            globs: vec!["build/**"],
            run: RUN,
        }
    }
}

/// `[gate.merge]`, as approvals.toml writes it.
#[derive(Serialize)]
struct Table<'t> {
    opener: BTreeMap<&'static str, &'static str>,
    merger: BTreeMap<&'static str, &'static str>,
    method: BTreeMap<&'static str, &'static str>,
    retargeter: BTreeMap<&'static str, &'static str>,
    routine: BTreeMap<&'static str, Vec<&'static str>>,
    asked: Vec<Asked>,
    tested: Vec<Tested>,
    own_checks: BTreeMap<&'t str, Vec<&'t str>>,
    #[serde(rename = "self", skip_serializing_if = "Option::is_none")]
    by_itself: Option<SelfMerges>,
}

/// `[gate.merge.self]`.
#[derive(Serialize)]
struct SelfMerges {
    repos: Vec<&'static str>,
    settings_check: bool,
    by_hand: Vec<&'static str>,
    by_hand_paths: Vec<&'static str>,
}

/// The merge table the cases read: the company merges and moves bases, except in [`SECOND_REPO`], where the owner does.
/// There the company merges `docs/`, and `live/` once a team lead's approve says `on-staging`. The authors of the tasks
/// `own_checks` names in a repo stand for the reviews every PR needs. `tested` are the runs that changes ask for.
fn merges(
    own_checks: BTreeMap<&str, Vec<&str>>,
    tested: Vec<Tested>,
) -> Outcome<MergeTable> {
    Table::of(own_checks, tested).read()
}

impl<'t> Table<'t> {
    fn of(own_checks: BTreeMap<&'t str, Vec<&'t str>>, tested: Vec<Tested>) -> Table<'t> {
        Table {
            opener: BTreeMap::from([("*", "app")]),
            merger: BTreeMap::from([("*", "company"), (SECOND_REPO, OWNER_WORD)]),
            method: BTreeMap::from([("*", "rebase"), (REPO, "squash")]),
            retargeter: BTreeMap::from([("*", "app"), (SECOND_REPO, OWNER_WORD)]),
            routine: BTreeMap::from([(SECOND_REPO, vec!["docs/**"])]),
            asked: vec![
                Asked {
                    repos: vec![SECOND_REPO],
                    globs: vec!["live/**"],
                    role: "team-lead",
                    check: "on-staging",
                    lines: None,
                },
                Asked {
                    repos: vec![SECOND_REPO],
                    globs: vec!["images/**"],
                    role: "team-lead",
                    check: "on-staging",
                    lines: Some("tag: .*"),
                },
            ],
            tested,
            own_checks,
            by_itself: None,
        }
    }

    fn read(&self) -> Outcome<MergeTable> {
        Ok(serde_json::from_str(&serde_json::to_string(self)?)?)
    }
}

/// An approve in `role` of the PR `url` at [`HEAD`], which needs one of each of `needs`.
pub(crate) fn approve(url: &str, role: &str, needs: &[&str]) -> Verdict {
    Verdict {
        subject: subject(url).into(),
        required: needs.iter().map(|role| vec![(*role).to_owned()]).collect(),
        ..verdict_of(role, Decision::Approve)
    }
}

/// The member `local_<key>`, running the conversation `claude-<key>`.
pub(crate) fn member(key: &str) -> Session {
    Session {
        id: format!("local_{key}"),
        claude: Some(format!("claude-{key}")),
    }
}

/// Why `co` refused a write.
pub(crate) trait Refused {
    /// The refusal as the member reads it on `co`'s standard error, empty when the write went through.
    fn refused(self) -> String;
}

impl<T> Refused for Result<T, CompanyError> {
    fn refused(self) -> String {
        self.err()
            .map(|e| Refusal::from(e).to_string())
            .unwrap_or_default()
    }
}

/// git and files in a folder of the test's.
pub(crate) trait Tree {
    /// Writes `name` with `text`.
    fn put(&self, name: &str, text: &str) -> Outcome;
}

impl Tree for Path {
    fn put(&self, name: &str, text: &str) -> Outcome {
        fs::write(self.join(name), text)?;
        Ok(())
    }
}

/// A check of a merge's files that tells what it holds, and counts how often it was asked.
pub(crate) struct Checks {
    tells: Result<Files, String>,
    /// How often it was asked.
    pub(crate) asked: Cell<usize>,
}

impl Checks {
    /// One that tells `tells`.
    pub(crate) fn telling(tells: Result<Files, String>) -> Checks {
        Checks {
            tells,
            asked: Cell::new(0),
        }
    }
}

impl HeadFiles for Checks {
    fn checks(&self, _: &Repo) -> bool {
        !matches!(self.tells, Ok(Files::Elsewhere))
    }

    fn lets(&self, _: &MergeRequest) -> Result<Files, Refusal> {
        self.asked.set(self.asked.get() + 1);
        self.tells.clone().map_err(Refusal::new)
    }
}

/// What asks at each merge that a key is named, and keeps the answers.
pub(crate) struct Answered {
    pub(crate) done: Option<&'static str>,
    /// What was kept.
    pub(crate) kept: RefCell<Vec<merge::Asked>>,
    /// Whether no answer can be written.
    pub(crate) full: bool,
}

impl Answered {
    /// One whose call says `done`.
    pub(crate) fn by(done: Option<&'static str>) -> Answered {
        Answered {
            done,
            kept: RefCell::default(),
            full: false,
        }
    }
}

impl Asks for Answered {
    fn lets(&self, _: &MergeRequest) -> Result<Option<merge::Asked>, Refusal> {
        let done = self.done.ok_or_else(|| Refusal::new("Name a key."))?;
        Ok(Some(merge::Asked {
            keys: vec!["changes/a-key.do.md".to_owned()],
            done: done.to_owned(),
        }))
    }

    fn keeps(&self, asked: &merge::Asked) -> Result<(), Refusal> {
        if self.full {
            return Err(Refusal::new("the disk is full"));
        }
        self.kept.borrow_mut().push(asked.clone());
        Ok(())
    }
}
