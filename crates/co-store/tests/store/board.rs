//! The task store as the company board reads it. Each case writes the events the company's commands write; the cases of
//! `co task list` itself are co-cli's.

use co_fixtures::tasks::{commit_id, pull, subject};
use std::collections::BTreeMap;
use std::error::Error;
use std::fs;
use std::path::Path;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

use co_core::{
    At, Blocker, Body, Build, Config, Created, Decision, Event, Joined, Limit, Moved, Never, Orbit, PrLinked,
    PrSettled, PrState, Refusal, Resolved, RouteName, Routed, Routing, StaffLimits, StepTaken, StoreJson, TaskId,
    Verdict,
};
use co_fixtures::github::{Batch, FakeGitHub};
use co_fixtures::logs::Warnings;
use co_fixtures::{Suite, member_name};
use co_store::board::{Board, BoardError, Boards, Form, Listed, ListedSeat, Member, OpenBlocker, Pr, Table};
use co_store::log::LogRow as _;
use co_store::page::Page;
use co_store::publish::LOG;
use co_store::raised::{Raised, RaisedId, Stands, TaskQuestions, TellsQuestions};
use co_store::roster::{Change, Seating, Session, Sitter};
use co_store::store::{Store, StoreError, Writer};
use co_store::task::{LoadError, NoCarry, Round, Seated, Step, Task, Tasks as _, Turn, Who};
use indexmap::IndexMap;
use serde::Deserialize;

type Outcome = Result<(), Box<dyn Error>>;

const REPO: &str = "ada/company";
const URL: &str = "https://github.com/ada/company/pull/9";
/// A second PR of the task.
const FIRST: &str = "https://github.com/ada/company/pull/10";
const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OLD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const GROUPS: &[&[&str]] = &[&["developer"], &["security-auditor"]];

/// A session's id: `local_` and the key the tests name it by.
fn id(who: &str) -> String {
    format!("local_{who}")
}

/// The moment `time` on the tests' day.
fn at(time: &str) -> At {
    format!("2026-12-17T{time}:00+00:00").parse().expect("a moment")
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

/// Standing members by session, with the position each holds.
fn standing(members: &[(&str, &str)]) -> Seating {
    Seating {
        sitters: members
            .iter()
            .map(|(who, position)| Sitter {
                session: id(who),
                name: (*who).to_owned(),
                position: (*position).to_owned(),
            })
            .collect(),
        limits: StaffLimits::default(),
    }
}

/// What a verdict is on: its subject, the head it read and the review groups it requires.
#[derive(Clone, Copy)]
struct On<'o> {
    subject: &'o str,
    sha: Option<&'o str>,
    required: &'o [&'o [&'o str]],
}

impl On<'_> {
    /// PR 9 at `sha`, requiring `required`.
    fn pr<'o>(sha: &'o str, required: &'o [&'o [&'o str]]) -> On<'o> {
        On {
            subject: URL,
            sha: Some(sha),
            required,
        }
    }

    /// A verdict in `role` on this; on a PR it names its pass.
    fn ballot(self, role: &str, decision: Decision) -> Verdict {
        Verdict {
            subject: subject(self.subject),
            sha: self.sha.map(commit_id),
            role: role.into(),
            decision,
            checks: Vec::new(),
            note: String::new(),
            required: self.required.iter().map(|group| strings(group)).collect(),
            name: String::new(),
            base_sha: None,
            since: None,
            since_bytes: 0,
            unled: false,
            findings: Vec::new(),
            read: None,
            since_base: None,
        }
    }
}

/// A task's log as the company's commands write it.
struct Case {
    events: Vec<Event>,
    /// When the next event is written.
    at: At,
}

impl Case {
    /// A task's company: the manager, the author, a peer developer bound to it, a team lead, a security auditor who
    /// agreed the route and an architect; the author linked PR 9 at 10:00.
    fn new() -> Case {
        let mut case = Case {
            events: Vec::new(),
            at: at("10:00"),
        };
        let created = Created {
            title: "Gate dry run".into(),
            repos: vec![REPO.into()],
        };
        case.by("manager", created).joined("manager");
        let positions = [
            ("developer", "developer", ""),
            ("peer", "developer", "developer"),
            ("team-lead", "team-lead", ""),
            ("security-auditor", "security-auditor", ""),
            ("architect", "architect", ""),
        ];
        for (who, role, reviews) in positions {
            let assigned = co_core::Assigned {
                role: role.into(),
                member: id(who),
                name: format!("dry-{who}"),
                repo: None,
                reviews: if reviews.is_empty() { String::new() } else { id(reviews) },
            };
            case.by("manager", assigned);
        }
        case.step("triage");
        let routed = Routed {
            route: RouteName::Direct,
            answers: IndexMap::from([("security".to_owned(), true)]),
            agree: vec!["security-auditor".into()],
            note: String::new(),
        };
        case.by("manager", routed);
        let route = On {
            subject: "route",
            sha: None,
            required: &[],
        };
        case.cast("security-auditor", Decision::Approve, route);
        case.step("execution").link("developer", URL);
        case
    }

    fn by(&mut self, who: &str, body: impl Into<Body>) -> &mut Case {
        self.events.push(Event {
            at: self.at,
            session: id(who),
            body: body.into(),
        });
        self
    }

    /// The events after this are written at `time`.
    fn at(&mut self, time: &str) -> &mut Case {
        self.at = at(time);
        self
    }

    fn joined(&mut self, who: &str) -> &mut Case {
        let joined = Joined {
            claude_session: format!("claude-{who}"),
        };
        self.by(who, joined)
    }

    fn step(&mut self, step: &str) -> &mut Case {
        let taken = StepTaken {
            step: step.into(),
            note: String::new(),
        };
        self.by("manager", taken)
    }

    fn link(&mut self, who: &str, url: &str) -> &mut Case {
        let linked = PrLinked {
            url: pull(url),
            author: String::new(),
        };
        self.by(who, linked)
    }

    /// A verdict on PR 9 at `sha` in the role `who` holds on the task, requiring `required`.
    fn verdict(&mut self, who: &str, decision: Decision, sha: &str, required: &[&[&str]]) -> &mut Case {
        self.cast(who, decision, On::pr(sha, required))
    }

    /// A verdict on `on` in the role `who` holds on the task.
    fn cast(&mut self, who: &str, decision: Decision, on: On<'_>) -> &mut Case {
        let role = self.task().members.get(&id(who)).cloned().unwrap_or_default();
        let verdict = on.ballot(&role, decision);
        self.by(who, verdict)
    }

    /// `who` asks its team lead `what`.
    fn block(&mut self, who: &str, number: usize, what: &str) -> &mut Case {
        let blocker = Blocker {
            id: format!("B{number}"),
            role: who.into(),
            what: what.into(),
            to: "team-lead".into(),
            options: Vec::new(),
            recommend: String::new(),
            details: None,
        };
        self.by(who, blocker)
    }

    fn task(&self) -> Task {
        Task::fold("T-0001", self.events.clone()).expect("a task")
    }

    fn listed(&self, standing: &Seating) -> Listed {
        Listed::of(&self.task(), standing)
    }

    /// The PR `url` as the board shows it.
    fn pr(&self, url: &str, standing: &Seating) -> Pr {
        let listed = self.listed(standing);
        listed
            .prs
            .into_iter()
            .find(|pr| pr.url == pull(url))
            .expect("a linked PR")
    }
}

/// A seat of `group`, standing so, held by `holders`, as the board lists it.
fn seat(group: &str, state: Seated, holders: &[&str]) -> ListedSeat {
    ListedSeat {
        roles: vec![group.to_owned()],
        state,
        holders: holders.iter().map(|who| id(who)).collect(),
    }
}

/// test_a_pr_shows_its_turn_missing_groups_and_rounds
#[test]
fn a_pr_shows_its_turn_missing_groups_and_rounds() {
    let mut case = Case::new();
    case.at("10:01").verdict("peer", Decision::Changes, OLD, GROUPS);
    case.at("10:02")
        .verdict("security-auditor", Decision::Changes, OLD, GROUPS);
    case.at("10:03").verdict("developer", Decision::Approve, HEAD, GROUPS);
    case.at("10:04").verdict("peer", Decision::Approve, HEAD, GROUPS);
    let shown = Pr {
        url: pull(URL),
        author: id("developer"),
        linked: at("10:00"),
        turn: Turn {
            who: Who::Reviewers,
            since: at("10:04"),
            sha: Some(commit_id(HEAD)),
            notify: vec![id("security-auditor")],
            missing: vec![strings(&["security-auditor"])],
            decide: Vec::new(),
        },
        seats: vec![
            seat("developer", Seated::Approved, &["peer"]),
            seat("security-auditor", Seated::Waiting, &["security-auditor"]),
        ],
        rounds: vec![Round {
            sha: Some(commit_id(OLD)),
            at: at("10:02"),
            by: strings(&["developer", "security-auditor"]),
        }],
    };
    assert_eq!(case.pr(URL, &Seating::default()), shown);
}

/// A PR linked again shows when it was last linked.
#[test]
fn a_pr_linked_again_shows_its_last_link() {
    let mut case = Case::new();
    case.at("10:05").link("developer", URL);
    assert_eq!(case.pr(URL, &Seating::default()).linked, at("10:05"));
}

/// test_each_required_group_shows_its_state_at_the_head_and_who_holds_it: the author's self-review holds no group;
/// the auditor's approval at the old head does not count.
#[test]
fn each_required_group_shows_its_state_at_the_head_and_who_holds_it() {
    let required: &[&[&str]] = &[
        &["developer"],
        &["security-auditor"],
        &["team-lead"],
        &["performance-engineer"],
    ];
    let mut case = Case::new();
    case.verdict("security-auditor", Decision::Approve, OLD, required);
    case.verdict("developer", Decision::Approve, HEAD, required);
    case.verdict("peer", Decision::Approve, HEAD, required);
    case.verdict("team-lead", Decision::Changes, HEAD, required);
    let perf = standing(&[("perf-1", "performance-engineer")]);
    let seats = vec![
        seat("developer", Seated::Approved, &["peer"]),
        seat("security-auditor", Seated::Waiting, &["security-auditor"]),
        seat("team-lead", Seated::Changes, &["team-lead"]),
        seat("performance-engineer", Seated::Waiting, &["perf-1"]),
    ];
    assert_eq!(case.pr(URL, &perf).seats, seats);
}

/// test_its_authors_own_position_is_nobodys_seat_unless_another_member_holds_it
#[test]
fn its_authors_own_position_is_nobodys_seat_unless_another_member_holds_it() {
    let mut case = Case::new();
    case.link("security-auditor", FIRST);
    for who in ["security-auditor", "peer"] {
        let on = On {
            subject: FIRST,
            sha: Some(HEAD),
            required: GROUPS,
        };
        case.cast(who, Decision::Approve, on);
    }
    let peer = seat("developer", Seated::Approved, &["peer"]);
    let alone = standing(&[("security-auditor", "security-auditor")]);
    let nobody = seat("security-auditor", Seated::Waiting, &[]);
    assert_eq!(case.pr(FIRST, &alone).seats, [peer.clone(), nobody]);
    let another = standing(&[("security-auditor", "security-auditor"), ("aud-2", "security-auditor")]);
    let held = seat("security-auditor", Seated::Waiting, &["aud-2"]);
    assert_eq!(case.pr(FIRST, &another).seats, [peer, held]);
}

/// The board's document of the task `a_listed_task_writes_as_the_boards_document_and_reads_back` lists, as `co task list
/// --json` wrote it before its tasks derived their serde.
const WRITTEN: &str = r#"{"id": "T-0001", "title": "Gate dry run", "step": "execution", "route": "direct", "steps": [{"step": "intake", "at": "2026-12-17T10:00:00+00:00", "note": ""}, {"step": "triage", "at": "2026-12-17T10:00:00+00:00", "note": ""}, {"step": "execution", "at": "2026-12-17T10:00:00+00:00", "note": ""}], "members": [{"session": "local_manager", "role": "manager", "name": "", "repo": null, "claude": ["claude-manager"]}, {"session": "local_developer", "role": "developer", "name": "dry-developer", "repo": null, "claude": []}, {"session": "local_peer", "role": "developer", "name": "dry-peer", "repo": null, "claude": []}, {"session": "local_team-lead", "role": "team-lead", "name": "dry-team-lead", "repo": null, "claude": []}, {"session": "local_security-auditor", "role": "security-auditor", "name": "dry-security-auditor", "repo": null, "claude": []}, {"session": "local_architect", "role": "architect", "name": "dry-architect", "repo": null, "claude": []}], "prs": [{"url": "https://github.com/ada/company/pull/9", "author": "local_developer", "linked": "2026-12-17T10:00:00+00:00", "turn": {"who": "reviewers", "since": "2026-12-17T10:03:00+00:00", "sha": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "notify": ["local_peer", "local_security-auditor"], "missing": [["developer"], ["security-auditor"]], "decide": []}, "seats": [{"roles": ["developer"], "state": "waiting", "holders": ["local_peer"]}, {"roles": ["security-auditor"], "state": "waiting", "holders": ["local_security-auditor"]}], "rounds": [{"sha": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "at": "2026-12-17T10:01:00+00:00", "by": ["developer"]}]}], "blockers": [{"id": "B1", "role": "developer", "what": "Which lock?", "to": "team-lead", "at": "2026-12-17T10:05:00+00:00"}], "orbit": "next", "placed": "2026-12-17T10:06:00+00:00", "decisions": 0}"#;

/// A task writes as the board's document and reads back to the same text.
#[test]
fn a_listed_task_writes_as_the_boards_document_and_reads_back() -> Outcome {
    let mut case = Case::new();
    case.at("10:01").verdict("peer", Decision::Changes, OLD, GROUPS);
    case.at("10:03").verdict("developer", Decision::Approve, HEAD, GROUPS);
    case.at("10:05").block("developer", 1, "Which lock?");
    case.at("10:06").by(
        "manager",
        Moved {
            to: Orbit::Next,
            word: None,
        },
    );
    let listed = Listed::of(&case.task(), &Seating::default());
    let json = StoreJson { ascii: false }.write(&listed)?;
    assert_eq!(json, WRITTEN);
    assert_eq!(serde_json::from_str::<Listed>(&json)?, listed);
    Ok(())
}

/// test_members_steps_and_blockers, a task's half.
#[test]
fn members_steps_and_blockers() {
    let mut case = Case::new();
    case.joined("architect");
    case.at("10:05").block("developer", 1, "Which lock?");
    case.at("10:06").block("developer", 2, "Which file?");
    let resolved = Resolved {
        blocker: "B1".into(),
        decision: "the store lock".into(),
    };
    case.by("team-lead", resolved);
    let listed = case.listed(&Seating::default());
    let steps: Vec<Step> = listed.steps.iter().map(|stepped| stepped.step).collect();
    assert_eq!(steps, [Step::Intake, Step::Triage, Step::Execution]);
    assert_eq!((listed.step, listed.route), (Step::Execution, Some(RouteName::Direct)));
    let members: BTreeMap<&str, &Member> = listed
        .members
        .iter()
        .map(|member| (member.session.as_str(), member))
        .collect();
    assert_eq!(members[id("manager").as_str()].role, "manager");
    let architect = Member {
        session: id("architect"),
        role: "architect".into(),
        name: "dry-architect".into(),
        repo: None,
        claude: strings(&["claude-architect"]),
    };
    assert_eq!(members[id("architect").as_str()], &architect);
    let open = OpenBlocker {
        id: "B2".into(),
        role: "developer".into(),
        what: "Which file?".into(),
        to: "team-lead".into(),
        at: at("10:06"),
    };
    assert_eq!(listed.blockers, [open]);
}

/// A member a take scoped to repos shows them joined; one with none works in every repo.
#[test]
fn a_member_shows_the_repos_it_works_in() {
    let mut case = Case::new();
    let assigned = co_core::Assigned {
        role: "developer".into(),
        member: id("scoped"),
        name: "dry-scoped".into(),
        repo: Some("ada/company, acme-labs/browser-tests".into()),
        reviews: String::new(),
    };
    case.by("manager", assigned);
    let listed = case.listed(&Seating::default());
    let repos: BTreeMap<&str, Option<&str>> = listed
        .members
        .iter()
        .map(|member| (member.session.as_str(), member.repo.as_deref()))
        .collect();
    assert_eq!(repos[id("developer").as_str()], None);
    let scoped = case.task().scopes.get(&id("scoped")).map(|repos| repos.join(", "));
    assert_eq!(repos[id("scoped").as_str()], scoped.as_deref());
}

/// A plain folder of tasks written by the manager, and the build's routing.
struct Folder {
    store: Store,
    routing: Routing,
    build: Build,
    manager: Session,
    _suite: Suite,
}

impl Folder {
    fn open() -> Result<Folder, Box<dyn Error>> {
        let suite = Suite::open()?;
        let build = Build::compiled();
        Ok(Folder {
            store: Store::folder(suite.root().join("tasks")),
            routing: Config::load(&build)?.routing,
            build,
            manager: Session {
                id: id("manager"),
                claude: None,
            },
            _suite: suite,
        })
    }

    /// A new task `title`, its id.
    fn create(&self, title: &str) -> Result<String, Box<dyn Error>> {
        self.create_in(REPO, title)
    }

    /// A new task `title` that works in `repo`; its id.
    fn create_in(&self, repo: &str, title: &str) -> Result<String, Box<dyn Error>> {
        let writer = Writer {
            session: &self.manager,
            routing: &self.routing,
            carry: &mut NoCarry,
        };
        Ok(self.store.create(title, &[repo.into()], writer, &self.build)?.id)
    }

    /// `body` appended to `task` by `who`, with `text` for its thread.
    fn append(&self, task: &str, who: &str, body: impl Into<Body>, text: Option<&str>) -> Result<(), Box<dyn Error>> {
        let session = Session {
            id: id(who),
            claude: None,
        };
        let writer = Writer {
            session: &session,
            routing: &self.routing,
            carry: &mut NoCarry,
        };
        let body = body.into();
        self.store.append(task, |_| Ok::<_, LoadError>(body), writer, text)?;
        Ok(())
    }

    fn hire(&self, who: &str, role: &str) -> Result<(), Box<dyn Error>> {
        let hired = Change::Hired {
            at: at("09:00"),
            session: id(who),
            name: who.into(),
            role: role.into(),
            harness: "claude".into(),
        };
        let line = hired.line()?;
        self.store.write(|write| write.add_lines("staff", &[line], "hire"))?;
        Ok(())
    }
}

/// `co task list`'s table: orbit, id, step and title; under an open task each PR GitHub says merged as such, the
/// others with whose move they wait on; then each task whose log does not load.
#[test]
fn the_table_lists_each_task_and_its_open_prs() -> Outcome {
    let folder = Folder::open()?;
    let task = folder.create("Gate dry run")?;
    let linked = |url: &str| PrLinked {
        url: pull(url),
        author: String::new(),
    };
    folder.append(&task, "manager", linked(URL), None)?;
    folder.append(&task, "manager", linked(FIRST), None)?;
    let broken = folder.store.root().join("T-0099");
    fs::create_dir_all(&broken)?;
    fs::write(broken.join("events.jsonl"), "no event\n")?;
    let mut github = FakeGitHub::new();
    github.states.insert(URL.into(), PrState::Merged);
    let board = Board::of(&folder.store, &StaffLimits::default())?;
    let decisions = BTreeMap::from([(task.clone(), 2)]);
    let board = board.with_decisions(&decisions);
    assert_eq!(board.tasks[0].decisions, 2);
    let since = &board.tasks[0].prs[1].turn.since;
    let error = board.unreadable.get("T-0099").ok_or("T-0099 reads as unreadable")?;
    let table = Table::of(&folder.store, &github, Path::new(LOG), &decisions)?;
    assert_eq!(
        table.to_string(),
        format!(
            concat!(
                "next   {task}  intake         Gate dry run\n",
                "  decisions that hold: 2, .tasks/{task}/decisions.md\n",
                "  {URL}  merged\n",
                "  {FIRST}  waiting on author since {since}\n",
                "T-0099  unreadable     {error}\n",
            ),
            task = task,
            URL = URL,
            FIRST = FIRST,
            since = since,
            error = error,
        )
    );
    Ok(())
}

/// A task's page: its members by role and name, the PRs neither merged nor closed with whose move they wait on, the
/// blockers nobody answered, and the plan's open rows. Break: list a merged PR, an answered blocker or a done row.
#[test]
fn the_page_of_a_task_holds_what_is_open() -> Outcome {
    let folder = Folder::open()?;
    let task = folder.create("Gate dry run")?;
    folder.hire("ada", "developer")?;
    folder.hire("bea", "developer")?;
    for who in ["bea", "ada"] {
        let assigned = co_core::Assigned {
            role: "developer".into(),
            member: id(who),
            name: who.into(),
            repo: None,
            reviews: String::new(),
        };
        folder.append(&task, "manager", assigned, None)?;
    }
    for url in [URL, FIRST] {
        let linked = PrLinked {
            url: pull(url),
            author: String::new(),
        };
        folder.append(&task, "ada", linked, None)?;
    }
    for (number, what) in [(1, "which port"), (2, "which\nname")] {
        let blocker = Blocker {
            id: format!("B{number}"),
            role: "developer".into(),
            what: what.into(),
            to: "team-lead".into(),
            options: Vec::new(),
            recommend: String::new(),
            details: None,
        };
        folder.append(&task, "ada", blocker, None)?;
    }
    let resolved = Resolved {
        blocker: "B1".into(),
        decision: "8080".into(),
    };
    folder.append(&task, "manager", resolved, None)?;
    let plan = "| task | owner | state |\n|---|---|---|\n| A the gate | ada | open |\n| B the lamp | bea | done |\n";
    fs::write(folder.store.root().join(&task).join("plan.md"), plan)?;
    let mut github = FakeGitHub::new();
    github.states.insert(URL.into(), PrState::Merged);
    let loaded = folder.store.load(&task)?;
    let since = Listed::of(&loaded, &standing(&[])).prs[1].turn.since;

    let page = Page::of(&folder.store, &loaded, Some(&github), Some(&TaskQuestions::default()))?;

    assert_eq!(
        page.to_string(),
        format!(
            "{task}  {step}  Gate dry run\nmembers\n  developer: ada, bea\n  manager: manager\npull requests, 1 open of \
             2\n  {FIRST}  waiting on author since {since}\nopen blockers\n  B2 to team-lead: which name\nopen rows, \
             1\n  A the gate  ada\n",
            step = loaded.step(),
        )
    );
    Ok(())
}

/// The tasks of a board's document.
#[derive(Deserialize)]
struct Written {
    tasks: Vec<Listed>,
}

/// The questions of one task, or nobody who tells them.
struct Asked(Option<TaskQuestions>);

impl Asked {
    /// `T-0001` with a question that blocks it, one that does not, and one that ended.
    fn open() -> Result<Asked, Box<dyn Error>> {
        let open = |what: &str| Stands::Open {
            asker: "ada".to_owned(),
            what: what.to_owned(),
            beside: Vec::new(),
        };
        let asked = [
            ("Q-0001", true, open("which lamp")),
            ("Q-0002", false, open("which chair")),
            ("Q-0003", true, Stands::Ended(at("09:00"))),
        ];
        let raised = asked
            .into_iter()
            .map(|(id, blocks, stands)| -> Result<_, Box<dyn Error>> {
                let raised = Raised {
                    id: RaisedId::Question(id.parse()?),
                    to: "team-lead".to_owned(),
                    since: at("08:00"),
                    blocks,
                    stands,
                };
                Ok(("T-0001".parse::<TaskId>()?, raised))
            });
        Ok(Asked(Some(raised.collect::<Result<_, Box<dyn Error>>>()?)))
    }
}

impl TellsQuestions for Asked {
    fn of(&self, _: &[TaskId]) -> Result<TaskQuestions, Refusal> {
        self.0.clone().ok_or_else(|| Refusal::new("nobody tells the questions"))
    }
}

/// Breaks, each in turn: list each open question; list the blockers alone; or answer without the questions where nobody
/// tells them.
#[test]
fn the_board_lists_the_questions_that_hold_a_task() -> Outcome {
    let folder = Folder::open()?;
    let task = folder.create("Gate dry run")?;
    let printed = |questions: Asked| -> Result<_, BoardError> {
        let boards = Boards {
            store: Arc::new(Store::folder(folder.store.root().to_owned())),
            github: Arc::new(FakeGitHub::new()),
            publish_log: LOG.into(),
            limits: StaffLimits::default(),
            decisions: Box::new(|_| BTreeMap::new()),
            questions: Arc::new(questions),
        };
        boards.printed(Form::Json)
    };
    let board: Written = serde_json::from_str(&printed(Asked::open()?)?.0)?;
    let held = OpenBlocker {
        id: "Q-0001".into(),
        role: String::new(),
        what: "which lamp".into(),
        to: "team-lead".into(),
        at: at("08:00"),
    };
    let listed: Vec<_> = board
        .tasks
        .into_iter()
        .map(|listed| (listed.id, listed.blockers))
        .collect();
    assert_eq!(listed, [(task, vec![held])]);
    let untold = printed(Asked(None)).expect_err("nobody tells");
    assert_eq!(untold.to_string(), "nobody tells the questions");
    Ok(())
}

/// Breaks, each in turn: leave the questions out of the page; or say nothing where they are not known.
#[test]
fn a_task_s_page_names_the_question_that_holds_it_or_says_it_is_not_known() -> Outcome {
    let folder = Folder::open()?;
    let task = folder.create("Gate dry run")?;
    let task = folder.store.load(&task)?;
    let told = Page::of(&folder.store, &task, None, Asked::open()?.0.as_ref())?.to_string();
    assert!(
        told.contains("open blockers\n  Q-0001 to team-lead: which lamp\nopen rows"),
        "{told}"
    );
    let untold = Page::of(&folder.store, &task, None, None)?.to_string();
    assert!(untold.contains("whether a question holds it is not known"), "{untold}");
    Ok(())
}

/// A table GitHub cannot answer for lists each PR by its turn, and logs why it holds no PR state.
#[test]
fn a_table_without_githubs_states_says_why() -> Outcome {
    let folder = Folder::open()?;
    let task = folder.create("Gate dry run")?;
    let linked = PrLinked {
        url: pull(URL),
        author: String::new(),
    };
    folder.append(&task, "manager", linked, None)?;
    let github = FakeGitHub {
        failing: [Batch::PrStates].into(),
        ..FakeGitHub::new()
    };
    let (table, said) = Warnings::during(|| Table::of(&folder.store, &github, Path::new(LOG), &BTreeMap::new()));
    assert!(
        table?
            .to_string()
            .contains(&format!("  {URL}  waiting on author since "))
    );
    assert!(
        said.contains("without GitHub's state") && said.contains("HTTP 502"),
        "{said}"
    );
    Ok(())
}

/// A PR co's sync recorded merged is final: the table prints it merged without asking GitHub, which it asks only for
/// the rest, a closed PR among them since it can reopen. Break: ask GitHub for every PR, and the merged one is asked.
#[test]
fn the_table_asks_github_only_for_prs_the_store_does_not_hold_as_merged() -> Outcome {
    let folder = Folder::open()?;
    let task = folder.create("Gate dry run")?;
    let open = "https://github.com/ada/company/pull/11";
    for url in [URL, FIRST, open] {
        let linked = PrLinked {
            url: pull(url),
            author: String::new(),
        };
        folder.append(&task, "manager", linked, None)?;
    }
    for (url, state) in [(URL, PrState::Merged), (FIRST, PrState::Closed)] {
        let settled = PrSettled { url: pull(url), state };
        folder.append(&task, "manager", settled, None)?;
    }
    let mut github = FakeGitHub::new();
    github.states.insert(FIRST.into(), PrState::Closed);
    let table = Table::of(&folder.store, &github, Path::new(LOG), &BTreeMap::new())?.to_string();
    assert_eq!(github.batched(Batch::PrStates), [FIRST, open]);
    let lines: Vec<&str> = table.lines().skip(1).collect();
    assert_eq!(lines[..2], [format!("  {URL}  merged"), format!("  {FIRST}  closed")]);
    assert!(
        lines[2].starts_with(&format!("  {open}  waiting on author since ")),
        "{table}"
    );
    Ok(())
}

/// A link the store spells in capitals is shown in its one spelling, with the state GitHub tells of its PR. Break: keep
/// the capitals of a stored link.
#[test]
fn a_link_spelt_in_capitals_shows_its_pr_s_state() -> Outcome {
    let folder = Folder::open()?;
    let task = folder.create("Gate dry run")?;
    let spelt = "https://github.com/Ada/Company/pull/9";
    let linked = PrLinked {
        url: pull(URL),
        author: String::new(),
    };
    folder.append(&task, "manager", linked, None)?;
    let log = folder.store.root().join(&task).join("events.jsonl");
    fs::write(&log, fs::read_to_string(&log)?.replace(URL, spelt))?;
    let mut github = FakeGitHub::new();
    github.states.insert(URL.into(), PrState::Closed);

    let table = Table::of(&folder.store, &github, Path::new(LOG), &BTreeMap::new())?.to_string();

    assert_eq!(table.lines().nth(1), Some(format!("  {URL}  closed").as_str()));
    Ok(())
}

/// test_members_steps_and_blockers, the board's half: a new task is at intake, and the board's version is 1.
#[test]
fn the_board_lists_every_task_at_its_step() -> Outcome {
    let folder = Folder::open()?;
    let first = folder.create("Gate dry run")?;
    let second = folder.create("Board")?;
    let board = Board::of(&folder.store, &StaffLimits::default())?;
    let listed: Vec<(&str, Step)> = board.tasks.iter().map(|task| (task.id.as_str(), task.step)).collect();
    assert_eq!(
        listed,
        [(first.as_str(), Step::Intake), (second.as_str(), Step::Intake)]
    );
    assert!(board.to_json()?.starts_with(r#"{"v": 1, "tasks": [{"id": ""#));
    Ok(())
}

/// The board and the table list the open tasks by orbit, never by id, each with its place.
#[test]
fn the_board_lists_open_tasks_by_orbit() -> Outcome {
    let folder = Folder::open()?;
    let ids: Vec<String> = ["a", "b", "c"]
        .iter()
        .map(|name| folder.create_in("ada/shop", name))
        .collect::<Result<_, _>>()?;
    for (id, to) in [(&ids[0], Orbit::Later), (&ids[2], Orbit::Now)] {
        folder.append(id, "manager", Moved { to, word: None }, None)?;
    }
    let board = Board::of(&folder.store, &StaffLimits::default())?;
    let listed: Vec<_> = board
        .tasks
        .iter()
        .map(|task| (&task.id, task.orbit, task.placed))
        .collect();
    let since = |id: &String| Ok::<_, LoadError>(folder.store.load(id)?.place().map(|place| place.since));
    let (later, now) = (since(&ids[0])?, since(&ids[2])?);
    assert!(later.is_some() && now.is_some());
    assert_eq!(
        listed,
        [
            (&ids[2], Some(Orbit::Now), now),
            (&ids[0], Some(Orbit::Later), later),
            (&ids[1], None, None)
        ]
    );
    let table = Table::of(&folder.store, &FakeGitHub::new(), Path::new(LOG), &BTreeMap::new())?.to_string();
    let orbits: Vec<&str> = table.lines().take(3).map(|line| &line[..5]).collect();
    assert_eq!(orbits, ["now  ", "later", "-    "]);
    Ok(())
}

/// test_each_required_group_shows_its_state_at_the_head_and_who_holds_it, the roster's half: a standing member holds
/// the seats of its position, a reviewer the developer's.
#[test]
fn a_standing_member_holds_the_seats_of_its_position() -> Outcome {
    let folder = Folder::open()?;
    let task = folder.create("Gate dry run")?;
    folder.hire("rev-1", "reviewer")?;
    let linked = PrLinked {
        url: pull(URL),
        author: String::new(),
    };
    folder.append(&task, "author", linked, None)?;
    let verdict = On::pr(HEAD, &[&["developer"]]).ballot("developer", Decision::Approve);
    folder.append(&task, "author", verdict, Some("self-review"))?;
    let board = Board::of(&folder.store, &StaffLimits::default())?;
    let pr = &board.tasks[0].prs[0];
    let waiting = seat("developer", Seated::Waiting, &["rev-1"]);
    assert_eq!(pr.seats, [waiting]);
    Ok(())
}

/// A standing member holds no seat its limits keep it from, and the seat falls to the others of its position.
///
/// Break: seat the standing members by position alone, and the limited reviewer holds the seat too.
#[test]
fn a_standing_member_holds_no_seat_its_limits_keep_it_from() -> Outcome {
    let folder = Folder::open()?;
    let task = folder.create("Gate dry run")?;
    folder.hire("rev-1", "reviewer")?;
    folder.hire("rev-2", "reviewer")?;
    let linked = PrLinked {
        url: pull(URL),
        author: String::new(),
    };
    folder.append(&task, "author", linked, None)?;
    let verdict = On::pr(HEAD, &[&["developer"]]).ballot("developer", Decision::Approve);
    folder.append(&task, "author", verdict, Some("self-review"))?;
    let limits = StaffLimits {
        limits: vec![Limit {
            member: member_name("rev-1"),
            never: Never::Reviews,
            reason: "a test".into(),
        }],
    };
    let board = Board::of(&folder.store, &limits)?;
    assert_eq!(
        board.tasks[0].prs[0].seats,
        [seat("developer", Seated::Waiting, &["rev-2"])]
    );
    Ok(())
}

/// A task whose log does not load shows under `unreadable` with why, and the others still list.
#[test]
fn a_task_whose_log_does_not_load_shows_as_unreadable() -> Outcome {
    let folder = Folder::open()?;
    let task = folder.create("Gate dry run")?;
    let broken = folder.store.root().join("T-0009");
    fs::create_dir_all(&broken)?;
    fs::write(broken.join("events.jsonl"), "{\"v\": 1, \"kind\": \"step\"}\n")?;
    let board = Board::of(&folder.store, &StaffLimits::default())?;
    assert_eq!(
        board.tasks.iter().map(|listed| listed.id.as_str()).collect::<Vec<_>>(),
        [task.as_str()]
    );
    assert_eq!(
        board.unreadable.keys().map(String::as_str).collect::<Vec<_>>(),
        ["T-0009"]
    );
    Ok(())
}

/// test_the_board_reads_while_another_command_holds_the_store_lock, the board's half.
#[test]
fn the_board_reads_while_another_command_holds_the_store_lock() -> Outcome {
    let folder = Folder::open()?;
    folder.create("Gate dry run")?;
    let (sent, read) = mpsc::channel();
    folder
        .store
        .write(|_| {
            thread::scope(|scope| {
                scope.spawn(|| {
                    sent.send(
                        Board::of(&folder.store, &StaffLimits::default())
                            .map(|board| board.tasks.len())
                            .map_err(|e| e.to_string()),
                    )
                });
                Ok::<_, StoreError>(read.recv_timeout(Duration::from_secs(10)))
            })
        })??
        .map_err(|e| -> Box<dyn Error> { e.into() })
        .map(|count| assert_eq!(count, 1))
}

/// The board's document: its version first, each field in its place, its time strings as the log has them.
#[test]
fn the_board_writes_its_document() -> Outcome {
    let mut case = Case::new();
    case.at("10:01").verdict("peer", Decision::Changes, OLD, GROUPS);
    case.at("10:02").block("developer", 1, "Which lock?");
    case.at("10:06").by(
        "manager",
        Moved {
            to: Orbit::Next,
            word: None,
        },
    );
    let listed = Listed::of(&case.task(), &Seating::default());
    let board = Board {
        tasks: vec![listed],
        unreadable: BTreeMap::from([("T-0009".to_owned(), "event 1: no `created`".to_owned())]),
    };
    let (ten, one, two, six) = (at("10:00"), at("10:01"), at("10:02"), at("10:06"));
    let step = |name: &str| format!(r#"{{"step": "{name}", "at": "{ten}", "note": ""}}"#);
    let member = |who: &str, role: &str| {
        let claude = if who == "manager" { r#""claude-manager""# } else { "" };
        format!(
            r#"{{"session": "local_{who}", "role": "{role}", "name": "dry-{who}", "repo": null, "claude": [{claude}]}}"#
        )
    };
    let members = [
        member("manager", "manager").replace("dry-manager", ""),
        member("developer", "developer"),
        member("peer", "developer"),
        member("team-lead", "team-lead"),
        member("security-auditor", "security-auditor"),
        member("architect", "architect"),
    ]
    .join(", ");
    let steps = [step("intake"), step("triage"), step("execution")].join(", ");
    let turn = format!(
        r#"{{"who": "author", "since": "{one}", "sha": "{OLD}", "notify": ["local_developer"], "missing": [], "decide": []}}"#
    );
    let seats = r#"[{"roles": ["developer"], "state": "changes", "holders": ["local_peer"]}, {"roles": ["security-auditor"], "state": "waiting", "holders": ["local_security-auditor"]}]"#;
    let rounds = format!(r#"[{{"sha": "{OLD}", "at": "{one}", "by": ["developer"]}}]"#);
    let pr = format!(
        r#"{{"url": "{URL}", "author": "local_developer", "linked": "{ten}", "turn": {turn}, "seats": {seats}, "rounds": {rounds}}}"#
    );
    let blocker =
        format!(r#"{{"id": "B1", "role": "developer", "what": "Which lock?", "to": "team-lead", "at": "{two}"}}"#);
    let task = format!(
        r#"{{"id": "T-0001", "title": "Gate dry run", "step": "execution", "route": "direct", "steps": [{steps}], "members": [{members}], "prs": [{pr}], "blockers": [{blocker}], "orbit": "next", "placed": "{six}", "decisions": 0}}"#
    );
    let expected = format!(r#"{{"v": 1, "tasks": [{task}], "unreadable": {{"T-0009": "event 1: no `created`"}}}}"#);
    assert_eq!(board.to_json()?, expected);
    Ok(())
}
