//! `co take`: what it gives, prints and tells.

use co_core::RowsDesigned;
use co_watch::alsochanged::Changing;

use super::*;

/// Break: take the task without a row, and it lists nothing it was asked for.
#[test]
fn a_take_of_a_task_needs_its_row() {
    let case = Case::new();
    case.hire("dev-9", "developer");
    let ran = case.co("dev-9", &["take", &case.task], "");
    assert_eq!(ran.code, Some(2), "a task needs its row: {}", ran.err);
}

/// Break: hand over a row without the steps in which it is built.
#[test]
fn a_take_prints_the_steps_of_its_row() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    fs::write(case.path("plan.md"), PLAN).expect("a plan");
    let steps = r#"{"at":"2026-12-17T11:00:00+00:00","session":"local_a","row":"A","kind":"written","steps":["draft","merged: it"]}"#;
    fs::write(case.path("steps.jsonl"), format!("{steps}\n")).expect("steps");
    let ran = case.co("dev-9", &["take", &case.task, "A"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let told = format!(
        "\n{}/A: 0 of 2 steps done\n1. open: draft\n2. open: merged: it\n",
        case.task
    );
    assert!(ran.out.contains(&told), "{}", ran.out);
}

/// Break: hand over a part of a design without the design.
#[test]
fn a_take_shows_the_design_that_its_row_came_from() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    fs::write(case.path("plan.md"), PLAN).expect("a plan");
    let commit = "d".repeat(40);
    let design = "https://github.com/acme/designs/pull/7";
    let came = RowsDesigned {
        rows: vec!["A".to_owned()],
        of: "Guide".to_owned(),
        url: design.parse().expect("a request"),
        commit: commit.parse().expect("a commit"),
    };
    case.folder
        .append(&case.task, &session("local_team-lead"), came.into(), None)
        .expect("a design");
    let ran = case.co("dev-9", &["take", &case.task, "A"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let task = &case.task;
    let told = format!(
        "\n{task}/A is a part of the design of Guide: \
         https://github.com/acme/designs/blob/{commit}/designs/{task}-Guide/design.md, merged in {design}. Read it first;"
    );
    assert!(ran.out.contains(&told), "{}", ran.out);
}

/// Breaks: ask for no request; name the repository among the files; ask about the requests of the row itself too; or print
/// nothing of the answer.
#[test]
fn a_take_names_the_requests_that_change_functions_of_its_files() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    fs::write(case.path("plan.md"), PLAN).expect("a plan");
    let request: PullRequestRef = "https://github.com/ada/company/pull/77"
        .parse()
        .expect("a request");
    let changing = Changing {
        request: request.clone(),
        author: Some("dev-3".to_owned()),
        functions: [("docs/flow.md".to_owned(), ["steps".to_owned()].into())].into(),
    };
    post.1.lock().expect("the queue").also = AlsoChanged(vec![changing]);

    let ran = case.co("dev-9", &["take", &case.task, "A"], "");

    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let told = format!("- {request} by dev-3: `steps` in docs/flow.md\n");
    assert!(ran.out.contains(&told), "{}", ran.out);
    let begun = post.1.lock().expect("the queue").begun.take();
    let begun = begun.expect("it asked");
    assert_eq!(begun.repos, [REPO.parse().expect("a repository")].into());
    assert_eq!(begun.files, ["docs/flow.md".to_owned()].into());
}

/// Breaks: print nothing on a take, and the taker reads neither its row nor who agrees the route; write no name in the
/// owner cell, and the row stays free; print no open question, and the taker codes past what waits on the owner; ask for
/// no decision, and it codes past what holds for the row; tell
/// nobody, and the team lead does not learn who took the row; hold the take on an ask its taker has not answered, and
/// the free row waits; let an unread message past too, and the taker goes on without reading what may stop it.
#[test]
fn a_take_names_its_taker_in_the_row_prints_what_to_read_before_code_and_tells_the_lead()
{
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    fs::write(case.path("plan.md"), PLAN).expect("a plan");
    fs::write(
        case.path("questions.md"),
        QUESTIONS.replace("OWNER", &OWNER),
    )
    .expect("questions");
    let unread = Item::Unread {
        id: "M-0012".parse::<MessageId>().expect("an id"),
        from: member_name("manager"),
        at: "2026-12-17T11:00:00+00:00".parse::<At>().expect("a moment"),
        wake: Wake::Now,
        quiet: false,
        landed: None,
    };
    post.1.lock().expect("the queue").open =
        vec![unread, review_ask("M-0011", "manager", URL)];
    let held = case.co("dev-9", &["take", &case.task, "A"], "");
    assert_eq!(
        (held.code, held.err.as_str()),
        (
            Some(1),
            "co: you had 1 unread message(s), printed with this refusal and now read: act on them, then run this again\n\
             - M-0012 from manager at 2026-12-17T11:00:00+00:00: co msg show M-0012 prints it again\n"
        )
    );
    assert!(
        held.out.ends_with("\nFinding 1 stays open.\n"),
        "{}",
        held.out
    );
    assert_eq!(case.file("plan.md"), PLAN);
    let ran = case.co("dev-9", &["take", &case.task, "A"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let taken = concat!(
        "| A. the docs | dev-9 (took; was free (developer)) | ",
        name!(),
        ": docs/flow.md | 2 | open |"
    );
    let opening = format!(
        "{}: you took row A, working in {REPO}.\n{taken}\nAgrees the route: security-auditor (dry-security-auditor)\n",
        case.task
    );
    let ask = ask_first();
    let closing = format!(
        "Open question: Q1 Should the courier pay?\n{ask}\
         {0}/A has no steps yet. Write how it is built: `co plan steps {0}/A --body-file -`, a line each. `co` marks \
         those that begin with `request:`, `merged:` or `live:` itself.\n\
         You have 45 min to finish this task. Choose the way of work that delivers the task in time or earlier, with best \
         performance and perfect or almost perfect quality.\n\
         sent M-0001 to local_team-lead: dry-team-lead; rang the session of dry-team-lead\n",
        case.task
    );
    assert!(ran.out.starts_with(&opening), "{}", ran.out);
    assert!(ran.out.ends_with(&closing), "{}", ran.out);
    let between = &ran.out[opening.len()..ran.out.len() - closing.len()];
    assert!(
        between.lines().all(|line| line.starts_with("Reviews: ")),
        "{between}"
    );
    assert!(case.file("plan.md").contains(taken));
    assert_eq!(
        post.inbox("team-lead"),
        [format!("{}: dev-9 took row A.", case.task)]
    );
    assert_eq!(post.waiting(), 0, "only the team lead hears");
    assert!(
        post.1.lock().expect("the queue").decided,
        "it asks for the row's decisions"
    );
    assert!(
        post.1.lock().expect("the queue").resolved.is_empty(),
        "the ask stays open"
    );
}

/// `co take` reads every word after the task as the row's name, so a row whose first word others share is taken by its
/// label's first words. Break: take only the first word, and the take refuses as two rows named 'alert'.
#[test]
fn a_take_reads_the_row_s_name_from_every_word_after_the_task() {
    let case = Case::new();
    case.daemon();
    case.hire("dev-9", "developer");
    let plan = concat!(
        "| row | owner | files | state |\n|---|---|---|---|\n| **alert: the fee page** | free (developer) | ",
        name!(),
        ": fee.md | open |\n| **alert: the fee route** | free (developer) | ",
        name!(),
        ": route.md | open |\n"
    );
    fs::write(case.path("plan.md"), plan).expect("a plan");
    let ran = case.co(
        "dev-9",
        &["take", &case.task, "alert:", "the", "fee", "route"],
        "",
    );
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert!(
        case.file("plan.md").contains(concat!(
            "| **alert: the fee route** | dev-9 (took; was free (developer)) | ",
            name!(),
            ": route.md | open |"
        )),
        "{}",
        case.file("plan.md")
    );
}

/// Break: tell a lead that left the staff, whose session takes no message, and nobody hears who took the row.
#[test]
fn a_take_on_a_task_whose_team_lead_left_the_staff_tells_the_manager() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    case.hire("team-lead", "team-lead");
    case.staff(Change::Fired {
        at: "2026-12-17T11:00:00+00:00".parse::<At>().expect("a moment"),
        name: "team-lead".to_owned(),
    });
    fs::write(case.path("plan.md"), PLAN).expect("a plan");
    let ran = case.co("dev-9", &["take", &case.task, "A"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert_eq!(
        post.inbox("manager"),
        [format!("{}: dev-9 took row A.", case.task)]
    );
    assert_eq!(post.waiting(), 0, "only the manager hears");
}

/// Break: tell every team lead, the taker too, and a lead that took its own row hears of it while the manager does not.
#[test]
fn a_team_lead_taking_a_row_tells_the_manager() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("team-lead", "team-lead");
    fs::write(case.path("plan.md"), PLAN_FOR_LEAD).expect("a plan");
    let ran = case.co("team-lead", &["take", &case.task, "B"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    assert!(
        ran.out.ends_with(
            "sent M-0001 to local_manager: dry-manager; rang the session of dry-manager\n"
        ),
        "{}",
        ran.out
    );
    assert_eq!(
        post.inbox("manager"),
        [format!("{}: team-lead took row B.", case.task)],
        "the staff's name"
    );
    assert_eq!(post.waiting(), 0);
}

/// Break: drop the check of what stands, and a member a person stopped takes a row.
#[test]
fn a_stopped_member_takes_no_row() {
    let case = Case::new();
    case.post(Some("A person stopped you."), None);
    case.hire("dev-9", "developer");
    fs::write(case.path("plan.md"), PLAN).expect("a plan");
    let ran = case.co("dev-9", &["take", &case.task, "A"], "");
    assert_eq!(ran.code, Some(1));
    assert_eq!(
        ran.err,
        "co: a stopped member takes no row: A person stopped you.\n"
    );
    assert_eq!(case.file("plan.md"), PLAN);
}

/// Breaks: tell the team lead alone, and the member that the row named goes on to begin it; leave the row as it is
/// without a moment in the settings, and nobody but that member ever takes it.
#[test]
fn who_a_taken_row_named_hears_who_took_it() {
    let desk = Desk::new();
    desk.case.hire("dev-9", "developer");
    desk.case.hire("dev-8", "developer");
    let plan = PLAN.replace("free (developer)", "dev-8");
    fs::write(desk.case.path("plan.md"), plan).expect("a plan");
    let take = || {
        let env = desk.env("dev-9");
        let mut out = Vec::new();
        let mut ctx = Context {
            company: co_cli::Company::new(&env, Build::at(&desk.build), SystemClock),
            out: &mut out,
        };
        ctx.run(action(&["take", &desk.case.task, "A"]))
    };
    take().expect_err("a row that waits for dev-8");
    assert_eq!(desk.inbox("dev-8"), Vec::<String>::new());

    let routing = desk.build.join("routing.toml");
    let shipped = fs::read_to_string(&routing).expect("the shipped table");
    fs::remove_file(&routing).expect("the link to it");
    let opened = format!("named_rows_free = \"2026-01-01T00:00:00+00:00\"\n{shipped}");
    fs::write(&routing, opened).expect("a table that opens such rows");
    assert_eq!(take().expect("the row"), ExitCode::SUCCESS);

    let told = format!("{}: dev-9 took row A.", desk.case.task);
    assert_eq!(desk.inbox("dev-8"), [format!("{told} It named you.")]);
    assert_eq!(desk.inbox("team-lead"), [told]);
}

/// Breaks: ask with no line in the routing table; ask of a row of 3 points; never ask; or ask again once it was said.
#[test]
fn whoever_takes_a_big_row_is_asked_whether_part_of_it_can_go_to_somebody_else() {
    let desk = Desk::new();
    let rows = ["Fee | 5", "Page | 5", "Docs | 3"].map(|row| {
        let (name, points) = row.split_once(" | ").expect("a row");
        format!("| {name}. its part | free (developer) | | {points} | open |\n")
    });
    let head = "| task | owner | after | points | state |\n|---|---|---|---|---|\n";
    desk.plans(&(head.to_owned() + &rows.concat()));
    let take = |name: &str, row: &[&str]| {
        desk.case.hire(name, "developer");
        let ran = desk.runs(name, &[&["take", desk.task()], row].concat());
        ran.err().map(|refused| refused.to_string())
    };
    assert_eq!(take("dev-7", &["Fee"]), None);
    desk.routes("asks_split = false", "asks_split = true");
    assert_eq!(take("dev-9", &["Docs"]), None);
    let asked = take("dev-8", &["Page"]).expect("a question");
    let command = format!("Run: `co take {} Page --whole \"<why>\"`", desk.task());
    assert_eq!(asked.lines().last(), Some(command.as_str()), "{asked}");
    assert_eq!(take("dev-8", &["Page", "--whole", "one mould"]), None);
}
