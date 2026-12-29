//! The steps of a plan's rows, as `steps.jsonl` holds them.

use std::{
    fs,
    slice,
};

use co_core::{
    Body,
    Finished,
    Found,
    LookEnded,
    PrRow,
    PrSettled,
    PrState,
};
use co_fixtures::{
    pr,
    tasks::{
        TaskFolder,
        linked,
        pull,
        session,
    },
};
use co_store::{
    Requested,
    RowState,
    Stood,
    steps::{
        GivenSteps,
        RowSteps,
        StepRow,
        StepText,
        Steps,
        StepsError,
    },
    task::Tasks as _,
};
use jiff::SignedDuration;

use crate::stage::requests;

/// Before each event of the folder, unless a test moves its clock.
const AT: &str = "2026-12-17T09:00:00+00:00";

fn line(row: &str, body: &str) -> String {
    format!(r#"{{"at":"{AT}","session":"local_a","row":"{row}",{body}}}"#)
}

/// Breaks: fail on a kind or a longer step of a later version, or on a line cut short; or give one row the steps of another.
#[test]
fn the_steps_of_a_row_are_its_last_list_with_the_marks_of_the_steps_that_stayed() {
    let folder = TaskFolder::open();
    let task = folder.create("Menu", &session("local_manager")).id;
    let file = folder.root().join(&task).join("steps.jsonl");
    let lines = [
        line(
            "Menu",
            r#""kind":"written","steps":["draw it","print it","see it"]"#,
        ),
        line("Menu", r#""kind":"done","step":"draw it""#),
        line("Menu", r#""kind":"done","step":"print it""#),
        line(
            "Fee",
            &format!(r#""kind":"written","steps":["{}"]"#, "x".repeat(201)),
        ),
        line("Menu", r#""kind":"of_a_later_co","weight":3"#),
        line(
            "Menu",
            r#""kind":"written","steps":["price it","draw it","see it"]"#,
        ),
    ];
    fs::write(&file, format!("{}\n{{\"at\":", lines.join("\n"))).expect("the steps");

    let rows = RowSteps::of(folder.store().reading().as_ref(), &task).expect("they read");
    let menu = rows.of_row("Menu").expect("its steps");
    let stand: Vec<(String, bool)> = menu
        .iter()
        .map(|step| (step.text.to_string(), step.mark.is_some()))
        .collect();
    let step = |text: &str, done| (text.to_owned(), done);
    assert_eq!(
        stand,
        [
            step("price it", false),
            step("draw it", true),
            step("see it", false)
        ]
    );
    assert_eq!(
        (menu.to_string().as_str(), menu.done(), menu.all()),
        ("1 of 3", 1, 3)
    );
    assert_eq!(
        rows.of_row("Fee").map(ToString::to_string).as_deref(),
        Some("0 of 1")
    );
    assert_eq!(rows.of_row("Till"), None);

    fs::write(&file, "no row\n").expect("the steps");
    let error =
        RowSteps::of(folder.store().reading().as_ref(), &task).expect_err("no row");
    assert!(
        matches!(error, StepsError::Unread { line: 1, .. }),
        "{error}"
    );
}

/// Breaks: take two steps with one text, or a step of any length.
#[test]
fn a_list_has_a_step_for_each_line_and_each_once() {
    let GivenSteps::List(list) = "- draw it\n\n  print it\n".parse().expect("a list")
    else {
        panic!("a list");
    };
    let steps: Vec<String> = list.iter().map(ToString::to_string).collect();
    assert_eq!(steps, ["draw it", "print it"]);
    let twice = "draw it\n- draw it"
        .parse::<GivenSteps>()
        .expect_err("one step twice");
    assert_eq!(twice.to_string(), "two steps say the same: draw it");
    assert!("x".repeat(200).parse::<GivenSteps>().is_ok());
    assert!("x".repeat(201).parse::<GivenSteps>().is_err());
}

/// A draft leaves something to write while a step of its member's own before the merge is open. Breaks: count a step behind
/// the merge, or the look at it live; or take a row without steps for one that has done them.
#[test]
fn a_draft_is_written_until_the_steps_before_its_merge_are_done() {
    let folder = TaskFolder::open();
    let task = folder.create("Menu", &session("local_manager")).id;
    let file = folder.root().join(&task).join("steps.jsonl");
    let draft = requests(&[Requested::Draft]);
    let writes_by = |steps: Option<&Steps>| {
        Stood::of(&RowState::Taken("ada"), &draft, steps, None).writes(&draft, steps)
    };
    let writes = |steps: &str, done: &[&str]| {
        let mut lines = vec![line(
            "Menu",
            &format!(r#""kind":"written","steps":[{steps}]"#),
        )];
        lines.extend(
            done.iter()
                .map(|step| line("Menu", &format!(r#""kind":"done","step":"{step}""#))),
        );
        fs::write(&file, format!("{}\n", lines.join("\n"))).expect("the steps");
        let rows =
            RowSteps::of(folder.store().reading().as_ref(), &task).expect("they read");
        writes_by(rows.of_row("Menu"))
    };
    let whole = r#""draw it","request: the page","merged: the page","print it","live: a guest pays""#;
    assert!(writes(whole, &[]));
    assert!(!writes(whole, &["draw it"]));
    assert!(writes(r#""draw it","see it""#, &[]));
    assert!(!writes(r#""draw it","see it""#, &["draw it"]));
    assert!(writes_by(None));
}

/// A task whose row `Menu` is built in steps that `co` marks by itself.
struct Seen {
    folder: TaskFolder,
    task: String,
}

impl Seen {
    fn new() -> Seen {
        let folder = TaskFolder::open();
        let task = folder.create("Menu", &session("local_manager")).id;
        let seen = Seen { folder, task };
        let steps = r#""kind":"written","steps":["draw it","Request: the page","merged: the page","request: the reader","merged: the reader","look again","live: a guest reads it"]"#;
        seen.write(&[line("Menu", steps)]);
        seen
    }

    /// Writes `lines` as the whole file of the steps.
    fn write(&self, lines: &[String]) {
        let file = self.folder.root().join(&self.task).join("steps.jsonl");
        fs::write(file, format!("{}\n", lines.join("\n"))).expect("the steps");
    }

    /// The steps once `body` is written: `x` for a done one, `.` for an open one.
    #[track_caller]
    fn after(&self, body: impl Into<Body>) -> String {
        let written =
            self.folder
                .append(&self.task, &session("local_a"), body.into(), None);
        written.expect("an event");
        self.stand()
    }

    #[track_caller]
    fn stand(&self) -> String {
        let rows = RowSteps::of(self.folder.store().reading().as_ref(), &self.task)
            .expect("they read");
        let menu = rows.of_row("Menu").expect("its steps");
        let mark = |done| if done { 'x' } else { '.' };
        menu.iter().map(|step| mark(step.mark.is_some())).collect()
    }

    /// The same once the request `url` is linked for `row`.
    #[track_caller]
    fn links(&self, url: &str, row: &str) -> String {
        self.after(linked(url));
        self.after(PrRow {
            url: pull(url).into(),
            row: row.to_owned(),
            beside: Vec::new(),
        })
    }

    #[track_caller]
    fn settles(&self, url: &str, state: PrState) -> String {
        self.after(PrSettled {
            url: pull(url).into(),
            state,
        })
    }

    #[track_caller]
    fn ends(&self, seen: Option<&str>) -> String {
        self.after(Finished {
            row: "Menu".to_owned(),
            results: vec![pr!(9).to_owned()],
            dropped: None,
            seen: seen.map(str::to_owned),
            parts: Vec::new(),
            met: Vec::new(),
            beside: None,
        })
    }
}

/// Breaks: count the request of another row, or a closed one; mark every such step with the first merge, or a merge that
/// has not come with a later request; leave a member's step before it open; or take an end that nobody saw live.
#[test]
fn co_marks_the_steps_it_sees_and_a_member_s_before_them() {
    let seen = Seen::new();
    assert_eq!(seen.links(pr!(8), "Fee"), ".......");
    assert_eq!(seen.settles(pr!(8), PrState::Merged), ".......");
    assert_eq!(seen.links(pr!(9), "Menu"), "xx.....");
    assert_eq!(seen.links(pr!(10), "Menu"), "xx.x...");
    assert_eq!(seen.settles(pr!(10), PrState::Closed), "xx.....");
    assert_eq!(seen.settles(pr!(9), PrState::Merged), "xxx....");
    assert_eq!(seen.links(pr!(11), "Menu"), "xxxx...");
    assert_eq!(seen.settles(pr!(11), PrState::Merged), "xxxxx..");
    assert_eq!(seen.ends(None), "xxxxx..");
    assert_eq!(seen.ends(Some("the page: it opens")), "xxxxxxx");
}

/// Breaks: leave the live step of a row that is done at its merge open once a look saw it work; mark it by a look that saw
/// it fail; or count the look that ends its row twice.
#[test]
fn a_look_that_works_marks_the_live_step_once() {
    let looked = |found| LookEnded {
        row: "Menu".to_owned(),
        found,
        shown: Vec::new(),
        unsaid: Vec::new(),
    };
    let seen = Seen::new();
    let written =
        r#""kind":"written","steps":["live: a guest reads it","live: a second guest"]"#;
    seen.write(&[line("Menu", written)]);
    assert_eq!(seen.ends(None), "..");
    assert_eq!(seen.after(looked(Found::Fails("it is empty".into()))), "..");
    assert_eq!(
        seen.after(looked(Found::Works("a guest read".into()))),
        "x."
    );

    let seen = Seen::new();
    seen.write(&[line("Menu", written)]);
    seen.after(looked(Found::Works("a guest read".into())));
    assert_eq!(seen.ends(Some("a guest read")), "x.");
}

/// Breaks: count a request that was over before the first list, or from when the last one was written; pass over one that
/// was open then; give a request's merge to a step that a member marked, or the next one no merge.
#[test]
fn a_request_that_was_over_before_the_first_list_marks_no_step() {
    let seen = Seen::new();
    for (url, state) in [(pr!(7), PrState::Merged), (pr!(8), PrState::Merged)] {
        seen.links(url, "Menu");
        seen.settles(url, state);
    }
    seen.links(pr!(9), "Menu");
    let list = |at: &str, steps: &str| {
        format!(
            r#"{{"at":"{at}","session":"local_a","row":"Menu","kind":"written","steps":[{steps}]}}"#
        )
    };
    let steps = r#""merged: the page","merged: the reader","merged: the bill","live: a guest pays""#;
    let first = list("2026-12-17T11:00:00+00:00", steps);
    seen.write(slice::from_ref(&first));
    assert_eq!(seen.stand(), "....");
    let by_hand = line("Menu", r#""kind":"done","step":"merged: the page""#);
    let again = list("2026-12-17T14:00:00+00:00", steps);
    seen.write(&[first, by_hand, again]);
    assert_eq!(seen.stand(), "x...");
    seen.folder.clock().pass(SignedDuration::from_hours(3));
    assert_eq!(seen.settles(pr!(9), PrState::Merged), "xx..");
}

/// Breaks: mark a step that names a request with another one, or with one that is over since before the list alone; or
/// give the named one to another step too.
#[test]
fn a_step_that_names_its_request_waits_for_that_one() {
    let seen = Seen::new();
    let steps = format!(
        r#""kind":"written","steps":["merged: the page {}","merged: the reader","merged: the bill"]"#,
        pr!(10)
    );
    seen.write(&[line("Menu", &steps)]);
    for url in [pr!(9), pr!(10), pr!(11)] {
        seen.links(url, "Menu");
    }
    assert_eq!(seen.settles(pr!(9), PrState::Merged), ".x.");
    assert_eq!(seen.settles(pr!(10), PrState::Merged), "xx.");
    seen.write(&[line("Menu", &steps).replace(AT, "2026-12-17T11:00:00+00:00")]);
    assert_eq!(seen.stand(), "x..");
}

/// Breaks: count the look from before the live step was opened again; open a member's own steps with it; pass over the look
/// that came after; or forget the opening with a new list, or with the row's new name.
#[test]
fn a_live_step_that_was_opened_again_waits_for_a_later_look() {
    let seen = Seen::new();
    assert_eq!(seen.ends(Some("the page: it opens")), "xxxxxxx");
    let written = r#""kind":"written","steps":["draw it","live: a guest reads it"]"#;
    let opened = line(
        "Menu",
        r#""kind":"reopened","step":"live: a guest reads it""#,
    );
    let opened = opened.replace(AT, "2026-12-17T12:00:00+00:00");
    let list = [line("Menu", written), opened, line("Menu", written)];
    seen.write(&list);
    assert_eq!(seen.stand(), "x.");

    let from = format!("{}/Menu", seen.task).parse().expect("a row");
    let store = seen.folder.store();
    let held = RowSteps::of(store.reading().as_ref(), &seen.task).expect("they read");
    let menu = held.of_row("Menu").expect("steps");
    let moved =
        StepRow::moved(AT.parse().expect("a time"), "local_b", "Card", &from, menu);
    store
        .write(|write| write.add_task_rows(&seen.task, &moved, "steps"))
        .expect("a write");
    let card = || {
        let rows = RowSteps::of(store.reading().as_ref(), &seen.task).expect("they read");
        rows.of_row("Card").map(ToString::to_string)
    };
    assert_eq!(card().as_deref(), Some("1 of 2"));

    seen.folder.clock().pass(SignedDuration::from_hours(6));
    assert_eq!(seen.ends(Some("the page: a guest read it")), "xx");
    assert_eq!(card().as_deref(), Some("2 of 2"));
}

/// Breaks: lose a mark with the move, or who set it; forget the requests of the row's old name; count one that both
/// names have twice; or let a later list forget where the row came from.
#[test]
fn a_row_that_moved_keeps_its_steps_and_what_co_saw_of_it() {
    let seen = Seen::new();
    seen.links(pr!(9), "Menu");
    seen.settles(pr!(9), PrState::Merged);
    let other = seen.folder.create("Till", &session("local_manager")).id;
    let from = format!("{}/Menu", seen.task).parse().expect("a row");
    let store = seen.folder.store();
    let drawn = "draw it".parse().expect("a step");
    let mark = StepRow::done(AT.parse().expect("a time"), "local_c", "Menu", &drawn);
    store
        .write(|write| write.add_task_rows(&seen.task, slice::from_ref(&mark), "steps"))
        .expect("a mark");
    let held = store.steps(&seen.task).expect("they read");
    let lines = StepRow::moved(
        AT.parse().expect("a time"),
        "local_b",
        "Card",
        &from,
        held.of_row("Menu").expect("steps"),
    );
    let write = |lines: &[StepRow]| {
        store
            .write(|write| write.add_task_rows(&other, lines, "steps"))
            .expect("a write")
    };
    write(&lines);
    let card = || {
        let rows = RowSteps::of(store.reading().as_ref(), &other).expect("they read");
        let steps = rows.of_row("Card").expect("its steps").clone();
        steps
            .iter()
            .map(|step| if step.mark.is_some() { 'x' } else { '.' })
            .collect::<String>()
    };
    assert_eq!(card(), "xxx....");
    let rows = RowSteps::of(store.reading().as_ref(), &other).expect("they read");
    let drawn = rows
        .of_row("Card")
        .and_then(|steps| steps.numbered(1)?.mark.clone());
    assert_eq!(drawn.map(|mark| mark.session).as_deref(), Some("local_c"));

    for body in [
        linked(pr!(9)),
        PrRow {
            url: pull(pr!(9)).into(),
            row: "Card".to_owned(),
            beside: Vec::new(),
        }
        .into(),
    ] {
        seen.folder
            .append(&other, &session("local_a"), body, None)
            .expect("an event");
    }
    assert_eq!(card(), "xxx....");
    let GivenSteps::List(anew) =
        "request: the page\nmerged: the page\nlive: a guest pays"
            .parse()
            .expect("a list")
    else {
        panic!("a list");
    };
    write(&[StepRow::written(
        AT.parse().expect("a time"),
        "local_b",
        "Card",
        anew,
    )]);
    assert_eq!(card(), "xx.");
}

/// Break: hide the steps of a whole task because a task that one of its rows came from does not load.
#[test]
fn a_row_from_a_task_that_does_not_load_keeps_its_steps() {
    let folder = TaskFolder::open();
    let task = folder.create("Menu", &session("local_manager")).id;
    let lines = [
        line(
            "Menu",
            r#""kind":"written","steps":["draw it"],"was":["T-0999/Page"]"#,
        ),
        line("Menu", r#""kind":"done","step":"draw it""#),
        line("Fee", r#""kind":"written","steps":["count it"]"#),
    ];
    let file = folder.root().join(&task).join("steps.jsonl");
    fs::write(file, format!("{}\n", lines.join("\n"))).expect("the steps");
    let rows = RowSteps::of(folder.store().reading().as_ref(), &task).expect("they read");
    let of = |row| rows.of_row(row).map(ToString::to_string);
    assert_eq!(
        (of("Menu").as_deref(), of("Fee").as_deref()),
        (Some("1 of 1"), Some("0 of 1"))
    );
}

/// Breaks: take a limit, a rate, a date or the moment between two events for a time that has to pass; or miss one.
#[test]
fn a_step_that_lasts_names_its_time() {
    for (text, span) in [
        (
            "live: programs and processor an hour before and after",
            Some("an hour"),
        ),
        (
            "live: the same half hour again, with the seconds",
            Some("the same half hour"),
        ),
        ("Live: two days, two numbers, no hand", Some("two days")),
        (
            "live: ten minutes with one page open cost under 3 %",
            Some("ten minutes"),
        ),
        (
            "live: under 3 % of a core over ten minutes, before 38 %",
            Some("ten minutes"),
        ),
        ("live: the day's count is below 90", Some("the day's")),
        ("Count the same ten starts again a day later", Some("a day")),
        (
            "live: the first hour of a new version is told",
            Some("the first hour"),
        ),
        ("live: it answers within an hour", None),
        ("live: the walk costs under a second an hour", None),
        ("live: a version serves in ten minutes", None),
        (
            "live: the second member is asked ten minutes after the first",
            None,
        ),
        ("live: a run passed for the commit of the day", None),
        ("the limit is two hours; live: a run passed", None),
        ("live: a guest reads it", None),
    ] {
        let step: StepText = text.parse().expect("a step");
        assert_eq!(step.lasts(), span, "{text}");
    }
}
