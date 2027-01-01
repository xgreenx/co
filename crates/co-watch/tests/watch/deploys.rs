//! The ends of deployments: which task's log tells of one, and that it tells each attempt once.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    Body,
    Build,
    Conclusion,
    Deployed,
    PrLinked,
    RunRef,
    StaffLimits,
};
use co_fixtures::{
    assert_alike,
    github::FakeGitHub,
    logs::Warnings,
    settings::settings,
    tasks::{
        TaskFolder,
        URL,
        pull,
        session,
    },
};
use co_github::{
    JobAttempt,
    Landed,
    RunEvent,
    RunStatus,
    WorkflowRun,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        room::{
            Part,
            Room,
        },
    },
    msg::prompt::Starts as _,
    underway::{
        Running,
        Step,
        StepStands,
        Underway,
    },
};
use co_session::transcript::Transcript;
use co_store::task::Tasks as _;
use co_watch::{
    deploys::{
        DeployRow,
        Deploys,
        DeploysTold,
        RunNews,
    },
    duty::Duty as _,
    event::GitHubEvent,
    hook::Kind,
    prs::Hears as _,
    safeguards::{
        Row,
        Staffed,
    },
};

const NOW: &str = "2026-12-20T10:00:00Z";
const REPO: &str = "acme/site";
const ADA: &str = "ada";
/// The staffed task, which links [`URL`], and a second one.
const FIRST: &str = "T-0001";
const SECOND: &str = "T-0002";

/// The members' rows: the tasks each has one in.
#[derive(Clone, Default)]
struct Rows(BTreeMap<String, Vec<&'static str>>);

impl Staffed for Rows {
    fn transcripts(&self) -> Vec<(String, Transcript)> {
        Vec::new()
    }

    fn rows(&self, member: &str) -> Vec<Row> {
        let row = |task: &&str| Row {
            task: (*task).to_owned(),
            row: "A".to_owned(),
            lead: "dry-team-lead".to_owned(),
        };
        self.0.get(member).into_iter().flatten().map(row).collect()
    }
}

/// Two open tasks, a workflow that deploys the site, and the duty over them.
struct Desk {
    tasks: TaskFolder,
    github: Arc<FakeGitHub>,
    news: RunNews,
    duty: Deploys<FakeGitHub, Rows>,
    told: DeploysTold,
    room: Arc<Room>,
}

impl Desk {
    /// The desk after a first look, with [`ADA`]'s rows in `tasks`.
    fn with_rows(rows: &[&'static str]) -> Desk {
        let tasks = TaskFolder::open();
        tasks.staffed();
        tasks.create("The second", &session("local_manager"));
        let mut github = FakeGitHub::new();
        github.merged_in = BTreeMap::from([(
            REPO.to_owned(),
            vec![Landed {
                commit: "a".repeat(40).parse().expect("a commit"),
                tree: "a".repeat(40).parse().expect("a tree"),
                parent: None,
                pr: Some(URL.parse().expect("a link")),
            }],
        )]);
        let row = DeployRow {
            repo: REPO.parse().expect("a repository"),
            workflow: "deploy.yml".to_owned(),
            name: "The site".to_owned(),
            events: vec!["push".to_owned(), "workflow_dispatch".to_owned()],
        };
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let folder = tasks.suite().root().join("messages");
        let mailroom =
            Mailroom::start(&folder, &history, at("2026-12-20T10:00:00+00:00"))
                .expect("a mailroom");
        let room = Arc::new(Room::of(mailroom));
        let underway = Arc::new(Underway::of(Arc::clone(&room)));
        let (news, heard) =
            RunNews::of(Some(vec![row.clone()]).into(), Arc::clone(&underway));
        // Two jobs, the second after a person's approval; run 7 was tried twice.
        let job = |attempt, name: &str, status: RunStatus, conclusion| JobAttempt {
            id: 0,
            name: name.to_owned(),
            attempt,
            machine: true,
            status,
            conclusion,
            started: Some(at("2026-12-20T09:51:00+00:00")),
            ended: None,
        };
        let waiting = || RunStatus::Waiting;
        github.attempts = BTreeMap::from([(
            (REPO.to_owned(), 7),
            vec![
                job(1, "Plan", RunStatus::Completed, Some(Conclusion::Failure)),
                job(2, "Plan", RunStatus::Completed, Some(Conclusion::Success)),
                job(2, "Apply", waiting(), None),
            ],
        )]);
        let github = Arc::new(github);
        let duty = Deploys {
            rows: vec![row],
            github: Arc::clone(&github),
            staffed: Rows(BTreeMap::from([(ADA.to_owned(), rows.to_vec())])),
            staff: Arc::new(KeptStaff::of(Arc::clone(tasks.shared().reading()))),
            store: Arc::clone(tasks.shared()),
            settings: settings(StaffLimits::default()),
            heard,
            underway,
            tried: Vec::new(),
        };
        let mut desk = Desk {
            tasks,
            github,
            news,
            duty,
            told: DeploysTold::default(),
            room,
        };
        desk.look();
        desk
    }

    fn look(&mut self) {
        let now = NOW.parse().expect("a moment");
        let told = self
            .duty
            .pass(&mut self.told, now)
            .unwrap_or_else(|e| match e {});
        assert_eq!(told, []);
    }

    /// Run `id` of the workflow, started by `event`, of the commit `head` repeats.
    fn run(
        &self,
        id: u64,
        event: &str,
        head: &str,
        conclusion: Option<Conclusion>,
    ) -> WorkflowRun {
        let run = WorkflowRun {
            id,
            workflow: "deploy.yml".to_owned(),
            event: RunEvent::Other,
            head: head.repeat(40).parse().expect("a commit"),
            head_repo: REPO.to_owned(),
            url: link(id).to_string(),
            started: at("2026-12-20T09:50:00+00:00"),
            changed: at("2026-12-20T09:58:00+00:00"),
            conclusion,
            attempt: 1,
        };
        self.list(event, run.clone());
        run
    }

    /// Has GitHub list `run`, in place of what it listed for `event`.
    fn list(&self, event: &str, run: WorkflowRun) {
        self.lists(event, vec![run]);
    }

    /// Has GitHub list `runs`, in place of what it listed for `event`.
    fn lists(&self, event: &str, runs: Vec<WorkflowRun>) {
        let asked = [REPO, "deploy.yml", event, ""].map(str::to_owned);
        self.github
            .workflow_runs
            .lock()
            .expect("the runs")
            .insert(asked, runs);
    }

    /// The deployments `task`'s log tells: the run, the attempt and how it ended.
    fn told(&self, task: &str) -> Vec<(u64, u64, Conclusion)> {
        let task = self.tasks.store().load(task).expect("the task");
        let told = task.events.iter().filter_map(|event| match &event.body {
            Body::Deployed(told) => Some((told.run.id, told.attempt, told.how.clone())),
            _ => None,
        });
        told.collect()
    }
}

/// GitHub's event of a run or a check of the commit `head` repeats.
pub(crate) fn event(kind: Kind, repo: &str, head: &str) -> GitHubEvent {
    GitHubEvent {
        delivery: None,
        kind,
        repo: repo.parse().expect("a repository"),
        number: None,
        head: Some(head.repeat(40).parse().expect("a commit")),
        outside: None,
        going: true,
        change: None,
        branch: None,
        workflow: None,
        base: None,
        draft: None,
    }
}

fn at(text: &str) -> At {
    text.parse().expect("a moment")
}

fn link(id: u64) -> RunRef {
    format!("https://github.com/{REPO}/actions/runs/{id}")
        .parse()
        .expect("a link")
}

/// Break: refuse a build without the file, or take a file that does not parse for one without rows.
#[test]
fn a_build_without_the_file_deploys_nothing() {
    let folder = tempfile::tempdir().expect("a build folder");
    let build = Build::at(folder.path());
    assert_eq!(DeployRow::all(&build).expect("no rows"), []);
    fs::write(folder.path().join("deploys.toml"), "deploy = 1").expect("the file");
    let refused = DeployRow::all(&build)
        .expect_err("no rows in it")
        .to_string();
    assert!(
        refused.starts_with("deploys.toml does not parse: "),
        "{refused}"
    );
}

/// Break: write at the first look, or write without a look at the log, and an attempt stands there twice.
#[test]
fn the_end_of_each_attempt_is_told_once() {
    let mut desk = Desk::with_rows(&[]);
    let going = desk.run(7, "push", "a", None);
    desk.look();
    assert_eq!(desk.told(FIRST), []);
    let before = desk.told.clone();
    let failed = WorkflowRun {
        conclusion: Some(Conclusion::Failure),
        ..going
    };
    desk.list("push", failed.clone());
    desk.look();
    desk.look();
    assert_eq!(desk.told(FIRST), [(7, 1, Conclusion::Failure)]);
    // A daemon that stopped between the log's line and its own record looks again with the old one.
    desk.told = before;
    desk.look();
    assert_eq!(desk.told(FIRST), [(7, 1, Conclusion::Failure)]);
    let again = WorkflowRun {
        conclusion: Some(Conclusion::Success),
        attempt: 2,
        ..failed
    };
    desk.list("push", again);
    desk.look();
    assert_eq!(
        desk.told(FIRST),
        [(7, 1, Conclusion::Failure), (7, 2, Conclusion::Success)]
    );
    assert_eq!(desk.told(SECOND), []);
}

/// Break: leave a time or the row's words out of the line.
#[test]
fn the_line_holds_the_row_s_words_and_github_s_times() {
    let mut desk = Desk::with_rows(&[]);
    desk.run(7, "push", "a", Some(Conclusion::Success));
    desk.look();
    let task = desk.tasks.store().load(FIRST).expect("the task");
    let line = Deployed {
        run: link(7),
        attempt: 1,
        name: "The site".to_owned(),
        how: Conclusion::Success,
        started: at("2026-12-20T09:50:00+00:00"),
        ended: at("2026-12-20T09:58:00+00:00"),
    };
    assert_alike!(
        task.events.last().map(|event| &event.body),
        Some(&line.into())
    );
}

/// Break: write what had ended before the workflow was followed.
#[test]
fn what_ended_before_the_first_look_is_not_told() {
    let mut desk = Desk::with_rows(&[]);
    desk.told = DeploysTold::default();
    desk.run(7, "push", "a", Some(Conclusion::Success));
    desk.look();
    desk.look();
    assert_eq!(desk.told(FIRST), []);
}

/// Break: only log a workflow whose runs don't read, and a renamed file ends the following of its deployments unheard.
#[test]
fn a_workflow_whose_runs_do_not_read_is_tried_and_failed() {
    let mut desk = Desk::with_rows(&[]);
    let failed = |desk: &Desk| {
        let tried = desk.duty.tried().iter();
        tried
            .map(|one| (one.what.clone(), one.failed.is_some()))
            .collect::<Vec<_>>()
    };
    let both = |ends| {
        ["push", "workflow_dispatch"]
            .map(|on| (format!("the {on} deployments of The site in {REPO}"), ends))
    };
    assert_eq!(failed(&desk), both(false));
    desk.github
        .gone_workflows
        .lock()
        .expect("them")
        .insert("deploy.yml".to_owned());
    desk.look();
    assert_eq!(failed(&desk), both(true));
    let keys: Vec<String> = desk
        .duty
        .tried()
        .iter()
        .map(|one| one.key.to_string())
        .collect();
    let both =
        ["push", "workflow_dispatch"].map(|on| format!("runs {REPO} {on} The site"));
    assert_eq!(keys, both);
}

/// Break: keep one record for a workflow, whatever started its runs, and the old ones of another event are told as new.
#[test]
fn an_event_a_followed_row_gains_brings_no_old_run() {
    let mut desk = Desk::with_rows(&[]);
    desk.duty.rows[0].events = vec!["push".to_owned()];
    desk.told = DeploysTold::default();
    desk.look();
    desk.run(5, "workflow_dispatch", "a", Some(Conclusion::Success));
    desk.duty.rows[0]
        .events
        .push("workflow_dispatch".to_owned());
    desk.look();
    desk.look();
    assert_eq!(desk.told(FIRST), []);
    desk.run(6, "workflow_dispatch", "a", Some(Conclusion::Success));
    desk.look();
    assert_eq!(desk.told(FIRST), [(6, 1, Conclusion::Success)]);
}

/// Break: take the member's first task where it has several, or the commit's where it has one.
#[test]
fn a_run_a_member_started_belongs_to_the_task_of_its_rows() {
    let of = |rows: &[&'static str], head: &str| {
        let mut desk = Desk::with_rows(rows);
        let runs = BTreeSet::from([link(8)]);
        desk.news.started(&ADA.parse().expect("a name"), &runs);
        desk.run(8, "workflow_dispatch", head, None);
        desk.look();
        desk.run(8, "workflow_dispatch", head, Some(Conclusion::Success));
        desk.look();
        [FIRST, SECOND].map(|task| desk.told(task).len())
    };
    assert_eq!(of(&[SECOND], "a"), [0, 1]);
    assert_eq!(of(&[FIRST, SECOND], "a"), [1, 0]);
    assert_eq!(of(&[FIRST, SECOND], "b"), [0, 0]);
    assert_eq!(of(&[], "a"), [1, 0]);
}

/// A run whose starter has several tasks and whose commit came with no pull request belongs to none, and the log says
/// so, since nobody hears of its end. Break: answer well with nothing written, unheard.
#[test]
fn a_run_that_belongs_to_no_task_is_said_in_the_log() {
    let mut desk = Desk::with_rows(&[FIRST, SECOND]);
    desk.news
        .started(&ADA.parse().expect("a name"), &BTreeSet::from([link(8)]));
    desk.run(8, "workflow_dispatch", "b", None);
    desk.look();
    desk.run(8, "workflow_dispatch", "b", Some(Conclusion::Failure));
    let ((), said) = Warnings::during(|| desk.look());
    assert_eq!([FIRST, SECOND].map(|task| desk.told(task).len()), [0, 0]);
    assert!(
        said.contains("co daemon: a deployment's end belongs to no task"),
        "{said}"
    );
}

/// Break: write into one of two tasks that link the pull request, or into a closed one.
#[test]
fn a_merged_pull_request_s_run_is_told_in_each_open_task_that_links_it() {
    let mut desk = Desk::with_rows(&[]);
    let linked = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    desk.tasks
        .append(SECOND, &session("local_manager"), linked.into(), None)
        .expect("a link");
    desk.run(9, "push", "a", Some(Conclusion::Success));
    desk.look();
    assert_eq!(desk.told(FIRST).len(), 1);
    assert_eq!(desk.told(SECOND).len(), 1);
}

/// An event that names no workflow may be of a followed one. Break: ring for another repository's run, or for each
/// run of a followed repository.
#[test]
fn a_run_of_a_followed_workflow_alone_brings_a_look() {
    let desk = Desk::with_rows(&[]);
    let mut news = desk.duty.news().expect("the news").expect("a bell");
    let run_of = |repo, workflow: &str| GitHubEvent {
        workflow: Some(workflow.to_owned()),
        ..event(Kind::WorkflowRun, repo, "a")
    };
    let followed = desk.duty.rows[0].workflow.clone();
    for ours in [run_of(REPO, &followed), event(Kind::WorkflowRun, REPO, "a")] {
        desk.news.hear(&ours);
        news.wait().expect("a ring");
    }
    desk.news.hear(&run_of(REPO, "check.yml"));
    desk.news.hear(&run_of("acme/other", &followed));
    drop(desk);
    assert!(news.wait().is_err(), "nothing rang");
}

/// Break: ring for no check, or for each one of the repository.
#[test]
fn a_job_of_a_run_that_goes_on_alone_brings_a_look() {
    let mut desk = Desk::with_rows(&[]);
    let mut news = desk.duty.news().expect("the news").expect("a bell");
    desk.run(7, "push", "a", None);
    desk.look();
    desk.news.hear(&event(Kind::CheckRun, REPO, "a"));
    news.wait().expect("a ring");
    desk.news.hear(&event(Kind::CheckRun, REPO, "b"));
    desk.news.hear(&event(Kind::CheckRun, "acme/other", "a"));
    drop(desk);
    assert!(news.wait().is_err(), "nothing rang");
}

/// Break: look each minute as long as a run goes on, or never while a job waits for a machine.
#[test]
fn the_next_look_is_near_only_while_a_step_may_start_unseen() {
    let mut desk = Desk::with_rows(&[]);
    desk.run(7, "push", "a", None);
    desk.look();
    let first = FIRST.parse().expect("a task");
    let going = desk.duty.underway.of_task(&first).remove(0);
    let workflow = format!("{REPO}/deploy.yml push");
    let near = |stands: &[StepStands]| {
        let steps = stands.iter().map(|stands| Step {
            stands: stands.clone(),
            ..going.steps[0].clone()
        });
        let one = Running {
            steps: steps.collect(),
            ..going.clone()
        };
        desk.duty.underway.replace(&workflow, vec![one]);
        desk.duty.every(NOW.parse().expect("a moment")) == Duration::from_secs(60)
    };
    let passed = StepStands::Ended(Conclusion::Success);
    assert!(near(&[]), "no job is listed yet");
    assert!(near(&[passed.clone(), StepStands::Queued]));
    assert!(near(&[StepStands::Goes, StepStands::Queued]));
    assert!(
        near(std::slice::from_ref(&passed)),
        "the next job is not listed yet"
    );
    assert!(!near(&[passed.clone(), StepStands::Goes]));
    assert!(!near(&[passed, StepStands::Waits]));
}

/// Break: show the steps of an earlier attempt, a start for a step that waits, or a run that ended.
#[test]
fn a_run_that_goes_on_shows_the_steps_of_its_latest_attempt_until_it_ends() {
    let mut desk = Desk::with_rows(&[]);
    let second = WorkflowRun {
        attempt: 2,
        ..desk.run(7, "push", "a", None)
    };
    desk.list("push", second.clone());
    let moves = desk.room.moves(Part::Deploys);
    desk.look();
    desk.look();
    assert_eq!(desk.room.moves(Part::Deploys), moves + 1, "it moved once");
    let first = FIRST.parse().expect("a task");
    let running = desk.duty.underway.of_task(&first);
    let steps: Vec<_> = running[0]
        .steps
        .iter()
        .map(|step| {
            (
                step.name.as_str(),
                step.stands.clone(),
                step.started.is_some(),
            )
        })
        .collect();
    assert_eq!(
        steps,
        [
            ("Plan", StepStands::Ended(Conclusion::Success), true),
            ("Apply", StepStands::Waits, false),
        ]
    );
    assert_eq!(
        running[0].waits().map(|step| step.name.as_str()),
        Some("Apply")
    );
    assert_eq!(
        desk.duty.underway.of_task(&SECOND.parse().expect("a task")),
        []
    );
    desk.list(
        "push",
        WorkflowRun {
            conclusion: Some(Conclusion::Success),
            ..second
        },
    );
    desk.look();
    assert_eq!(desk.duty.underway.of_task(&first), []);
    assert_eq!(desk.told(FIRST), [(7, 2, Conclusion::Success)]);
}

/// Break: read them at each look, count one that failed or was tried again, or read fewer than three.
#[test]
fn what_a_run_takes_is_read_once_from_the_newest_that_passed() {
    let mut desk = Desk::with_rows(&[]);
    let past = [
        (1, 1, Conclusion::Success),
        (2, 1, Conclusion::Failure),
        (3, 2, Conclusion::Success),
        (4, 1, Conclusion::Success),
    ];
    let mut listed = vec![desk.run(7, "push", "a", None)];
    listed.extend(past.map(|(id, attempt, how)| WorkflowRun {
        attempt,
        ..desk.run(id, "push", "b", Some(how))
    }));
    desk.lists("push", listed.clone());
    desk.look();
    let first = FIRST.parse().expect("a task");
    assert!(
        desk.duty.underway.of_task(&first)[0].usual.is_empty(),
        "two passed at once"
    );
    listed.push(desk.run(5, "push", "b", Some(Conclusion::Success)));
    desk.lists("push", listed.clone());
    desk.look();
    let usual = desk.duty.underway.of_task(&first)[0].usual.clone();
    assert!(!usual.is_empty());
    listed.push(desk.run(6, "push", "b", Some(Conclusion::Success)));
    desk.lists("push", listed);
    desk.look();
    assert_eq!(desk.duty.underway.of_task(&first)[0].usual, usual);
}

/// Break: read the listed runs alone, and the end of one that waited long is written nowhere.
#[test]
fn a_run_that_left_the_list_is_followed_to_its_end() {
    let mut desk = Desk::with_rows(&[]);
    let going = desk.run(7, "push", "a", None);
    desk.look();
    desk.run(8, "push", "b", Some(Conclusion::Success));
    let read_alone = |desk: &Desk, run: WorkflowRun| {
        let mut runs = desk.github.followed_runs.lock().expect("the runs");
        runs.insert(run.url.clone(), run);
    };
    read_alone(&desk, going.clone());
    desk.look();
    assert_eq!(
        desk.duty
            .underway
            .of_task(&FIRST.parse().expect("a task"))
            .len(),
        1
    );
    read_alone(
        &desk,
        WorkflowRun {
            conclusion: Some(Conclusion::Success),
            ..going
        },
    );
    desk.look();
    desk.look();
    assert_eq!(desk.told(FIRST), [(7, 1, Conclusion::Success)]);
}
