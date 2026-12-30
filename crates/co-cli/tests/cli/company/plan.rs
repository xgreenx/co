//! `co plan`, `co step`, `co route`, `co assign`: a task's plan and members, and who hears of a change.

use super::*;

/// Break: write the plan before the rows it adds are read, and a typed hold stands where `after` says what the row waits for.
#[test]
fn a_plan_that_types_a_row_s_state_is_refused_with_the_line_as_it_should_read() {
    let case = Case::new();
    let _post = case.daemon();
    let header = "| task | owner | after | points | state |\n|---|---|---|---|---|\n| A. the docs | dev-9 | | 1 | open |\n";
    case.plan(header);
    let typed =
        format!("{header}| B. the page | dev-9 | A | 2 | held (until run 128) |\n");

    let ran = case.plan_as("manager", &typed);
    assert_eq!(ran.code, Some(1), "{}", ran.out);
    assert!(
        ran.err.contains("B: what it is held for stands in `after`")
            && ran
                .err
                .contains("\n  | B. the page | dev-9 | A, run 128 | 2 | open |"),
        "{}",
        ran.err
    );
    assert!(!case.file("plan.md").contains("B. the page"));
}

/// Breaks: say it of a task without features; let its lead not hear of it; or read the open row a close leaves as one that
/// builds.
#[test]
fn a_feature_without_a_row_is_told_to_the_plans_writer_and_at_the_close() {
    let case = Case::new();
    let post = case.daemon();
    let plan = |feature: &str| {
        format!(
            "| task | owner | after | points | feature | state |\n|---|---|---|---|---|---|\n\
             | Room | free (developer) | any | 1 | {feature} | open |\n"
        )
    };
    let silent = "rows Room say nothing of a feature";
    assert!(!case.plan(&plan("")).contains(silent));
    let spec = "## Chat\n\n| name | feature | state |\n|---|---|---|\n| Talk | A task has a chat. |  |\n";
    fs::write(case.path("spec.md"), spec).expect("the features");
    assert!(!case.plan(&plan("Talk")).contains(silent));
    let printed = case.plan(&plan(""));
    assert!(printed.contains(silent), "{printed}");
    let mail = post.mail("team-lead");
    let heard = mail
        .iter()
        .filter(|(kind, text)| *kind == Kind::Notice && text.contains(silent));
    assert_eq!(heard.count(), 1, "{mail:?}");
    case.plan(&plan("Talk"));

    let closed = case.step_done("stopped: a trial");

    let left = format!(
        "{0} is closed with features that no row built: {0}/Talk.",
        case.task
    );
    assert!(closed.contains(&left), "{closed}");
}

/// Break: say it only of a task with features of its own, and nobody hears of a row that no member can take.
#[test]
fn a_silent_row_is_told_of_where_a_take_asks_for_its_feature() {
    let desk = Desk::new();
    let settings = desk.build.join("questions.toml");
    fs::remove_file(&settings).expect("the shipped questions");
    let asks = "author = \"Answer each.\"\nasked_at_once = { small = 5, large = 5, lines = 10 }\n[points]\n\
                before = \"Do you build it as the owner asked?\"\n[points.question]\nname = \"as-asked\"\n\
                text = \"Is it built as the owner asked?\"\ncard = \"cards/developer.md:4\"\n";
    fs::write(&settings, asks).expect("questions before the code");
    let task = desk.case.task.as_str();
    let told = |feature: &str| {
        let held = desk.case.home.path().join("held.md");
        let next = desk.case.home.path().join("next.md");
        fs::copy(desk.case.path("plan.md"), &held).expect("the plan as it stands");
        let text = format!(
            "| task | owner | points | feature | state |\n|---|---|---|---|---|\n\
             | Room | free (developer) | 1 | {feature} | open |\n"
        );
        fs::write(&next, text).expect("the next plan");
        let files = [&held, &next].map(|file| file.to_str().expect("a path"));
        let line = [
            "plan",
            task,
            "plan.md",
            "--base-file",
            files[0],
            "--body-file",
            files[1],
        ];
        let printed = desk.runs("team-lead", &line).expect("a plan");
        printed.contains("rows Room say nothing of a feature")
    };
    assert!(told("–"));
    assert!(!told("none"));
}

/// test_a_plan_edit_briefs_only_the_members_its_changed_rows_name. Breaks: drop the briefs from `co plan`, and the
/// developer never hears of its row; brief each member a row names rather than a changed row, and the developer hears
/// again; ask for an answer, and a new owner writes a line that its take says.
#[test]
fn a_plan_edit_briefs_only_the_members_its_changed_rows_name() {
    let case = Case::new();
    let post = case.daemon();
    let out = case.plan(OWNED);
    assert!(
        out.contains(&format!("sent M-0001 to {}/A", case.task)),
        "{out}"
    );
    assert_eq!(
        post.mail(&format!("{}/A", case.task)),
        [(Kind::Notice, case.brief("developer", &format!("{ROW_A}\n")))]
    );
    case.hire("dev-ring", "developer");
    let row = "| C. watcher | dry-peer | `build/co/turnwatch.py` | open |";
    let out = case.plan(&format!(
        "{OWNED}{row}\n| D. ring | dev-ring | `build/co/cli.py` | open |\n"
    ));
    let unreached = format!("{}: D names dev-ring, who is not on the task", case.task);
    assert!(out.contains(&unreached), "{out}");
    assert!(out.contains(&format!(" to {}/C: ", case.task)), "{out}");
    assert_eq!(
        post.mail(&format!("{}/C", case.task)),
        [(Kind::Notice, case.brief("developer", &format!("{row}\n")))]
    );
    assert_eq!(
        post.waiting(),
        0,
        "the developer's row did not change, and the writer briefs nobody"
    );
}

/// test_a_note_added_to_a_row_tells_its_owner_and_sends_no_brief and test_the_writer_of_the_plan_is_not_briefed_on_its
/// _own_rows. Breaks: brief on every changed row, and a note re-briefs the developer; leave the writer in, and the team
/// lead hears of its own row.
#[test]
fn a_note_tells_the_rows_owner_they_changed_and_the_writer_hears_nothing() {
    let case = Case::new();
    let post = case.daemon();
    case.plan(OWNED);
    let row = format!("{}/A", case.task);
    post.mail(&row);
    let noted = "| A. `next_owners` (the wake keeps its order) | dry-developer | `build/co/task.py` | open |";
    case.plan(&OWNED.replace(ROW_A, noted));
    let plan = case.folder.root().join(&case.task).join("plan.md");
    let label = "A, task: A. `next_owners` (the wake keeps its order)";
    let changed = format!(
        "{}: your row of {} changed:\n{label}\n",
        case.task,
        plan.display()
    );
    assert_eq!(post.mail(&row), [(Kind::Notice, changed)]);
    let own =
        "| D. replay | dry-team-lead | `build/tests/test_turnwatch_replay.py` | open |";
    let ran = case.plan_as(
        "team-lead",
        &format!("{}{own}\n", OWNED.replace(ROW_A, noted)),
    );
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert_eq!(post.waiting(), 0, "{}", ran.out);
}

/// Break: tell all that changed at the first row of its owner, and whoever builds the second reads the old text.
#[test]
fn each_changed_row_of_one_member_is_told_at_that_row() {
    let case = Case::new();
    let post = case.daemon();
    let second = "| B. the bell | dry-developer | `build/co/bell.py` | open |\n";
    let plan = format!("{OWNED}{second}");
    let at = |row: &str| post.mail(&format!("{}/{row}", case.task));
    case.plan(&plan);
    for (row, line) in [("A", format!("{ROW_A}\n")), ("B", second.to_owned())] {
        assert_eq!(
            at(row),
            [(Kind::Notice, case.brief("developer", &line))],
            "{row}"
        );
    }
    case.plan(
        &plan
            .replace("task.py", "tasks.py")
            .replace("bell.py", "bells.py"),
    );
    let file = case.folder.root().join(&case.task).join("plan.md");
    for (row, files) in [("A", "tasks.py"), ("B", "bells.py")] {
        let changed = format!(
            "{}: your row of {} changed:\n{row}, files it owns: `build/co/{files}`\n",
            case.task,
            file.display()
        );
        assert_eq!(at(row), [(Kind::Notice, changed)], "{row}");
    }
    assert_eq!(post.waiting(), 0);
}

/// test_a_brief_that_fails_leaves_the_assignment, for a plan. Break: return the failed brief as the command's
/// refusal, and the lead writes the plan again.
#[test]
fn a_brief_that_fails_is_said_and_the_plan_stays() {
    let case = Case::new();
    case.post(None, Some("disk full"));
    let ran = case.plan_as("manager", OWNED);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert_eq!(
        ran.err,
        format!(
            "co: the brief to local_developer on {} failed: disk full\n",
            case.task
        )
    );
    assert_eq!(case.file("plan.md"), OWNED);
}

/// Breaks: print the written text instead of its diff, and the lead cannot see what changed; print nothing for an
/// unchanged write; read the base from standard input, and the body and its base are one text.
#[test]
fn a_plan_write_prints_its_diff_and_refuses_a_base_that_moved() {
    let case = Case::new();
    case.daemon();
    let held = case
        .folder
        .store()
        .text(&case.task, TaskFile::Plan)
        .expect("the held plan");
    let base = case.saved("base.md", &held);
    let write = |base: &str| {
        let args = [
            "plan",
            &case.task,
            "plan.md",
            "--body-file",
            "-",
            "--base-file",
            base,
        ];
        case.co("manager", &args, PLAN)
    };
    let ran = write(&base);
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert!(
        ran.out.starts_with("--- plan.md before\n+++ plan.md\n"),
        "{}",
        ran.out
    );
    assert!(
        ran.out.contains(concat!(
            "\n+| A. the docs | free (developer) | ",
            name!(),
            ": docs/flow.md | 2 | open |\n"
        )),
        "{}",
        ran.out
    );
    assert_eq!(case.file("plan.md"), PLAN);
    let ran = write(&case.saved("now.md", PLAN));
    assert_eq!(
        ran.out,
        format!("{}: plan.md holds this text\n", case.task),
        "{}",
        ran.err
    );
    let ran = write(&base);
    assert_eq!(ran.code, Some(1));
    assert!(ran.err.starts_with("co: "), "{}", ran.err);
    assert_eq!(case.file("plan.md"), PLAN);
    let ran = write("-");
    assert_eq!(
        ran.err,
        "co: --base-file names a file, not standard input: save a copy of `.tasks/<task>/<file>` to one first.\n"
    );
}

/// Breaks: print the route without the roles that agree it, and the manager does not learn whom to ask; parse an
/// unknown step as some other step, and the task moves where nobody asked.
#[test]
fn a_step_moves_the_task_and_the_route_names_who_agrees_it() {
    let case = Case::new();
    case.daemon();
    let task = case.folder.create("Routed", &session("local_manager")).id;
    let ran = case.co("manager", &["step", &task, "triage"], "");
    assert_eq!(
        (ran.code, ran.out.as_str(), ran.err.as_str()),
        (Some(0), "", "")
    );
    let moved = case.folder.store().load(&task).expect("the task");
    assert_eq!(moved.step(), Step::Triage);
    let ran = case.co("manager", &["route", &task, "--yes", "security, "], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let route = case
        .folder
        .routing()
        .route(&BTreeSet::from(["security".to_owned()]))
        .expect("the build's route");
    assert!(!route.agree.is_empty(), "a security answer needs agreement");
    assert_eq!(
        ran.out,
        format!(
            "{task}: {}, agreement from {}\n",
            route.name,
            route.agree.join(", ")
        )
    );
    let ran = case.co("manager", &["step", &task, "nowhere"], "");
    assert_eq!(ran.code, Some(2));
    assert!(ran.err.contains("no step \"nowhere\""), "{}", ran.err);
}

/// test_task.py's assign through the command line: the assigned session hears its brief as an ask, the task's other
/// team lead hears that it joined, and its own `co plan` write lands. Break: send no brief, and the lead's mail is
/// empty.
#[test]
fn an_assigned_team_lead_hears_its_brief_and_writes_the_plan() {
    let case = Case::new();
    let post = case.daemon();

    let args = [
        "assign",
        &case.task,
        "team-lead",
        "local_lead2",
        "--name",
        "lead-2x",
    ];
    let ran = case.co("manager", &args, "");
    assert_eq!((ran.code, ran.err.as_str()), (Some(0), ""), "{}", ran.err);
    let mail = post.mail("lead2");
    let opening = format!("{} Gate dry run: you are its team-lead.", case.task);
    assert!(
        matches!(&mail[..], [(Kind::Ask(AnsweredBy::Words), brief)] if brief.starts_with(&opening)),
        "{mail:?}"
    );
    assert_eq!(
        post.inbox("team-lead"),
        [format!("lead-2x joined {} as team-lead.", case.task)]
    );
    let planned = case.plan_as("lead2", PLAN);
    assert_eq!(planned.code, Some(0), "{}", planned.err);
    assert_eq!(
        case.folder
            .store()
            .text(&case.task, TaskFile::Plan)
            .expect("the plan"),
        PLAN
    );
}

/// Breaks: print nothing on an unassign, and the manager cannot tell which member left; print nothing on a handover
/// that moved nothing, and the manager cannot tell it from one that worked.
#[test]
fn an_unassign_and_a_handover_say_what_they_did() {
    let case = Case::new();
    case.daemon();
    let ran = case.co("manager", &["unassign", &case.task, "dry-architect"], "");
    assert_eq!(
        ran.out,
        format!(
            "{}: dry-architect (local_architect) is no longer its architect\n",
            case.task
        ),
        "{}",
        ran.err
    );
    let ran = case.co("manager", &["handover", "local_gone", "local_manager"], "");
    assert_eq!(ran.out, "local_gone manages no open task\n", "{}", ran.err);
}

/// Breaks: say nothing where the row of a chat's thread leaves the plan; tell the managers of another row; or tell them
/// again at each later write.
#[test]
fn the_managers_hear_that_a_thread_lost_its_row() {
    let case = Case::new();
    let post = case.daemon();
    let row =
        |id: &str| format!("| {id}. its part | free (developer) | `a.py` | open |\n");
    let head = "| task | owner | files it owns | state |\n|---|---|---|---|\n";
    let plan = |ids: &[&str]| {
        let rows: String = ids.iter().map(|id| row(id)).collect();
        format!("{head}{rows}")
    };
    case.plan(&plan(&["Door", "Wall", "Roof"]));
    case.folder
        .append(
            &case.task,
            &session("local_manager"),
            chatted(Some("Door")).into(),
            None,
        )
        .expect("a message");
    post.mail("manager");
    let writes = |ids: &[&str]| {
        let ran = case.plan_as("team-lead", &plan(ids));
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        let mail = post.mail("manager").into_iter();
        let told: Vec<String> = mail
            .filter(|(_, text)| text.contains("co task thread"))
            .map(|(_, text)| text)
            .collect();
        assert_eq!(ran.out.contains("co task thread"), !told.is_empty());
        told
    };
    assert_eq!(writes(&["Door", "Roof"]), [""; 0]);
    let told = writes(&["Gate", "Roof"]);
    let start = format!("{}: Door is open no more in the plan", case.task);
    assert!(
        matches!(told.as_slice(), [one] if one.starts_with(&start)),
        "{told:?}"
    );
    assert_eq!(writes(&["Gate"]), [""; 0]);
}
