//! `co take`: what it gives, prints and tells.

use co_core::{
    Decision,
    Fix,
    RowsDesigned,
    Severity,
    Tags,
    Trigger,
    Verdict,
};
use co_fixtures::tasks::verdict_of;
use co_store::{
    LastMover,
    Mover,
    roster::{
        Began,
        Holds,
    },
};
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

/// Break: say nothing of an ask that an earlier conversation read at the row, and nobody answers it.
#[test]
fn a_take_prints_the_asks_that_were_read_at_its_row_and_not_answered() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    fs::write(case.path("plan.md"), PLAN).expect("a plan");
    post.1.lock().expect("the queue").owed = vec![Owed {
        id: "M-0014".parse().expect("an id"),
        from: "lead-1".to_owned(),
        text: "Which base?".to_owned(),
    }];
    let ran = case.co("dev-9", &["take", &case.task, "A"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let told = format!(
        "\nAsks at {}/A that were read and not answered. They wait for you now:\nM-0014 from lead-1:\n> Which base?\n",
        case.task
    );
    assert!(ran.out.contains(&told), "{}", ran.out);
}

/// Breaks: keep silent of a rule at the row where the member types the take; say it again in a conversation that holds it; or leave
/// out the text of one that has it in a file.
#[test]
fn a_typed_take_says_the_lines_of_its_row_once() {
    let desk = Desk::new();
    desk.hired("dev-9");
    desk.plans(PLAN);
    let triggers = desk.build.join("triggers.toml");
    fs::remove_file(&triggers).expect("the link to it");
    let rule = "[[rule]]\nname = \"site\"\nwhen = [{ row = \"ada/company\" }]\n\
                say = { live = true, line = \"Keep the tour true.\" }\n\
                [[rule]]\nname = \"tour\"\nwhen = [{ row = \"ada/company\" }]\n\
                say = { live = true, line = \"Its head.\", file = \"~/tour.md\" }\n";
    let text = desk.case.home.path().join("tour.md");
    fs::write(text, "The tour has three halls.\n").expect("a text");
    fs::write(&triggers, rule).expect("the rules");
    let desk = Desk {
        conversation: Some("c-1".to_owned()),
        ..desk
    };
    let task = desk.task().to_owned();
    let takes = || {
        let told = desk.runs("dev-9", &["take", &task, "A"]);
        told.expect("a take")
    };
    let first = takes();
    assert!(first.contains("\nKeep the tour true.\n"), "{first}");
    let (_, last) = first.split_once("three halls.").expect("the text");
    assert!(last.contains("\nThe code of these files: "), "{first}");
    assert!(first.contains("\nThe tour has three halls.\n"), "{first}");
    assert!(!first.contains("Its head."), "{first}");
    let again = takes();
    assert!(!again.contains("Keep the tour true."), "{again}");
    assert!(!again.contains("three halls"), "{again}");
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
        below: None,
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

/// Breaks: leave the taker to look for its files; name one of another repository, one twice, an option or a pattern; take the dot
/// of a sentence for a part of a path, or a folder for a name; name all of a long list, or leave unsaid that there are more; or
/// print the line for a row that names no path.
#[test]
fn a_take_ends_with_the_command_that_prints_its_files() {
    let many: Vec<String> = (1..=14).map(|nth| format!("src/{nth}.rs")).collect();
    let first = many[..12].join(" ");
    for (files, told) in [
        (
            "docs/flow.md, src/**, src/*.rs, crates/*/deep, *.md, docs/flow.md, ../up.rs, their tests; acme/shop: docs/shop.md",
            Some("docs/flow.md src/ crates/`"),
        ),
        ("the guide, docs/flow.md.", Some("docs/flow.md`")),
        (
            &many.join(", "),
            Some(&*format!("{first}`, and 2 more that the row names")),
        ),
        ("the guide", None),
    ] {
        let case = Case::new();
        let _post = case.daemon();
        case.hire("dev-9", "developer");
        fs::write(case.path("plan.md"), PLAN.replace("docs/flow.md", files))
            .expect("a plan");

        let ran = case.co("dev-9", &["take", &case.task, "A"], "");

        assert_eq!(ran.code, Some(0), "{}", ran.err);
        let Some(told) = told else {
            assert!(!ran.out.contains("The code of these files"), "{}", ran.out);
            continue;
        };
        let co = Home::at(case.home.path()).co();
        let line = format!(
            "\nThe code of these files: `{} code --at {REPO}@HEAD {told}\n",
            co.display()
        );
        assert!(ran.out.ends_with(&line), "{files}: {}", ran.out);
    }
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
         The code of these files: `{1} code --at {REPO}@HEAD docs/flow.md`\n",
        case.task,
        Home::at(case.home.path()).co().display()
    );
    assert!(ran.out.starts_with(&opening), "{}", ran.out);
    assert!(ran.out.ends_with(&closing), "{}", ran.out);
    let between = &ran.out[opening.len()..ran.out.len() - closing.len()];
    assert!(
        between.lines().all(|line| line.starts_with("Reviews: ")),
        "{between}"
    );
    assert!(case.file("plan.md").contains(taken));
    assert_eq!(post.waiting(), 0, "the lead reads it in `co next`");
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

/// Breaks: tell nobody, and the member that the row named goes on to begin it; tell it again at the second take of a row that
/// begins in an empty conversation; say nothing of a command that keeps the chat from that one; leave the row as it is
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
        let ended = ctx.run(action(&["take", &desk.case.task, "A"]))?;
        assert_eq!(ended, ExitCode::SUCCESS);
        Ok::<_, Refusal>(String::from_utf8(out).expect("words"))
    };
    take().expect_err("a row that waits for dev-8");
    assert_eq!(desk.inbox("dev-8"), Vec::<String>::new());

    let routing = desk.build.join("routing.toml");
    let shipped = fs::read_to_string(&routing).expect("the shipped table");
    fs::remove_file(&routing).expect("the link to it");
    let opened = format!("named_rows_free = \"2026-01-01T00:00:00+00:00\"\n{shipped}");
    fs::write(&routing, opened).expect("a table that opens such rows");
    let exchange = desk.build.join("exchange.toml");
    fs::remove_file(&exchange).expect("the link to it");
    fs::write(&exchange, "for = \"all\"\nbegins = \"begins.jsonl\"\n").expect("a rule");
    // Its conversation knows another row, so this one begins in its own.
    let (at, session) = (At::from(Timestamp::UNIX_EPOCH), "local_dev-9");
    let other = format!("developer/work/{}/B", desk.case.task);
    desk.case.staff(Change::Began(Began {
        at,
        session: session.to_owned(),
        conversation: "c-1".to_owned(),
        empty: true,
    }));
    desk.case.staff(Change::Holds(Holds {
        at,
        conversation: "c-1".to_owned(),
        session: session.to_owned(),
        actions: vec![other.parse().expect("an action")],
        begun: false,
        given: Vec::new(),
    }));
    let said = take().expect("the row");
    assert!(!said.contains("in its background"), "{said}");

    let told = [format!(
        "{}: dev-9 took row A. It named dev-8.",
        desk.case.task
    )];
    assert_eq!(desk.inbox("team-lead"), told);
    assert_eq!(desk.inbox("dev-8"), Vec::<String>::new());
    let last = || {
        let task = desk
            .case
            .folder
            .store()
            .load(&desk.case.task)
            .expect("the task");
        let last = task
            .events
            .iter()
            .rev()
            .find_map(|event| match &event.body {
                Body::Taken(taken) => Some(taken.leaves.clone()),
                _ => None,
            });
        last.expect("a take")
    };
    assert_eq!(last().as_deref(), Some("c-1"));
    desk.sent.1.lock().expect("the queue").behind = KeepsChat {
        commands: vec![in_background()],
        rests: false,
    };
    let said = take().expect("its own row");
    let command =
        "- `make all`, since 01 January, 00:00Z: TaskStop with task_id `b1` stops it";
    assert!(said.contains(command), "{said}");
    assert_eq!(desk.inbox("team-lead"), Vec::<String>::new(), "told once");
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

/// Breaks: send whoever goes on with a row to other commands for how far it is, or for what its open requests wait for and
/// change; say of files that nobody will read again that they are to come; name no file as if one followed; read the code of its
/// files elsewhere than at the head of its request, or say nothing where that is not known; or refuse it a take printed again where the daemon knows a request not yet.
#[test]
fn a_take_prints_how_far_its_row_and_its_open_requests_are() {
    let case = Case::new();
    let post = case.daemon();
    case.hire("dev-9", "developer");
    fs::write(case.path("plan.md"), PLAN).expect("a plan");
    let take = || {
        let ran = case.co("dev-9", &["take", &case.task, "A"], "");
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        ran.out
    };
    assert!(!take().contains("Its summary"));
    let writes = ["summary", &case.task, "A", "--body-file", "-"];
    let wrote = case.co("dev-9", &writes, "The lock is in.\n");
    assert_eq!(wrote.code, Some(0), "{}", wrote.err);
    let request: PullRequestRef = URL.parse().expect("a request");
    let its_row = PrRow {
        url: pull(URL).into(),
        row: "A".to_owned(),
        beside: Vec::new(),
    };
    let linked = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    for body in [Body::from(linked), Body::from(its_row)] {
        let by = session("local_dev-9");
        let written = case.folder.append(&case.task, &by, body, None);
        written.expect("an open request of the row");
    }
    let told = take();
    assert!(told.contains(&format!("Open request: {URL}\n")), "{told}");
    let code = format!(
        "@HEAD docs/flow.md`. It reads the default branch, as the head of {URL} is not known now\n"
    );
    assert!(told.ends_with(&code), "{told}");

    let files = (1..=22).map(|nth| format!("src/{nth}.rs")).collect();
    let open = OpenRequest {
        request,
        next: Some(LastMover {
            mover: Mover::Lead,
            old: false,
        }),
        files: Some(files),
        head: Some(HEAD.parse().expect("a commit")),
    };
    post.1.lock().expect("the queue").requests = vec![open];
    let told = take();
    let how_far = format!("Its summary, {}/A, dev-9 at ", case.task);
    assert!(told.contains(&how_far), "{told}");
    assert!(told.contains(":\nThe lock is in.\n"), "{told}");
    let waits = format!(
        "Open request: {URL}, waits for the team lead: decide the round of reviews; it changes src/1.rs, src/2.rs, "
    );
    assert!(told.contains(&waits), "{told}");
    assert!(told.contains("src/20.rs and 2 more\n"), "{told}");
    let code = format!(" code --at {REPO}@{HEAD} docs/flow.md`\n");
    assert!(told.ends_with(&code), "{told}");
    for (files, said) in [
        (None, "; its files are not known\n"),
        (Some(Vec::new()), "; it changes no file\n"),
    ] {
        post.1.lock().expect("the queue").requests[0].files = files;
        let told = take();
        assert!(told.contains(said), "{told}");
    }
}

/// Breaks: leave whoever goes on with a row to read the thread of its request for what the reviews ask, above all a finding of
/// a round before the last, or a `changes` that names none; say that nothing is open of a request that its author
/// alone reviewed; or
/// leave the row before it to a read of the plan.
#[test]
fn a_take_prints_what_the_reviews_of_its_request_still_ask() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    let plan = "| row | owner | files | points | after | state |\n|---|---|---|---|---|---|\n\
                | A. the docs | free (developer) | ada/company: docs/flow.md | 2 | B | open |\n\
                | B. the lamp | dev-8 | ada/company: lamp.md | 2 | – | done |\n";
    fs::write(case.path("plan.md"), plan).expect("a plan");
    let take = || {
        let ran = case.co("dev-9", &["take", &case.task, "A"], "");
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        ran.out
    };
    let writes = |key: &str, body: Body| {
        let written = case.folder.append(&case.task, &session(key), body, None);
        written.expect("an event");
    };
    let told = take();
    assert!(
        told.contains(&format!("{0}/A was to wait for {0}/B: ", case.task))
            && told.contains("the lamp"),
        "{told}"
    );
    let linked = PrLinked {
        url: pull(URL).into(),
        author: String::new(),
    };
    let its_row = PrRow {
        url: pull(URL).into(),
        row: "A".to_owned(),
        beside: Vec::new(),
    };
    writes("local_dev-9", linked.into());
    writes("local_dev-9", its_row.into());
    writes(
        "local_dev-9",
        verdict_of("developer", Decision::Approve).into(),
    );
    let none = "Its reviews leave no finding open.\n";
    let told = take();
    assert!(
        !told.contains(none) && !told.contains("Open finding"),
        "{told}"
    );

    writes(
        "local_peer",
        verdict_of("developer", Decision::Approve).into(),
    );
    let told = take();
    assert!(told.contains(none), "{told}");

    let found = Verdict {
        findings: vec![Tags {
            place: "docs/flow.md:3".into(),
            severity: Some(Severity::High),
            mend: None,
            goes_out: None,
            trigger: Trigger::Realistic,
            fix: Fix::Small,
            rule: "none".into(),
            text: "The lamp stays on.\nTurn it off.".to_owned(),
        }],
        ..verdict_of("developer", Decision::Changes)
    };
    writes("local_peer", found.into());
    writes(
        "local_peer",
        verdict_of("developer", Decision::Approve).into(),
    );
    writes(
        "local_security-auditor",
        verdict_of("security-auditor", Decision::Changes).into(),
    );
    let told = take();
    let finding = ":\n1. high, docs/flow.md:3: The lamp stays on.\n   Turn it off.\n";
    assert!(
        told.contains("Open finding of ") && told.contains(finding),
        "{told}"
    );
    let words = "asks for changes in words, given ";
    assert_eq!(told.matches(words).count(), 1, "{told}");
    assert!(!told.contains(none), "{told}");
}

/// Breaks: leave out a row of another task that the taken one was to wait for, or what a row taken with it was to wait for; or
/// fail once the row is taken, or say nothing, where that plan does not read or holds the row no more.
#[test]
fn a_take_prints_each_row_that_its_rows_were_to_wait_for() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    let other = "T-0002";
    let task = &case.task;
    let manager = session("local_manager");
    case.folder.create_up_to(other, "Another", &manager);
    let theirs = case.folder.root().join(other).join("plan.md");
    let head =
        "| row | owner | files | points | after | state |\n|---|---|---|---|---|---|\n";
    let done =
        format!("{head}| C. the wire | dev-8 | ada/company: wire.md | 2 | – | done |\n");
    fs::write(&theirs, done).expect("a plan");
    let plan = format!(
        "{head}| A. the docs | free (developer) | ada/company: docs/flow.md | 1 | {other} C | open |\n\
         | B. the lamp | dev-8 | ada/company: lamp.md | 2 | – | done |\n\
         | D. the page | free (developer) | ada/company: docs/page.md | 1 | B | open |\n"
    );
    fs::write(case.path("plan.md"), plan).expect("a plan");
    let take = |more: &[&str]| {
        let args = [&["take", task, "A"], more].concat();
        let ran = case.co("dev-9", &args, "");
        assert_eq!(ran.code, Some(0), "{}", ran.err);
        ran.out
    };
    let waited = format!("{task}/A was to wait for {other}/C: ");
    let told = take(&["--with", "D"]);
    for (before, words) in [
        (waited.clone(), "the wire"),
        (format!("{task}/D was to wait for {task}/B: "), "the lamp"),
    ] {
        let line = told.lines().find(|line| line.starts_with(&before));
        assert!(line.is_some_and(|line| line.contains(words)), "{told}");
    }

    fs::write(&theirs, head).expect("a plan");
    let told = take(&[]);
    let gone = format!("{waited}its plan has no such row\n");
    assert!(told.contains(&gone), "{told}");

    fs::remove_file(&theirs).expect("no plan");
    symlink("plan.md", &theirs).expect("a link to itself");
    let told = take(&[]);
    let unread = format!("{waited}its plan was not read: ");
    assert!(told.contains(&unread), "{told}");
}

/// Breaks: print a summary that nobody wrote; write one for a row of another; name the row's task twice; or join a request
/// of a row that is not the member's.
#[test]
fn a_member_writes_how_far_its_row_is_and_everybody_reads_it() {
    let case = Case::new();
    let _post = case.daemon();
    for name in ["dev-9", "dev-10"] {
        case.hire(name, "developer");
    }
    let plan =
        format!("{PLAN}| B. the bell | free (developer) | docs/bell.md | 2 | open |\n");
    fs::write(case.path("plan.md"), plan).expect("a plan");
    let task = &case.task;
    let taken = case.co("dev-9", &["take", task, "A"], "");
    assert_eq!(taken.code, Some(0), "{}", taken.err);
    let none = case.co("dev-10", &["summary", task, "A"], "");
    assert!(none.err.contains("nobody wrote a summary"), "{}", none.err);
    let writes = ["summary", task, "A", "--body-file", "-"];
    let other = case.co("dev-10", &writes, "Mine.\n");
    assert!(other.err.contains("only who built row A"), "{}", other.err);
    for text in ["The door stands.\n", "The lock is in.\n"] {
        let written = case.co("dev-9", &writes, text);
        assert_eq!(
            written.out,
            format!("{task}/A: its summary stands.\n"),
            "{}",
            written.err
        );
    }
    let read = case.co("dev-10", &["summary", task, "A"], "");
    assert!(
        read.out.starts_with(&format!("{task}/A, dev-9 at "))
            && read.out.ends_with(":\nThe lock is in.\n"),
        "{}{}",
        read.out,
        read.err
    );
    let joins = case.co("dev-10", &["take", task, "B", "--joins", "A"], "");
    assert!(
        joins.err.contains("nothing joins its request"),
        "{}",
        joins.err
    );
}

/// Break: hand over a row that its design left one piece without a word of that.
#[test]
fn a_take_shows_the_design_that_left_its_row_one_piece() {
    let case = Case::new();
    let _post = case.daemon();
    case.hire("dev-9", "developer");
    fs::write(case.path("plan.md"), PLAN).expect("a plan");
    let design = "https://github.com/acme/designs/pull/7";
    let of = PrRow {
        url: pull(design).into(),
        row: "A".to_owned(),
        beside: Vec::new(),
    };
    let seat = PrTagged {
        url: pull(design).into(),
        importance: Designs::seat("architect"),
        groups: vec![vec!["architect".to_owned()]],
        holds: ScopePlaces::default(),
        without: Vec::new(),
    };
    let merged = PrSettled {
        url: pull(design).into(),
        state: PrState::Merged,
    };
    let whole = RowsDesigned {
        rows: Vec::new(),
        of: "A".to_owned(),
        url: pull(design),
        commit: "d".repeat(40).parse().expect("a commit"),
    };
    let events = [
        linked(design),
        of.into(),
        seat.into(),
        merged.into(),
        whole.into(),
    ];
    for body in events {
        let by = session("local_team-lead");
        let written = case.folder.append(&case.task, &by, body, None);
        written.expect("an event");
    }
    let ran = case.co("dev-9", &["take", &case.task, "A"], "");
    assert_eq!(ran.code, Some(0), "{}", ran.err);
    let told = format!(
        "\n{}/A has a design, which leaves it one piece: ",
        case.task
    );
    assert!(
        ran.out.contains(&told) && ran.out.contains(design),
        "{}",
        ran.out
    );
}
