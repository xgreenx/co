//! Tasks in a store: a new task from the build's templates, its events appended under the store lock, each write
//! leaving `status.md` and a PR's thread, and a log read back only under the id its folder spells.

use std::{
    convert::Infallible,
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt,
    sync::Arc,
    time::Duration,
};

use co_core::{
    Assigned,
    Body,
    Build,
    ChangeId,
    ChangeOpened,
    ChangeShown,
    Config,
    Created,
    Decision,
    Event,
    Message,
    Pinned,
    PrLinked,
    PullRequestRef,
    ReposAdded,
    ReposRemoved,
    Sha,
    Verdict,
};
use co_fixtures::{
    assert_alike,
    github::FakeGitHub,
    orders::Orders as _,
    store::GitStore,
    tasks::{
        AT,
        HEAD,
        REPO,
        Stopped,
        TaskFolder,
        URL,
        commit_id,
        numbered,
        pull,
        repositories,
        session,
        step,
        subject,
        verdict_of,
    },
};
use co_github::{
    Carry,
    Known,
    Tips,
};
use co_store::{
    order::{
        Base,
        Change as Ordered,
        OrderError,
        Stamp,
        Subtask,
    },
    steps::{
        StepRow,
        StepsError,
    },
    store::{
        CURRENT,
        StoreError,
        Write,
        Writer,
    },
    task::{
        Carries,
        LoadError,
        NoCarry,
        Step,
        Task,
        TaskFile,
        Tasks,
    },
};
use co_sys::Used;

const OLD: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
/// A repo a task takes on while it runs, lowercase as intake keeps it.
const ADDED: &str = "acme-labs/browser-tests";

/// The file of [`URL`]'s thread.
fn thread_name() -> String {
    format!("{}-9.md", REPO.replace('/', "-"))
}

fn verdict(role: &str, decision: Decision) -> Body {
    verdict_of(role, decision).into()
}

/// A second spelling of a task's folder.
trait Spelt {
    /// A copy of `task`'s folder named `name`, as a disk that tells case apart lists a second spelling.
    fn copy_as(&self, task: &Task, name: &str);
}

impl Spelt for TaskFolder {
    fn copy_as(&self, task: &Task, name: &str) {
        let copy = self.root().join(name);
        fs::create_dir(&copy).expect("the copy's folder");
        for entry in fs::read_dir(self.root().join(&task.id))
            .expect("the folder")
            .flatten()
        {
            fs::copy(entry.path(), copy.join(entry.file_name())).expect("a copy");
        }
    }
}

#[test]
fn a_new_task_gets_the_next_id_and_the_templates() {
    let folder = TaskFolder::open();
    let manager = session("local_m");
    let first = folder.create("One", &manager);
    let second = folder.create("Two", &manager);
    assert_eq!(
        (first.id.as_str(), second.id.as_str()),
        ("T-0001", "T-0002")
    );
    let mut files: Vec<String> = fs::read_dir(folder.root().join("T-0001"))
        .expect("the task's folder")
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    let expected = [
        "discovery.md",
        "events.jsonl",
        "intake.md",
        "plan.md",
        "questions.md",
        "status.md",
    ];
    assert_eq!(files, expected);
    assert!(
        folder
            .file("T-0001", "intake.md")
            .contains("# T-0001 One: intake")
    );
}

/// A folder at the highest number leaves no next one: the new task is refused, never numbered zero.
#[test]
fn past_the_last_number_no_task_is_opened() {
    let folder = TaskFolder::open();
    let manager = session("local_m");
    let first = folder.create("One", &manager);
    folder.copy_as(&first, &format!("T-{}", u64::MAX));
    let mut writer = Writer {
        session: &manager,
        routing: folder.routing(),
        carry: &mut NoCarry,
    };
    let refused = folder.store().write(|write| {
        write.create(
            Created {
                title: "Two".into(),
                repos: vec![REPO.into()],
                differs: None,
            },
            "",
            writer.again(),
            &Build::compiled(),
        )
    });
    assert!(
        matches!(refused, Err(LoadError::Store(StoreError::NoNumber { .. }))),
        "{refused:?}"
    );
    assert!(!folder.root().join("T-0000").exists());
}

/// A store whose folder cannot be listed is no empty store: a new task is refused and the listing fails, so no task
/// takes the number of one already on disk.
#[test]
fn a_store_that_cannot_be_listed_opens_no_task_over_one_on_disk() {
    let folder = TaskFolder::open();
    let manager = session("local_m");
    folder.create("One", &manager);
    let log = folder.file("T-0001", CURRENT);
    fs::set_permissions(folder.root(), Permissions::from_mode(0o300)).expect("unlisted");
    let mut writer = Writer {
        session: &manager,
        routing: folder.routing(),
        carry: &mut NoCarry,
    };
    let opened = folder
        .store()
        .write(|write| {
            write.create(
                Created {
                    title: "Two".into(),
                    repos: vec![REPO.into()],
                    differs: None,
                },
                "",
                writer.again(),
                &Build::compiled(),
            )
        })
        .map(|task| task.id);
    let listed = folder.store().tasks().map(|listing| listing.tasks.len());
    fs::set_permissions(folder.root(), Permissions::from_mode(0o755))
        .expect("listed again");
    assert!(
        matches!(opened, Err(LoadError::Store(StoreError::Io { .. }))),
        "{opened:?}"
    );
    assert!(matches!(listed, Err(StoreError::Io { .. })), "{listed:?}");
    assert_eq!(folder.file("T-0001", CURRENT), log);
}

#[test]
fn its_creator_manages_it_at_intake() {
    let folder = TaskFolder::open();
    let manager = session("local_m");
    let task = folder.create("One", &manager);
    assert_eq!(task.role_of(&manager), Some("manager"));
    assert_eq!(task.step(), Step::Intake);
    assert_alike!(folder.store().load("T-0001").expect("the task"), task);
}

/// A template's `$id`, `$title` and `$repos` are filled in, `$$` is a `$`, and a name with no value stays as written.
#[test]
fn a_template_takes_its_values_and_keeps_other_dollars() {
    let folder = TaskFolder::open();
    let build = folder.suite().root().join("build");
    fs::create_dir_all(build.join("templates/task")).expect("the templates' folder");
    fs::write(
        build.join("templates/task/plan.md"),
        "$id ${title}: $repos, $$5 ${id}x $nothing ${ open $ $id2 ${} $_id",
    )
    .expect("a template");
    let mut writer = Writer {
        session: &session("local_m"),
        routing: folder.routing(),
        carry: &mut NoCarry,
    };
    let repos = [REPO.to_owned(), "ada/other".to_owned()];
    folder
        .store()
        .write(|write| {
            write.create(
                Created {
                    title: "A $title".into(),
                    repos: repos.to_vec(),
                    differs: None,
                },
                "",
                writer.again(),
                &Build::at(build.clone()),
            )
        })
        .expect("a new task");
    let plan = folder.file("T-0001", "plan.md");
    assert_eq!(
        plan,
        format!(
            "T-0001 A $title: {REPO}, ada/other, $5 T-0001x $nothing ${{ open $ $id2 ${{}} $_id"
        )
    );
}

/// An intake template with no place for the goal opens no task, which would lose its goal. Break: drop the check.
#[test]
fn an_intake_with_no_place_for_the_goal_opens_no_task() {
    let folder = TaskFolder::open();
    let build = folder.suite().root().join("build");
    fs::create_dir_all(build.join("templates/task")).expect("the templates' folder");
    fs::write(build.join("templates/task/intake.md"), "# $id: $title\n")
        .expect("a template");
    let mut writer = Writer {
        session: &session("local_m"),
        routing: folder.routing(),
        carry: &mut NoCarry,
    };
    let created = folder.store().write(|write| {
        write.create(
            Created {
                title: "Postcards".into(),
                repos: vec![REPO.to_owned()],
                differs: None,
            },
            "Postcards for the shop.",
            writer.again(),
            &Build::at(build.clone()),
        )
    });
    let error = created.expect_err("no task");
    assert!(matches!(error, LoadError::Goalless { .. }), "{error:?}");
    assert!(
        folder.store().load("T-0001").is_err(),
        "no task was written"
    );
}

#[test]
fn an_empty_log_names_its_file() {
    let folder = TaskFolder::open();
    let task = folder.create("One", &session("local_m"));
    fs::write(folder.root().join(&task.id).join(CURRENT), "").expect("an emptied log");
    let error = folder.store().load(&task.id).expect_err("no task");
    assert!(matches!(error, LoadError::Fold { .. }), "{error:?}");
    assert!(
        error
            .to_string()
            .ends_with("T-0001/events.jsonl: the first event must be `created`"),
        "{error}"
    );
}

#[test]
fn a_line_that_reads_as_no_event_names_its_file_and_number() {
    let folder = TaskFolder::open();
    let task = folder.create("One", &session("local_m"));
    let log = folder.root().join(&task.id).join(CURRENT);
    let text = fs::read_to_string(&log).expect("the log");
    fs::write(
        &log,
        format!("{text}{{\"v\":2,\"at\":\"x\",\"kind\":\"pr\",\"session\":\"s\",\"url\":\"u\"}}\n"),
    )
    .expect("a line of another version");
    match folder.store().load(&task.id) {
        Err(LoadError::Line { line, path, .. }) => {
            assert_eq!((line, path.as_str()), (2, "T-0001/events.jsonl"))
        }
        other => panic!("{other:?}"),
    }
}

/// A case-blind disk, the Mac's, opens a lowercase id as the task's folder, so a command read the task under a spelling it
/// never had. A folder of that spelling stands in for such a disk where the disk tells case apart. Breaks: drop the
/// id check in `Tasks::events`, and the lowercase id loads; let `Task::is_id` take any digit, and an id in Arabic digits loads.
#[test]
fn a_task_id_spelt_unlike_its_folder_is_refused() {
    let folder = TaskFolder::open();
    let task = folder.create("One", &session("local_m"));
    let lower = folder.root().join(task.id.to_lowercase());
    if !lower.exists() {
        folder.copy_as(&task, &task.id.to_lowercase());
    }
    let digits = "T-\u{660}\u{660}\u{660}\u{661}";
    folder.copy_as(&task, digits);
    assert_eq!(folder.store().load(&task.id).expect("the task").id, task.id);
    for spelling in [task.id.to_lowercase().as_str(), digits] {
        let error = folder.store().load(spelling).expect_err("no task");
        assert!(matches!(error, LoadError::NoTask { .. }), "{error:?}");
        assert!(
            error
                .to_string()
                .starts_with(&format!("no task {spelling} in ")),
            "{error}"
        );
    }
}

/// Break: stage the log line by the id as given, and a caller going on past the refusal inside its write lands
/// a lowercase id's event in the task's log.
#[test]
fn an_event_under_a_task_id_spelt_unlike_its_folder_is_refused_before_it_is_staged() {
    let folder = TaskFolder::open();
    let manager = session("local_m");
    let task = folder.create("One", &manager);
    let lower = folder.root().join(task.id.to_lowercase());
    if !lower.exists() {
        folder.copy_as(&task, &task.id.to_lowercase());
    }
    let before = fs::read_to_string(lower.join(CURRENT)).expect("the log");
    let routing = &folder.routing();
    folder
        .store()
        .write(|write| {
            let writer = Writer {
                session: &manager,
                routing,
                carry: &mut NoCarry,
            };
            let pinned = Pinned {
                commit: commit_id(&"a".repeat(40)),
            };
            let refused =
                write.append(&task.id.to_lowercase(), pinned.into(), writer, None);
            assert!(
                matches!(refused, Err(LoadError::NoTask { .. })),
                "{refused:?}"
            );
            Ok::<_, StoreError>(())
        })
        .expect("a write that goes on past the refusal");
    assert_eq!(
        fs::read_to_string(lower.join(CURRENT)).expect("the log"),
        before
    );
}

#[test]
fn ids_go_past_four_digits() {
    let folder = TaskFolder::open();
    fs::create_dir_all(folder.root().join("T-9999")).expect("a folder with no log");
    let manager = session("local_m");
    assert_eq!(folder.create("A", &manager).id, "T-10000");
    assert_eq!(folder.create("B", &manager).id, "T-10001");
    let listing = folder.store().tasks().expect("the tasks");
    let ids: Vec<&str> = listing.tasks.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["T-10000", "T-10001"]);
}

#[test]
fn a_log_that_does_not_load_is_listed_broken_beside_the_rest() {
    let folder = TaskFolder::open();
    let manager = session("local_m");
    folder.create("A", &manager);
    folder.create("B", &manager);
    fs::write(folder.root().join("T-0001").join(CURRENT), "").expect("an emptied log");
    let staff = folder.root().join("staff");
    fs::create_dir(&staff).expect("the roster's folder");
    fs::write(staff.join(CURRENT), "{}\n").expect("a log beside the tasks");
    let listing = folder.store().tasks().expect("the tasks");
    let ids: Vec<&str> = listing.tasks.iter().map(|t| t.id.as_str()).collect();
    assert_eq!(ids, ["T-0002"]);
    let broken: Vec<&str> = listing.broken.keys().map(String::as_str).collect();
    assert_eq!(broken, ["T-0001"]);
}

#[test]
fn a_note_keeps_a_line_break_of_unicode() {
    let folder = TaskFolder::open();
    let manager = session("local_m");
    for mark in ['\u{2028}', '\u{2029}', '\u{85}'] {
        let task = folder.create("One", &manager);
        let note = format!("a{mark}b");
        folder
            .append(&task.id, &manager, step(Step::Triage, &note), None)
            .expect("a step");
        let loaded = folder.store().load(&task.id).expect("the task");
        assert_eq!(
            loaded.steps.last().map(|s| s.note.as_str()),
            Some(note.as_str()),
            "{mark:?}"
        );
    }
}

/// Each write leaves `status.md` as the task now reads, and the event records the store's clock.
#[test]
fn each_write_leaves_the_status_the_task_reads() {
    let folder = TaskFolder::open();
    let manager = session("local_m");
    let task = folder.create("One", &manager);
    assert_eq!(
        folder.file(&task.id, TaskFile::Status.name()),
        task.status(folder.routing(), &mut NoCarry)
    );
    let task = folder
        .append(&task.id, &manager, step(Step::Triage, "a | b"), None)
        .expect("a step");
    let status = folder.file(&task.id, TaskFile::Status.name());
    assert_eq!(status, task.status(folder.routing(), &mut NoCarry));
    assert!(
        status.contains(&format!("| {AT} | triage | local_m | a \\| b |")),
        "{status}"
    );
    let last =
        fs::read_to_string(folder.root().join(&task.id).join(CURRENT)).expect("the log");
    let event = Event::from_json(last.lines().last().expect("a line"))
        .expect("an event")
        .expect("a known kind");
    assert_eq!(event.at.to_string(), AT);
}

/// Breaks: note the repository of a link alone, or of a verdict alone.
#[test]
fn a_task_knows_the_repositories_of_what_it_links_and_judges() {
    let folder = TaskFolder::open();
    let developer = session("local_dev");
    let task = folder.create("One", &session("local_m"));
    let link = PrLinked {
        url: pull("https://github.com/acme-labs/browser-tests/pull/3").into(),
        author: String::new(),
    };
    for body in [link.into(), verdict("developer", Decision::Approve)] {
        folder
            .append(&task.id, &developer, body, None)
            .expect("an event");
    }
    let read = folder.store().load(&task.id).expect("the task");
    let repos: Vec<String> = read.pr_repos.iter().map(ToString::to_string).collect();
    assert_eq!(repos, [ADDED, REPO]);
}

/// A message or a verdict on a PR the task links appends its entry to the PR's thread; the first opens it with the
/// PR's title line; a verdict on a subject the task does not link writes no thread. Breaks: leave the checks out of
/// `Task::heading`; write one as it is given, and its second line opens an entry of its own.
#[test]
fn a_verdict_on_a_linked_pr_appends_its_thread() {
    let folder = TaskFolder::open();
    let (manager, developer) = (session("local_m"), session("local_dev"));
    let task = folder.create("One", &manager);
    let thread = folder
        .root()
        .join(&task.id)
        .join("threads")
        .join(thread_name());
    folder
        .append(
            &task.id,
            &developer,
            verdict("developer", Decision::Approve),
            Some("early"),
        )
        .expect("a verdict before the link");
    assert!(!thread.exists());
    let link = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    folder
        .append(&task.id, &developer, link.into(), None)
        .expect("a link");
    let text = Some("  Self-review: clean.\n\n");
    folder
        .append(
            &task.id,
            &developer,
            verdict("developer", Decision::Approve),
            text,
        )
        .expect("a self-review");
    let checked = Verdict {
        checks: vec!["not-critical".to_owned(), "build\n## forged".to_owned()],
        ..verdict_of("security-auditor", Decision::Approve)
    };
    folder
        .append(&task.id, &developer, checked.into(), None)
        .expect("a verdict with checks");
    let message = Message {
        subject: subject(URL).into(),
        sha: commit_id(HEAD),
        role: "team-lead".into(),
        required: Default::default(),
        name: "lead-1".into(),
    };
    folder
        .append(&task.id, &manager, message.into(), None)
        .expect("a message");
    let expected = format!(
        "# {URL}\n\n## {AT} · developer (local_dev) at aaaaaaa · approve\n\nSelf-review: clean.\n\n## {AT} · \
         security-auditor (local_dev) at aaaaaaa · approve, checks not-critical, build ## forged\n\n## {AT} · \
         team-lead (lead-1) at aaaaaaa\n"
    );
    assert_eq!(fs::read_to_string(&thread).expect("the thread"), expected);
}

/// A refusal from the decision writes nothing: no event, no status.
#[test]
fn a_refused_decision_writes_nothing() {
    let folder = TaskFolder::open();
    let manager = session("local_m");
    let task = folder.create("One", &manager);
    let (log, status) = (
        folder.file(&task.id, CURRENT),
        folder.file(&task.id, TaskFile::Status.name()),
    );
    let writer = Writer {
        session: &manager,
        routing: folder.routing(),
        carry: &mut NoCarry,
    };
    let refused = folder.store().append(
        &task.id,
        |task| {
            Err::<Body, _>(LoadError::NoTask {
                task: task.id.clone(),
                place: "refused".into(),
            })
        },
        writer,
        None,
    );
    assert!(refused.is_err());
    assert_eq!(
        (
            folder.file(&task.id, CURRENT),
            folder.file(&task.id, TaskFile::Status.name())
        ),
        (log, status)
    );
}

/// `advance` writes each event its decision takes from the task as it stands, until it takes none; a second writer
/// that decided the same finds it written and writes nothing.
#[test]
fn advance_writes_until_the_decision_takes_none() {
    let folder = TaskFolder::open();
    let manager = session("local_m");
    let task = folder.create("One", &manager);
    let next = |task: &Task| match task.step() {
        Step::Intake => Some(step(Step::Triage, "")),
        Step::Triage => Some(step(Step::Execution, "")),
        _ => None,
    };
    let advance = || {
        let writer = Writer {
            session: &manager,
            routing: folder.routing(),
            carry: &mut NoCarry,
        };
        folder
            .store()
            .advance(&task.id, |_, task| Ok::<_, LoadError>(next(task)), writer)
            .expect("an advance")
    };
    let task = advance();
    let steps: Vec<Step> = task.steps.iter().map(|s| s.step).collect();
    assert_eq!(steps, [Step::Intake, Step::Triage, Step::Execution]);
    let log = folder.file(&task.id, CURRENT);
    assert_alike!(advance(), task);
    assert_eq!(folder.file(&task.id, CURRENT), log);
}

/// `advance` decides from the task's other files as the write has them, here `plan.md`; a refusal after an event it
/// took writes neither, and once the file allows it the same advance writes both steps.
///
/// Break: end the advance at a refusal instead of returning it, and the refused advance lands `Triage`.
#[test]
fn advance_decides_from_the_writes_files_and_its_refusal_writes_nothing() {
    let folder = TaskFolder::open();
    let manager = session("local_m");
    let task = folder.create("One", &manager);
    let plan = folder.root().join(&task.id).join("plan.md");
    fs::write(&plan, "| a row | open |\n").expect("a plan with an open row");
    let decide = |write: &Write<'_>, task: &Task| match task.step() {
        Step::Intake => Ok(Some(step(Step::Triage, ""))),
        Step::Triage if write.text(&task.id, TaskFile::Plan)?.contains("open") => {
            Err(LoadError::NoTask {
                task: task.id.clone(),
                place: "a plan with an open row".into(),
            })
        }
        Step::Triage => Ok(Some(step(Step::Execution, ""))),
        _ => Ok(None),
    };
    let advance = || {
        let writer = Writer {
            session: &manager,
            routing: folder.routing(),
            carry: &mut NoCarry,
        };
        folder.store().advance(&task.id, decide, writer)
    };
    let (log, status) = (
        folder.file(&task.id, CURRENT),
        folder.file(&task.id, TaskFile::Status.name()),
    );
    let refused = advance();
    assert!(
        matches!(refused, Err(LoadError::NoTask { .. })),
        "{refused:?}"
    );
    assert_eq!(
        (
            folder.file(&task.id, CURRENT),
            folder.file(&task.id, TaskFile::Status.name())
        ),
        (log, status)
    );
    fs::write(&plan, "| a row | done |\n").expect("a plan with no open row");
    let steps: Vec<Step> = advance()
        .expect("an advance")
        .steps
        .iter()
        .map(|s| s.step)
        .collect();
    assert_eq!(steps, [Step::Intake, Step::Triage, Step::Execution]);
}

/// A command that advances its task inside its own write lands what it wrote and the steps it decided in one commit.
///
/// Break: append the steps to a write of their own, and they never land.
#[test]
fn an_advance_inside_a_write_lands_in_its_commit() {
    let fixture = GitStore::open();
    let store = fixture.store().with_clock(Stopped);
    let config = Config::load(&Build::compiled()).expect("the build's config");
    let manager = session("local_m");
    let mut writer = Writer {
        session: &manager,
        routing: &config.routing,
        carry: &mut NoCarry,
    };
    let task = store
        .write(|write| {
            write.create(
                Created {
                    title: "One".into(),
                    repos: vec![REPO.into()],
                    differs: None,
                },
                "",
                writer.again(),
                &Build::compiled(),
            )
        })
        .expect("a new task");
    let mut writer = Writer {
        session: &manager,
        routing: &config.routing,
        carry: &mut NoCarry,
    };
    let triage = |_: &Write<'_>, task: &Task| {
        Ok::<_, LoadError>((task.step() == Step::Intake).then(|| step(Step::Triage, "")))
    };
    let advanced = store
        .write(|write| {
            write.replace(
                &task.id,
                TaskFile::Plan,
                |_| Ok::<_, LoadError>("a plan\n".to_owned()),
                "plan.md",
            )?;
            write.advance(&task.id, triage, writer.again())
        })
        .expect("one write");
    assert_eq!(advanced.step(), Step::Triage);
    assert_eq!(
        fixture.subjects(),
        ["T-0001: created", "T-0001: plan.md; T-0001: step"]
    );
}

/// A carry that answers that nothing carries, and keeps the PR each question named.
#[derive(Default)]
struct Asked(Vec<PullRequestRef>);

impl Carries for Asked {
    type Error = Infallible;

    fn heads(
        &mut self,
        url: &PullRequestRef,
        _sha: &Sha,
    ) -> Result<Vec<Sha>, Infallible> {
        self.0.push(url.to_owned());
        Ok(Vec::new())
    }

    fn kept(
        &mut self,
        url: &PullRequestRef,
        _sha: &Sha,
        _verdict: &Verdict,
    ) -> Result<bool, Infallible> {
        self.0.push(url.to_owned());
        Ok(false)
    }

    fn on_base(
        &mut self,
        _url: &PullRequestRef,
        _verdict: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn reads_on(
        &mut self,
        _url: &PullRequestRef,
        _before: &Verdict,
        _after: &Verdict,
    ) -> Result<bool, Infallible> {
        Ok(true)
    }

    fn hold(&mut self, _held: bool) {}

    fn expect(&mut self, _: &[&PullRequestRef]) {}

    fn told(&mut self, _: &PullRequestRef, _: &Tips, _: Duration) {}
}

/// A write re-renders `status.md` with the writer's carry for the PR its verdict judges and none for the task's other
/// open PRs, so it asks GitHub about one PR however many are open; an event that judges no PR asks about none.
///
/// Break: render with the writer's carry for every PR, and the verdict's write asks about PRs 10 and 11 too.
#[test]
fn a_write_asks_the_carry_only_about_the_pr_it_judges() {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let developer = session("local_developer");
    for url in [
        format!("https://github.com/{REPO}/pull/10"),
        format!("https://github.com/{REPO}/pull/11"),
    ] {
        let link = PrLinked {
            url: pull(&url).into(),
            author: String::new(),
        };
        folder
            .append(&task.id, &developer, link.into(), None)
            .expect("a link");
        let review = Verdict {
            subject: subject(&url).into(),
            ..verdict_of("developer", Decision::Approve)
        };
        folder
            .append(&task.id, &developer, review.into(), None)
            .expect("a self-review");
    }
    let write = |body: Body| {
        let mut asked = Asked::default();
        let writer = Writer {
            session: &developer,
            routing: folder.routing(),
            carry: &mut asked,
        };
        folder
            .store()
            .append(&task.id, |_| Ok::<_, LoadError>(body.clone()), writer, None)
            .expect("a write");
        asked.0
    };
    let asked = write(verdict("developer", Decision::Approve));
    assert!(
        !asked.is_empty() && asked.iter().all(|pr| *pr == pull(URL)),
        "{asked:?}"
    );
    let pinned = Pinned {
        commit: commit_id(&"a".repeat(40)),
    };
    assert_eq!(write(pinned.into()), []);
}

/// A verdict is written though GitHub does not tell what its PR's head carries, and `status.md` says that whom the PR
/// waits on is not known. Break: fail the write with the read, or name the turn as if nothing were carried.
#[test]
fn a_verdict_lands_with_its_turn_unknown_where_the_carry_fails() {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let mut github = FakeGitHub::new();
    github.parents_fail = true;
    let known = Known::new(folder.suite().root().join("known"));
    let mut carry = Carry::new(&github, known, Carry::monotonic());
    let writer = Writer {
        session: &session("local_developer"),
        routing: folder.routing(),
        carry: &mut carry,
    };
    let body = verdict("developer", Decision::Approve);
    let task = folder
        .store()
        .append(&task.id, |_| Ok::<_, LoadError>(body.clone()), writer, None)
        .expect("a write");
    let landed = task.verdicts().next_back().expect("the verdict");
    assert_eq!(landed.session, "local_developer");
    let status = folder.file(&task.id, TaskFile::Status.name());
    assert!(
        status.contains("not known, as GitHub did not tell which earlier verdicts count"),
        "{status}"
    );
}

/// On the branch, a new task and its creation land in one commit named for the task and the kind.
#[test]
fn a_task_lands_in_one_commit_on_the_branch() {
    let fixture = GitStore::open();
    let store = fixture.store().with_clock(Stopped);
    let config = Config::load(&Build::compiled()).expect("the build's config");
    let manager = session("local_m");
    let mut writer = Writer {
        session: &manager,
        routing: &config.routing,
        carry: &mut NoCarry,
    };
    let task = store
        .write(|write| {
            write.create(
                Created {
                    title: "One".into(),
                    repos: vec![REPO.into()],
                    differs: None,
                },
                "",
                writer.again(),
                &Build::compiled(),
            )
        })
        .expect("a new task");
    let writer = Writer {
        session: &manager,
        routing: &config.routing,
        carry: &mut NoCarry,
    };
    store
        .append(
            &task.id,
            |_| Ok::<_, LoadError>(step(Step::Triage, "")),
            writer,
            None,
        )
        .expect("a step");
    assert_eq!(fixture.subjects(), ["T-0001: created", "T-0001: step"]);
    assert_eq!(fixture.status(), "");
    assert_eq!(
        fixture.committed("T-0001/status.md"),
        store
            .load(&task.id)
            .expect("the task")
            .status(&config.routing, &mut NoCarry)
    );
}

#[test]
fn the_status_escapes_table_cells() {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let changes = Verdict {
        note: "a | b\nc".into(),
        ..verdict_of("developer", Decision::Changes)
    };
    folder
        .append(&task.id, &session("local_developer"), changes.into(), None)
        .expect("a write");
    assert!(
        folder
            .file(&task.id, TaskFile::Status.name())
            .contains("| a \\| b c |")
    );
}

/// Break: write the members' names past `Cell`, and the bar splits the row.
#[test]
fn a_members_name_with_a_bar_stays_in_its_cell() {
    let folder = TaskFolder::open();
    let manager = session("local_m");
    let task = folder.create("One", &manager);
    let assigned = Assigned {
        role: "developer".into(),
        member: "local_d".into(),
        name: "dev | 1".into(),
        repo: None,
        reviews: String::new(),
    };
    folder
        .append(&task.id, &manager, assigned.into(), None)
        .expect("an assignment");
    let status = folder.file(&task.id, TaskFile::Status.name());
    assert!(
        status.contains("| developer | local_d | dev \\| 1 |  |"),
        "{status}"
    );
}

/// Breaks: write a verdict as it was given, and one change has two threads; look a thread or a holder up by the name that was
/// asked for alone; or rename the link of a request that shows no numbered change; or hold a change only once
/// it is judged.
#[test]
fn a_change_keeps_its_history_under_its_number_once_a_link_shows_it() {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let author = session("local_d");
    let number: ChangeId = "C-0001".parse().expect("a number");
    let opened = ChangeOpened {
        change: number,
        repo: REPO.parse().expect("a repository"),
        branch: "brakes".into(),
        base: commit_id(OLD),
        head: commit_id(HEAD),
    };
    let link = "https://github.com/acme/site/pull/77";
    let shown = ChangeShown {
        change: number,
        url: pull(link),
    };
    for body in [opened.into(), shown.into()] {
        folder
            .append(&task.id, &author, body, None)
            .expect("a write");
    }
    let unjudged = folder.store().load(&task.id).expect("a task");
    for on in ["C-0001", link] {
        assert!(unjudged.holds(&subject(on)), "{on}");
    }
    let given = |on: &str| Verdict {
        subject: subject(on).into(),
        ..verdict_of("developer", Decision::Approve)
    };
    for on in ["C-0001", link, URL] {
        folder
            .append(&task.id, &author, given(on).into(), Some("read whole"))
            .expect("a write");
    }
    let task = folder.store().load(&task.id).expect("a task");
    let judged: Vec<String> = task
        .verdicts()
        .map(|given| given.body.subject.of(&task).first().to_string())
        .collect();
    assert_eq!(judged, ["route", "C-0001", "C-0001", URL]);
    for on in ["C-0001", link] {
        assert_eq!(task.thread(&subject(on)).len(), 2, "{on}");
        assert!(task.holds(&subject(on)), "{on}");
    }
    assert!(!task.holds(&subject("C-0002")));
    let thread = folder.file(&task.id, "threads/C-0001.md");
    assert_eq!(thread.matches("read whole").count(), 2, "{thread}");
}

#[test]
fn the_status_links_the_thread_and_says_whose_turn() {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let message = Message {
        subject: subject(URL).into(),
        sha: commit_id(HEAD),
        role: "security-auditor".into(),
        required: Default::default(),
        name: String::new(),
    };
    let auditor = session("local_security-auditor");
    folder
        .append(&task.id, &auditor, message.into(), Some("a finding"))
        .expect("a write");
    let status = folder.file(&task.id, TaskFile::Status.name());
    assert!(status.contains(&format!(
        "- **Thread**: [threads/{0}](threads/{0})",
        thread_name()
    )));
    assert!(status.contains("- **Waiting on**: author since"));
}

/// A change with a number stands once in the status: its author, whose turn it is and its verdicts, whichever name each was
/// given by. Breaks: look for the turn of what was linked alone; or for the verdicts by the name that they were given.
#[test]
fn the_status_shows_a_numbered_change_with_its_turn_and_verdicts() {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let link = "https://github.com/acme/site/pull/77";
    let author = session("local_developer");
    for body in numbered(link) {
        folder
            .append(&task.id, &author, body, None)
            .expect("a write");
    }
    let title = "### C-0001 (author dry-developer)";
    let status = || folder.file(&task.id, TaskFile::Status.name());
    let unread = status();
    let (_, unread) = unread.split_once(title).expect("the change");
    assert!(
        unread.contains("- **Waiting on**: author since"),
        "{unread}"
    );

    let approve = Verdict {
        subject: subject(link).into(),
        ..verdict_of("developer", Decision::Approve)
    };
    folder
        .append(&task.id, &author, approve.into(), None)
        .expect("a write");
    let status = status();
    let (_, read) = status.split_once(title).expect("the change");
    assert!(read.contains("| developer | approve |"), "{status}");
    assert!(!status.contains(&format!("### {link}")), "{status}");
}

#[test]
fn the_status_shows_the_route_the_members_and_the_verdicts() {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let approve = verdict("developer", Decision::Approve);
    folder
        .append(&task.id, &session("local_developer"), approve, None)
        .expect("a write");
    let status = folder.file(&task.id, TaskFile::Status.name());
    let shown = [
        "- **Step**: execution",
        "direct, agreement from security-auditor",
        "| developer | local_peer | dry-peer |",
        &format!("### {URL} (author dry-developer)"),
        "| developer | approve |",
    ];
    for text in shown {
        assert!(status.contains(text), "{text}");
    }
}

#[test]
fn the_first_pin_counts_for_the_tasks_life_and_its_status_names_it() {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let manager = session("local_manager");
    for commit in [HEAD, OLD] {
        let pinned = Pinned {
            commit: commit_id(commit),
        };
        folder
            .append(&task.id, &manager, pinned.into(), None)
            .expect("a write");
    }
    assert_eq!(
        folder
            .store()
            .load(&task.id)
            .expect("the task")
            .pin
            .as_ref()
            .map(Sha::as_str),
        Some(HEAD)
    );
    assert!(
        folder
            .file(&task.id, TaskFile::Status.name())
            .contains(&format!("- **Pin**: company `{HEAD}`"))
    );
}

/// Break: drop the `ReposRemoved` arm of the fold, and the repo stays on the task.
#[test]
fn a_repo_added_to_a_running_task_reaches_its_status_and_leaves_it_when_removed() {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    assert_eq!(task.repos, repositories(&[REPO]));
    let manager = session("local_manager");
    let added = ReposAdded {
        repos: vec![ADDED.into()],
    };
    let task = folder
        .append(&task.id, &manager, added.into(), None)
        .expect("a write");
    assert_eq!(task.repos, repositories(&[REPO, ADDED]));
    assert!(
        folder
            .file(&task.id, TaskFile::Status.name())
            .contains(&format!("- **Repos**: {REPO}, {ADDED}"))
    );
    let removed = ReposRemoved {
        repos: vec![ADDED.into()],
    };
    let task = folder
        .append(&task.id, &manager, removed.into(), None)
        .expect("a write");
    assert_eq!(task.repos, repositories(&[REPO]));
}

/// Breaks: give the task up for a name that is no repository; keep the name; or let whoever is bound to such a one work in
/// every repository.
#[test]
fn a_name_that_is_no_repository_costs_the_log_nothing_else() {
    let folder = TaskFolder::open();
    let task = folder.staffed();
    let manager = session("local_manager");
    let added = ReposAdded {
        repos: vec!["no repository".into(), "Acme/Tools".into()],
    };
    folder
        .append(&task.id, &manager, added.into(), None)
        .expect("a write");
    let owner = Assigned {
        role: "code-owner".to_owned(),
        member: "local_owner".to_owned(),
        name: "own-1".to_owned(),
        repo: Some("no repository".to_owned()),
        reviews: String::new(),
    };
    let task = folder
        .append(&task.id, &manager, owner.into(), None)
        .expect("a write");
    assert_eq!(task.repos, repositories(&[REPO, "acme/tools"]));
    assert_eq!(task.repos_of(&session("local_owner")), []);
}

#[test]
fn two_tasks_one_write_creates_take_the_next_ids_in_turn() {
    let folder = TaskFolder::open();
    let manager = session("local_m");
    let ids = folder.store().write(|write| {
        let mut created = Vec::new();
        for title in ["One", "Two"] {
            let writer = Writer {
                session: &manager,
                routing: folder.routing(),
                carry: &mut NoCarry,
            };
            created.push(
                write
                    .create(
                        Created {
                            title: title.to_owned(),
                            repos: vec![REPO.into()],
                            differs: None,
                        },
                        "",
                        writer,
                        folder.build(),
                    )?
                    .id,
            );
        }
        Ok::<_, LoadError>(created)
    });
    assert_eq!(ids.expect("two new tasks"), ["T-0001", "T-0002"]);
}

/// A file is listed only as its folder spells it and through no link: a disk that ignores case opens other
/// spellings, and a linked folder opens files no git tree holds. A folder that does not list is an error. Break: answer
/// that the store holds no such file.
#[test]
fn the_store_lists_a_file_only_as_its_folder_spells_it_and_through_no_link() {
    let folder = TaskFolder::open();
    let task = folder.create("Listed", &session("local_m"));
    fs::write(folder.root().join(&task.id).join("intake.md"), "asked")
        .expect("the intake");
    let elsewhere = folder.suite().root().join("elsewhere");
    fs::create_dir(&elsewhere).expect("a folder outside the tasks");
    fs::write(elsewhere.join("intake.md"), "theirs").expect("their file");
    std::os::unix::fs::symlink(&elsewhere, folder.root().join("T-0009"))
        .expect("a linked task folder");
    let listed = |path: &str| folder.store().listed(path).expect("a listing");
    assert!(listed(&format!("{}/intake.md", task.id)));
    assert!(
        !listed(&format!("{}/Intake.md", task.id)),
        "another spelling"
    );
    assert!(
        !listed(&format!("./{}/intake.md", task.id)),
        "a path through `.`"
    );
    assert!(
        !listed("T-0009/intake.md"),
        "a file through a linked folder"
    );
    assert!(
        !listed(&format!("{}/threat-model.md", task.id)),
        "a missing file"
    );
    assert!(
        !listed(&format!("{}/intake.md/x", task.id)),
        "a path behind a file"
    );
    let shut = folder.root().join(&task.id);
    fs::set_permissions(&shut, Permissions::from_mode(0o000))
        .expect("a folder nobody lists");
    let unread = folder.store().listed(&format!("{}/intake.md", task.id));
    fs::set_permissions(&shut, Permissions::from_mode(0o755)).expect("its mode put back");
    assert!(
        matches!(&unread, Err(StoreError::Io { path, .. }) if *path == shut),
        "{unread:?}"
    );
}

/// A write lists a file the store holds as the store does: a spelling the folder does not list, or a path through a
/// linked folder, is no file of the tasks, though the disk opens it.
#[test]
fn a_write_lists_a_file_only_as_its_folder_spells_it_and_through_no_link() {
    let folder = TaskFolder::open();
    let task = folder.create("Listed", &session("local_m"));
    fs::write(folder.root().join(&task.id).join("intake.md"), "asked")
        .expect("the intake");
    let elsewhere = folder.suite().root().join("elsewhere");
    fs::create_dir(&elsewhere).expect("a folder outside the tasks");
    fs::write(elsewhere.join("intake.md"), "theirs").expect("their file");
    std::os::unix::fs::symlink(&elsewhere, folder.root().join("T-0009"))
        .expect("a linked task folder");
    let seen = folder.store().write(|write| {
        Ok::<_, StoreError>([
            write.listed(&format!("{}/intake.md", task.id))?,
            write.listed(&format!("{}/Intake.md", task.id))?,
            write.listed("T-0009/intake.md")?,
        ])
    });
    assert_eq!(seen.expect("the write"), [true, false, false]);
}

#[test]
fn a_hand_written_file_reads_as_text_lossily_and_empty_when_missing() {
    let folder = TaskFolder::open();
    let task = folder.create("Text", &session("local_m"));
    fs::write(
        folder.root().join(&task.id).join("intake.md"),
        b"asked \xff",
    )
    .expect("the intake");
    let text = |file: TaskFile| folder.store().text(&task.id, file).expect("a read");
    assert_eq!(
        (text(TaskFile::Intake), text(TaskFile::ThreatModel)),
        ("asked \u{fffd}".to_owned(), String::new())
    );
}

/// A write lists and reads what it added before it commits, as the trait's defaults read through its `read`.
#[test]
fn a_write_lists_and_reads_the_text_it_added() {
    let folder = TaskFolder::open();
    let path = format!("asides/{CURRENT}");
    let seen = folder.store().write(|write| {
        let before = (write.listed(&path)?, write.text("asides", TaskFile::Log)?);
        write.add_lines("asides", &["{}".to_owned()], "aside")?;
        let after = (write.listed(&path)?, write.text("asides", TaskFile::Log)?);
        Ok::<_, StoreError>((before, after))
    });
    assert_eq!(
        seen.expect("the write"),
        ((false, String::new()), (true, "{}\n".to_owned()))
    );
}

/// The steps and the orders are read once for each change of their files, and a write that changes them reads its own.
///
/// Breaks: read them at each ask; keep them past a change; or give a write what stood before it.
#[test]
fn steps_and_orders_are_read_once_for_each_change() {
    let folder = TaskFolder::open();
    let task = folder.create("Page", &session("local_manager")).id;
    let store = folder.store();
    let at = AT.parse().expect("a moment");
    let written = |row: &str| {
        let list = Vec::from(["draw it".parse().expect("a step")]);
        StepRow::written(at, "local_a", row, list.try_into().expect("steps"))
    };
    let add = |row: &str| {
        let line = [written(row)];
        store
            .write(|write| write.add_task_rows(&task, &line, "steps"))
            .expect("a write");
    };
    let read = || {
        let before = Used::so_far().files;
        let steps = store.steps(&task).expect("the steps");
        let orders = store.orders().expect("the orders");
        (steps, orders, Used::so_far().files - before)
    };
    add("Menu");
    store.order_rows(&task, &["Menu"]);
    let (steps, orders, _) = read();
    let (again, ordered, files) = read();
    assert_eq!(files, 0);
    assert!(Arc::ptr_eq(&steps, &again) && Arc::ptr_eq(&orders, &ordered));

    add("Till");
    store.order_rows(&task, &["Till", "Menu"]);
    let (steps, orders, files) = read();
    assert_eq!(files, 2);
    assert!(steps.of_row("Till").is_some());
    assert_ne!(format!("{orders:?}"), format!("{ordered:?}"));

    let line = [written("Door")];
    let seen = store.write(|write| {
        write.add_task_rows(&task, &line, "steps")?;
        Ok::<_, StepsError>(write.steps(&task)?.of_row("Door").is_some())
    });
    assert!(seen.expect("a write"), "a write reads the steps it added");

    let before = format!("{:?}", store.orders().expect("the orders"));
    let seen = store.write(|write| {
        let order = Ordered::Subtasks {
            written: Stamp {
                at,
                by: "local_manager".to_owned(),
                base: Base::default(),
                word: None,
            },
            of: task.parse().expect("a task's id"),
            keys: vec![format!("{task}/Door").parse::<Subtask>().expect("a row")],
        };
        write.add_rows(&[order], "order")?;
        Ok::<_, OrderError>(format!("{:?}", write.orders()?))
    });
    assert_ne!(
        seen.expect("a write"),
        before,
        "a write reads the order it gave"
    );
}

/// A write takes each task and plan as the store keeps it, but for those that it changes itself.
///
/// Breaks: read all logs again at each look of a write, and the untouched task is another one; or take what is kept for
/// a task that the write changed, and it decides by what stood before.
#[test]
fn a_write_reads_only_what_it_changed_itself() {
    let folder = TaskFolder::open();
    let manager = session("local_manager");
    for title in ["Page", "Till", "Door"] {
        folder.create(title, &manager);
    }
    let store = folder.store();
    let held = store.tasks().expect("the tasks").tasks;
    let plans = ["T-0001", "T-0002"].map(|id| store.plan(id).expect("a plan"));
    let row = "| task | owner | state |\n|---|---|---|\n| Menu | dev-1 | open |\n";
    let looked = store.write(|write| {
        let writer = Writer {
            session: &manager,
            routing: folder.routing(),
            carry: &mut NoCarry,
        };
        write.append("T-0002", step(Step::Triage, ""), writer, None)?;
        write.replace(
            "T-0002",
            TaskFile::Plan,
            |_| Ok::<_, LoadError>(row.to_owned()),
            "plan",
        )?;
        let seen = write.tasks()?;
        let looks_after_first = Used::so_far().looks;
        let again = write.tasks()?;
        assert_eq!(Used::so_far().looks, looks_after_first);
        assert_eq!(again.tasks.len(), seen.tasks.len());
        assert!(seen.broken.is_empty(), "{:?}", seen.broken);
        let ids: Vec<&str> = seen.iter().map(|task| &*task.id).collect();
        assert_eq!(ids, ["T-0001", "T-0002", "T-0003"]);
        let same = held
            .iter()
            .zip(&seen.tasks)
            .map(|(was, is)| Arc::ptr_eq(was, is));
        assert_eq!(same.collect::<Vec<_>>(), [true, false, true]);
        assert_eq!(seen.tasks[1].events.len(), held[1].events.len() + 1);
        assert!(Arc::ptr_eq(&plans[0], &write.plan("T-0001")?));
        assert_eq!(write.plan("T-0002")?.rows().len(), 1);
        Ok::<_, LoadError>(())
    });
    looked.expect("the write");
}
