//! The steps of a plan's rows, as `steps.jsonl` holds them.

use std::fs;

use co_core::{Body, Finished, PrRow, PrSettled, PrState};
use co_fixtures::pr;
use co_fixtures::tasks::{TaskFolder, linked, pull, session};
use co_store::steps::{RowSteps, StepList, StepsError};

const AT: &str = "2026-12-25T20:00:00+00:00";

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
        line("Menu", r#""kind":"written","steps":["draw it","print it","see it"]"#),
        line("Menu", r#""kind":"done","step":"draw it""#),
        line("Menu", r#""kind":"done","step":"print it""#),
        line("Fee", &format!(r#""kind":"written","steps":["{}"]"#, "x".repeat(201))),
        line("Menu", r#""kind":"of_a_later_co","weight":3"#),
        line("Menu", r#""kind":"written","steps":["price it","draw it","see it"]"#),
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
        [step("price it", false), step("draw it", true), step("see it", false)]
    );
    assert_eq!((menu.to_string().as_str(), menu.done(), menu.all()), ("1 of 3", 1, 3));
    assert_eq!(rows.of_row("Fee").map(ToString::to_string).as_deref(), Some("0 of 1"));
    assert_eq!(rows.of_row("Till"), None);

    fs::write(&file, "no row\n").expect("the steps");
    let error = RowSteps::of(folder.store().reading().as_ref(), &task).expect_err("no row");
    assert!(matches!(error, StepsError::Unread { line: 1, .. }), "{error}");
}

/// Breaks: take two steps with one text, or a step of any length.
#[test]
fn a_list_has_a_step_for_each_line_and_each_once() {
    let list: StepList = "- draw it\n\n  print it\n".parse().expect("a list");
    let steps: Vec<String> = list.iter().map(ToString::to_string).collect();
    assert_eq!(steps, ["draw it", "print it"]);
    let twice = "draw it\n- draw it".parse::<StepList>().expect_err("one step twice");
    assert_eq!(twice.to_string(), "two steps say the same: draw it");
    assert!("x".repeat(200).parse::<StepList>().is_ok());
    assert!("x".repeat(201).parse::<StepList>().is_err());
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
        let steps = r#""kind":"written","steps":["draw it","Request: the page","merged: the page","request: the reader","merged: the reader","look again","live: a guest reads it"]"#;
        let file = folder.root().join(&task).join("steps.jsonl");
        fs::write(file, format!("{}\n", line("Menu", steps))).expect("the steps");
        Seen { folder, task }
    }

    /// The steps once `body` is written: `x` for a done one, `.` for an open one.
    #[track_caller]
    fn after(&self, body: impl Into<Body>) -> String {
        let written = self.folder.append(&self.task, &session("local_a"), body.into(), None);
        written.expect("an event");
        let rows = RowSteps::of(self.folder.store().reading().as_ref(), &self.task).expect("they read");
        let menu = rows.of_row("Menu").expect("its steps");
        let mark = |done| if done { 'x' } else { '.' };
        menu.iter().map(|step| mark(step.mark.is_some())).collect()
    }

    /// The same once the request `url` is linked for `row`.
    #[track_caller]
    fn links(&self, url: &str, row: &str) -> String {
        self.after(linked(url));
        self.after(PrRow {
            url: pull(url),
            row: row.to_owned(),
            beside: Vec::new(),
        })
    }

    #[track_caller]
    fn settles(&self, url: &str, state: PrState) -> String {
        self.after(PrSettled { url: pull(url), state })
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
