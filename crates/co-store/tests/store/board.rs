//! The task store as the company board reads it. Each case writes the events the company's commands write; the cases of
//! `co task list` itself are co-cli's.

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    slice,
    sync::{
        Arc,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_core::{
    At,
    Blocker,
    Body,
    Build,
    Command,
    CommandRunner,
    Config,
    Created,
    Decision,
    Done,
    Joined,
    Limit,
    Moved,
    Never,
    Orbit,
    PrLinked,
    PrSettled,
    PrState,
    Refusal,
    Resolved,
    RouteName,
    Routing,
    RunError,
    StaffLimits,
    StoreJson,
    TaskId,
};
use co_fixtures::{
    Suite,
    carry::MainMerge,
    member_name,
    movers::{
        FoundLast,
        none_carried,
    },
    orders::Orders as _,
    settings::settings,
    tasks::{
        commit_id,
        pull,
    },
};
use co_github::Carried;
use co_store::{
    Does,
    Judged,
    LastMover,
    Mover,
    Unjudged,
    board::{
        Board,
        BoardError,
        Boards,
        Form,
        Listed,
        ListedSeat,
        Member,
        OpenBlocker,
        Pr,
        Table,
    },
    log::LogRow as _,
    page::{
        Page,
        RowStages,
        Told,
    },
    publish::Logs,
    raised::{
        Raised,
        RaisedId,
        Stands,
        TaskQuestions,
        TellsQuestions,
    },
    roster::{
        Change,
        Seating,
        Session,
        Sitter,
    },
    store::{
        ReadStore,
        Store,
        StoreError,
        Writer,
    },
    task::{
        Asks,
        LoadError,
        NoCarry,
        Round,
        Seated,
        Step,
        Tasks as _,
        Turn,
    },
};
use co_sys::Used;
use serde::Deserialize;

use crate::turns::{
    Case,
    On,
    id,
};

/// The publishers' logs, as the table names them.
fn logs() -> Logs {
    Logs {
        daemon: "/daemon.log".into(),
        commands: "/commands.log".into(),
    }
}

type Outcome = Result<(), Box<dyn Error>>;

/// What the board goes by where no judgement is at hand.
trait ByThreads {
    /// What the threads alone tell at half past ten of the tests' day, with these carried approves.
    fn by_threads(&self) -> Judged<'_>;
}

impl ByThreads for Carried {
    fn by_threads(&self) -> Judged<'_> {
        Judged {
            movers: &Unjudged,
            carried: self,
            now: at("10:30"),
        }
    }
}

const REPO: &str = "ada/company";
const URL: &str = "https://github.com/ada/company/pull/9";
/// A second PR of the task.
const FIRST: &str = "https://github.com/ada/company/pull/10";
const HEAD: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const OLD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const GROUPS: &[&[&str]] = &[&["developer"], &["security-auditor"]];

/// The moment `time` on the tests' day.
fn at(time: &str) -> At {
    format!("2026-12-17T{time}:00+00:00")
        .parse()
        .expect("a moment")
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

impl Case {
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

    fn listed(&self, standing: &Seating) -> Listed {
        Listed::of(&self.task(), standing, &Carried::default().by_threads())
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

/// A branch that merged main after its reviews lacks none of them. Break: count an approve at its own commit alone, in
/// the board or in the table.
#[test]
fn an_approve_that_a_merge_of_main_carries_is_not_asked_again() -> Outcome {
    let mut case = Case::new();
    for who in ["developer", "peer", "security-auditor"] {
        case.verdict(who, Decision::Approve, On::pr(OLD, GROUPS));
    }
    case.verdict("developer", Decision::Approve, On::pr(HEAD, GROUPS));
    let merge = MainMerge {
        pr: pull(URL),
        merged: commit_id(HEAD),
        reviewed: commit_id(OLD),
    };
    let carried = merge.recorded();
    let lacking = |carried: &Carried| {
        let listed = Listed::of(&case.task(), &standing(&[]), &carried.by_threads());
        listed.prs[0].turn.as_ref().map(|turn| turn.missing.len())
    };
    assert_eq!(
        (lacking(&Carried::default()), lacking(&carried)),
        (Some(2), Some(0))
    );
    Ok(())
}

/// The list and the document say whose move a request was judged to wait for, else what its thread tells, which names nobody
/// to merge. Breaks: go by the thread before the judgement; keep one that something changed since; or name a merger where
/// every review is in.
#[test]
fn the_board_tells_the_move_a_request_was_judged_to_wait_for() -> Outcome {
    let folder = Folder::open()?;
    let task = folder.create("Gate dry run")?;
    let linked = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    folder.append(&task, "manager", linked, None)?;
    let judged = FoundLast::of(None);
    let carried = Carried::default();
    let told = || -> Result<_, Box<dyn Error>> {
        let judged = Judged {
            movers: &judged,
            ..carried.by_threads()
        };
        let table = Table::of(&folder.store, &logs(), &BTreeMap::new(), &judged)?;
        let listed = Listed::of(&folder.store.load(&task)?, &standing(&[]), &judged);
        let step = Mover::told(listed.prs[0].mover.as_ref());
        let line = table.to_string();
        assert!(
            line.contains(&format!("waiting on {step}, since ")),
            "{line}"
        );
        let index = folder.store.index()?;
        let page = Page::of(
            &folder.store,
            &index,
            &folder.store.load(&task)?,
            Told {
                judged: Some(&judged),
                ..Told::default()
            },
        )?
        .to_string();
        assert!(
            page.contains(&format!("waiting on {step}, since ")),
            "{page}"
        );
        Ok(listed.prs[0].mover.clone())
    };
    let own = Some(Mover::Author(Does::Review));
    assert_eq!(told()?, own);
    judged.finds(Some(Mover::Owner));
    assert_eq!(told()?, Some(Mover::Owner));
    judged.finds_last(Some(LastMover {
        mover: Mover::Owner,
        old: true,
    }));
    assert_eq!(told()?, own);

    let mut case = Case::new();
    for who in ["developer", "peer", "security-auditor", "team-lead"] {
        case.verdict(who, Decision::Approve, On::pr(HEAD, GROUPS));
    }
    let complete = case.pr(URL, &standing(&[]));
    assert_eq!(complete.mover, None);
    assert_eq!(
        complete.turn.map(|turn| turn.is_complete()),
        Some(true),
        "its merge is all that is left"
    );
    Ok(())
}

/// A merged request stays in the document, without a move. Break: leave it out, as it has no turn.
#[test]
fn the_document_keeps_a_settled_request() -> Outcome {
    let mut case = Case::new();
    case.settle(URL, PrState::Merged);
    let pr = case.pr(URL, &standing(&[]));
    assert_eq!(
        (pr.state, &pr.mover, &pr.turn),
        (PrState::Merged, &None, &None)
    );
    let json = StoreJson { ascii: false }.write(&pr)?;
    assert!(
        json.contains(r#""state": "merged", "mover": null, "turn": null"#),
        "{json}"
    );
    Ok(())
}

/// test_a_pr_shows_its_turn_missing_groups_and_rounds
#[test]
fn a_pr_shows_its_turn_missing_groups_and_rounds() {
    let mut case = Case::new();
    case.at("10:01")
        .verdict("peer", Decision::Changes, On::pr(OLD, GROUPS));
    case.at("10:02")
        .verdict("security-auditor", Decision::Changes, On::pr(OLD, GROUPS));
    case.at("10:03")
        .verdict("developer", Decision::Approve, On::pr(HEAD, GROUPS));
    case.at("10:04")
        .verdict("peer", Decision::Approve, On::pr(HEAD, GROUPS));
    let shown = Pr {
        url: pull(URL),
        author: id("developer"),
        linked: at("10:00"),
        state: PrState::Open,
        mover: Some(Mover::Reviewers(vec![strings(&["security-auditor"])])),
        turn: Some(Turn {
            asks: Some(Asks::Missing(vec![strings(&["security-auditor"])])),
            since: at("10:04"),
            sha: Some(commit_id(HEAD)),
            notify: vec![id("security-auditor")],
            missing: vec![strings(&["security-auditor"])],
            decide: Vec::new(),
        }),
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
    case.verdict("security-auditor", Decision::Approve, On::pr(OLD, required));
    case.verdict("developer", Decision::Approve, On::pr(HEAD, required));
    case.verdict("peer", Decision::Approve, On::pr(HEAD, required));
    case.verdict("team-lead", Decision::Changes, On::pr(HEAD, required));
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
        case.verdict(who, Decision::Approve, on);
    }
    let peer = seat("developer", Seated::Approved, &["peer"]);
    let alone = standing(&[("security-auditor", "security-auditor")]);
    let nobody = seat("security-auditor", Seated::Waiting, &[]);
    assert_eq!(case.pr(FIRST, &alone).seats, [peer.clone(), nobody]);
    let another = standing(&[
        ("security-auditor", "security-auditor"),
        ("aud-2", "security-auditor"),
    ]);
    let held = seat("security-auditor", Seated::Waiting, &["aud-2"]);
    assert_eq!(case.pr(FIRST, &another).seats, [peer, held]);
}

/// The board's document of the task `a_listed_task_writes_as_the_boards_document_and_reads_back` lists, as `co task list
/// --json` wrote it before its tasks derived their serde.
const WRITTEN: &str = r#"{"id": "T-0001", "title": "Gate dry run", "step": "execution", "route": "direct", "steps": [{"step": "intake", "at": "2026-12-17T10:00:00+00:00", "note": ""}, {"step": "triage", "at": "2026-12-17T10:00:00+00:00", "note": ""}, {"step": "execution", "at": "2026-12-17T10:00:00+00:00", "note": ""}], "members": [{"session": "local_manager", "role": "manager", "name": "", "repo": null, "claude": ["claude-manager"]}, {"session": "local_developer", "role": "developer", "name": "dry-developer", "repo": null, "claude": []}, {"session": "local_peer", "role": "developer", "name": "dry-peer", "repo": null, "claude": []}, {"session": "local_team-lead", "role": "team-lead", "name": "dry-team-lead", "repo": null, "claude": []}, {"session": "local_security-auditor", "role": "security-auditor", "name": "dry-security-auditor", "repo": null, "claude": []}, {"session": "local_architect", "role": "architect", "name": "dry-architect", "repo": null, "claude": []}], "prs": [{"url": "https://github.com/ada/company/pull/9", "author": "local_developer", "linked": "2026-12-17T10:00:00+00:00", "state": "open", "mover": {"reviewers": [["developer"], ["security-auditor"]]}, "turn": {"asks": {"missing": [["developer"], ["security-auditor"]]}, "since": "2026-12-17T10:03:00+00:00", "sha": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa", "notify": ["local_peer", "local_security-auditor"], "missing": [["developer"], ["security-auditor"]], "decide": []}, "seats": [{"roles": ["developer"], "state": "waiting", "holders": ["local_peer"]}, {"roles": ["security-auditor"], "state": "waiting", "holders": ["local_security-auditor"]}], "rounds": [{"sha": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb", "at": "2026-12-17T10:01:00+00:00", "by": ["developer"]}]}], "blockers": [{"id": "B1", "role": "developer", "what": "Which lock?", "to": "team-lead", "at": "2026-12-17T10:05:00+00:00"}], "orbit": "next", "placed": "2026-12-17T10:06:00+00:00", "decisions": 0}"#;

/// A task writes as the board's document and reads back to the same text.
#[test]
fn a_listed_task_writes_as_the_boards_document_and_reads_back() -> Outcome {
    let mut case = Case::new();
    case.at("10:01")
        .verdict("peer", Decision::Changes, On::pr(OLD, GROUPS));
    case.at("10:03")
        .verdict("developer", Decision::Approve, On::pr(HEAD, GROUPS));
    case.at("10:05").block("developer", 1, "Which lock?");
    case.at("10:06").by(
        "manager",
        Moved {
            to: Orbit::Next,
            word: None,
        },
    );
    let listed = case.listed(&Seating::default());
    let json = StoreJson { ascii: false }.write(&listed)?;
    assert_eq!(json, WRITTEN);
    assert_eq!(serde_json::from_str::<Listed>(&json)?, listed);
    let older = json.replace(r#""state": "open", "#, "");
    let refused = serde_json::from_str::<Listed>(&older).expect_err("no state");
    assert!(refused.to_string().contains("`state`"), "{refused}");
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
    assert_eq!(
        (listed.step, listed.route),
        (Step::Execution, Some(RouteName::Direct))
    );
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
    let scoped = case
        .task()
        .scopes
        .get(&id("scoped"))
        .map(|repos| repos.join(", "));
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
        let mut writer = Writer {
            session: &self.manager,
            routing: &self.routing,
            carry: &mut NoCarry,
        };
        let task = self.store.write(|write| {
            write.create(
                Created {
                    title: title.to_owned(),
                    repos: vec![repo.into()],
                    differs: None,
                },
                "",
                writer.again(),
                &self.build,
            )
        })?;
        Ok(task.id)
    }

    /// `body` appended to `task` by `who`, with `text` for its thread.
    fn append(
        &self,
        task: &str,
        who: &str,
        body: impl Into<Body>,
        text: Option<&str>,
    ) -> Result<(), Box<dyn Error>> {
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
        self.store
            .append(task, |_| Ok::<_, LoadError>(body.clone()), writer, text)?;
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
        self.store
            .write(|write| write.add_lines("staff", slice::from_ref(&line), "hire"))?;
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
        url: pull(url).into(),
        author: String::new(),
    };
    folder.append(&task, "manager", linked(URL), None)?;
    folder.append(&task, "manager", linked(FIRST), None)?;
    let merged = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    folder.append(&task, "manager", merged, None)?;
    let broken = folder.store.root().join("T-0099");
    fs::create_dir_all(&broken)?;
    fs::write(broken.join("events.jsonl"), "no event\n")?;
    let board = Board::of(&folder.store, &StaffLimits::default())?;
    let decisions = BTreeMap::from([(task.clone(), 2)]);
    let board = board.with_decisions(&decisions);
    assert_eq!(board.tasks[0].decisions, 2);
    let turn = board.tasks[0].prs[1].turn.as_ref();
    let since = turn.ok_or("an open request has a turn")?.since;
    let error = board
        .unreadable
        .get("T-0099")
        .ok_or("T-0099 reads as unreadable")?;
    let table = Table::of(
        &folder.store,
        &logs(),
        &decisions,
        &Carried::default().by_threads(),
    )?;
    assert_eq!(
        table.to_string(),
        format!(
            concat!(
                "next   {task}  intake         Gate dry run\n",
                "  decisions that hold: 2, .tasks/{task}/decisions.md\n",
                "  {URL}  merged\n",
                "  {FIRST}  waiting on its author: review it yourself first, since {since}\n",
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

/// Runs no program: whoever starts one fails its test.
struct Nothing;

impl CommandRunner for Nothing {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        panic!("it starts {:?}", command.argv());
    }
}

/// A task's page: its members by role and name, the PRs neither merged nor closed with whose move they wait on, the
/// blockers nobody answered, and the plan's open rows. Breaks, each in turn: list a merged PR, an
/// answered blocker or a done row; keep the plan's order where the subtasks
/// have one of their own; or read the plan from git, which a page starts not once.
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
            url: pull(url).into(),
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
    let plan = "| task | owner | points | feature | state |\n|---|---|---|---|---|\n\
                | A the gate | ada | 3 | Gate | open |\n| B the lamp | bea |  | – | done |\n\
                | C the oven | bea |  | – | open |\n";
    fs::write(folder.store.root().join(&task).join("plan.md"), plan)?;
    let spec = "## Yard\n\n| name | feature | state |\n|---|---|---|\n| Gate | It opens. |  |\n| Bell | It rings. |  |\n";
    fs::write(folder.store.root().join(&task).join("spec.md"), spec)?;
    let settled = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    folder.append(&task, "manager", settled, None)?;
    let loaded = folder.store.load(&task)?;
    let since = Listed::of(&loaded, &standing(&[]), &Carried::default().by_threads()).prs
        [1]
    .turn
    .as_ref()
    .ok_or("an open request has a turn")?
    .since;

    let stages = RowStages {
        sum: "1 working; 1 not started".to_owned(),
        old: None,
        untold: None,
        rows: [(
            "A".to_owned(),
            "working: its member opens a request".to_owned(),
        )]
        .into(),
    };
    let index = folder.store.index()?;
    let page = |stages| {
        Page::of(
            &folder.store,
            &index,
            &loaded,
            Told {
                questions: Some(&TaskQuestions::default()),
                stages,
                judged: None,
            },
        )
    };
    let untold = page(None)?.to_string();
    assert!(
        untold.contains("how far they are is not told yet"),
        "{untold}"
    );
    let late = RowStages {
        old: Some("as GitHub stood 3 min ago".to_owned()),
        ..stages.clone()
    };
    let late = page(Some(&late))?.to_string();
    assert!(
        late.contains(
            "how far they are, as GitHub stood 3 min ago: 1 working; 1 not started\n"
        ),
        "{late}"
    );
    let before = Used::so_far().looks;
    let page = page(Some(&stages))?;
    assert_eq!(Used::so_far().looks - before, 0);

    assert_eq!(
        page.to_string(),
        format!(
            "{task}  {step}  Gate dry run\nmembers\n  developer: ada, bea\n  manager: manager\npull requests, 1 open of \
             2\n  {FIRST}  waiting on its author: review it yourself first, since {since}\nwhom each waits on is told by its thread alone: the daemon did not tell\nopen blockers\n  B2 to team-lead: which name\nsubtasks, \
             2 open with 3 points, 1 of them without points, 1 done with 0 points, 1 of them without points\nhow far they are: 1 working; 1 not started\n  A the gate  ada  points 3\n    working: its member opens a request\n  C the oven  bea\n\
             features that no row builds, 1 of 2\n  Bell\n",
            step = loaded.step(),
        )
    );
    folder.store.order_rows(&task, &["C", "A"]);
    // As in the work tree of a branch.
    fs::write(folder.store.root().join(".git"), "")?;
    let committed = ReadStore::branch(folder.store.root(), Nothing);
    let index = committed.index()?;
    let ordered = Page::of(&committed, &index, &loaded, Told::default())?.to_string();
    assert!(
        ordered.contains("\n  C the oven  bea\n  A the gate  ada  points 3\n"),
        "{ordered}"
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
        let raised =
            asked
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
        self.0
            .clone()
            .ok_or_else(|| Refusal::new("nobody tells the questions"))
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
            store: Arc::new(ReadStore::folder(folder.store.root().to_owned())),
            publish_logs: logs(),
            settings: settings(StaffLimits::default()),
            decisions: Box::new(|_| BTreeMap::new()),
            questions: Arc::new(questions),
            carried: none_carried(),
            movers: Arc::new(FoundLast::of(None)),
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
    let index = folder.store.index()?;
    let told = Page::of(
        &folder.store,
        &index,
        &task,
        Told {
            questions: Asked::open()?.0.as_ref(),
            ..Told::default()
        },
    )?
    .to_string();
    assert!(
        told.contains(
            "open blockers\n  Q-0001 to team-lead: which lamp\nsubtasks, 0 open"
        ),
        "{told}"
    );
    let untold = Page::of(&folder.store, &index, &task, Told::default())?.to_string();
    assert!(
        untold.contains("whether a question holds it is not known"),
        "{untold}"
    );
    Ok(())
}

/// A PR prints as co's sync recorded it, and an open one its move. Break: print the move of a closed one.
#[test]
fn the_table_prints_each_pr_as_the_store_recorded_it() -> Outcome {
    let folder = Folder::open()?;
    let task = folder.create("Gate dry run")?;
    let open = "https://github.com/ada/company/pull/11";
    for url in [URL, FIRST, open] {
        let linked = PrLinked {
            url: pull(url).into(),
            author: String::new(),
        };
        folder.append(&task, "manager", linked, None)?;
    }
    for (url, state) in [(URL, PrState::Merged), (FIRST, PrState::Closed)] {
        let settled = PrSettled {
            url: pull(url).into(),
            state,
        };
        folder.append(&task, "manager", settled, None)?;
    }
    let table = Table::of(
        &folder.store,
        &logs(),
        &BTreeMap::new(),
        &Carried::default().by_threads(),
    )?
    .to_string();
    let lines: Vec<&str> = table.lines().skip(1).collect();
    assert_eq!(
        lines[..2],
        [format!("  {URL}  merged"), format!("  {FIRST}  closed")]
    );
    assert!(
        lines[2].starts_with(&format!(
            "  {open}  waiting on its author: review it yourself first, since "
        )),
        "{table}"
    );
    Ok(())
}

/// A link the store spells in capitals is shown in its one spelling, with the state recorded of its PR. Break: keep
/// the capitals of a stored link.
#[test]
fn a_link_spelt_in_capitals_shows_its_pr_s_state() -> Outcome {
    let folder = Folder::open()?;
    let task = folder.create("Gate dry run")?;
    let spelt = "https://github.com/Ada/Company/pull/9";
    let linked = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    folder.append(&task, "manager", linked, None)?;
    let log = folder.store.root().join(&task).join("events.jsonl");
    fs::write(&log, fs::read_to_string(&log)?.replace(URL, spelt))?;
    let closed = PrSettled {
        url: pull(URL).into(),
        state: PrState::Closed,
    };
    folder.append(&task, "manager", closed, None)?;
    let table = Table::of(
        &folder.store,
        &logs(),
        &BTreeMap::new(),
        &Carried::default().by_threads(),
    )?
    .to_string();

    assert_eq!(
        table.lines().nth(1),
        Some(format!("  {URL}  closed").as_str())
    );
    Ok(())
}

/// test_members_steps_and_blockers, the board's half: a new task is at intake, and the board's version is 1.
#[test]
fn the_board_lists_every_task_at_its_step() -> Outcome {
    let folder = Folder::open()?;
    let first = folder.create("Gate dry run")?;
    let second = folder.create("Board")?;
    let board = Board::of(&folder.store, &StaffLimits::default())?;
    let listed: Vec<(&str, Step)> = board
        .tasks
        .iter()
        .map(|task| (task.id.as_str(), task.step))
        .collect();
    assert_eq!(
        listed,
        [
            (first.as_str(), Step::Intake),
            (second.as_str(), Step::Intake)
        ]
    );
    assert!(
        board
            .to_json()?
            .starts_with(r#"{"v": 2, "tasks": [{"id": ""#)
    );
    Ok(())
}

/// The board and the table list the open tasks by orbit, never by id, each with its place, and by the manager's order once
/// there is one. Break: go by the orbits after it too.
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
    let since = |id: &String| {
        Ok::<_, LoadError>(folder.store.load(id)?.place().map(|place| place.since))
    };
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
    let table = Table::of(
        &folder.store,
        &logs(),
        &BTreeMap::new(),
        &Carried::default().by_threads(),
    )?
    .to_string();
    let orbits: Vec<&str> = table.lines().take(3).map(|line| &line[..5]).collect();
    assert_eq!(orbits, ["now  ", "later", "-    "]);

    folder.store.order_tasks(&[&ids[1], &ids[0], &ids[2]]);
    let table = Table::of(
        &folder.store,
        &logs(),
        &BTreeMap::new(),
        &Carried::default().by_threads(),
    )?
    .to_string();
    let lines = table
        .lines()
        .take(3)
        .map(|line| line.split_whitespace().take(2));
    let places: Vec<String> = lines
        .map(|words| words.collect::<Vec<_>>().join(" "))
        .collect();
    assert_eq!(
        places,
        [
            format!("1 {}", ids[1]),
            format!("2 {}", ids[0]),
            format!("3 {}", ids[2])
        ]
    );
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
        url: pull(URL).into(),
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
        url: pull(URL).into(),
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
        ..StaffLimits::default()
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
    fs::write(
        broken.join("events.jsonl"),
        "{\"v\": 1, \"kind\": \"step\"}\n",
    )?;
    let board = Board::of(&folder.store, &StaffLimits::default())?;
    assert_eq!(
        board
            .tasks
            .iter()
            .map(|listed| listed.id.as_str())
            .collect::<Vec<_>>(),
        [task.as_str()]
    );
    assert_eq!(
        board
            .unreadable
            .keys()
            .map(String::as_str)
            .collect::<Vec<_>>(),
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
    case.at("10:01")
        .verdict("peer", Decision::Changes, On::pr(OLD, GROUPS));
    case.at("10:02").block("developer", 1, "Which lock?");
    case.at("10:06").by(
        "manager",
        Moved {
            to: Orbit::Next,
            word: None,
        },
    );
    let listed = case.listed(&Seating::default());
    let board = Board {
        tasks: vec![listed],
        unreadable: BTreeMap::from([(
            "T-0009".to_owned(),
            "event 1: no `created`".to_owned(),
        )]),
    };
    let (ten, one, two, six) = (at("10:00"), at("10:01"), at("10:02"), at("10:06"));
    let step = |name: &str| format!(r#"{{"step": "{name}", "at": "{ten}", "note": ""}}"#);
    let member = |who: &str, role: &str| {
        let claude = if who == "manager" {
            r#""claude-manager""#
        } else {
            ""
        };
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
        r#"{{"asks": "own", "since": "{one}", "sha": "{OLD}", "notify": ["local_developer"], "missing": [], "decide": []}}"#
    );
    let seats = r#"[{"roles": ["developer"], "state": "changes", "holders": ["local_peer"]}, {"roles": ["security-auditor"], "state": "waiting", "holders": ["local_security-auditor"]}]"#;
    let rounds = format!(r#"[{{"sha": "{OLD}", "at": "{one}", "by": ["developer"]}}]"#);
    let pr = format!(
        r#"{{"url": "{URL}", "author": "local_developer", "linked": "{ten}", "state": "open", "mover": {{"author": "review"}}, "turn": {turn}, "seats": {seats}, "rounds": {rounds}}}"#
    );
    let blocker = format!(
        r#"{{"id": "B1", "role": "developer", "what": "Which lock?", "to": "team-lead", "at": "{two}"}}"#
    );
    let task = format!(
        r#"{{"id": "T-0001", "title": "Gate dry run", "step": "execution", "route": "direct", "steps": [{steps}], "members": [{members}], "prs": [{pr}], "blockers": [{blocker}], "orbit": "next", "placed": "{six}", "decisions": 0}}"#
    );
    let expected = format!(
        r#"{{"v": 2, "tasks": [{task}], "unreadable": {{"T-0009": "event 1: no `created`"}}}}"#
    );
    assert_eq!(board.to_json()?, expected);
    Ok(())
}
