//! The question about the split of the work that a write of a plan's rows answers: which writes it is asked of, which
//! answers it takes and where the last one stands.

use crate::company::Desk;

/// The head of a plan's rows.
const HEAD: &str = "| task | owner | after | files it owns | points | state |\n|---|---|---|---|---|---|\n";
const ROWS: [&str; 4] = [
    "| Core: the shared part | free (developer) |  | `core.rs` | 2 | open |\n",
    "| Fee: its part | free (developer) | Core | `fee.rs` | 3 | open |\n",
    "| Page: its part | free (developer) | Fee | `page.rs` | 1 | open |\n",
    "| Docs: its part | free (developer) |  | `docs.md` | 1 | open |\n",
];
/// A row that the plan has not yet.
const MENU: &str = "| Menu: its part | free (developer) |  | `docs.md` | 1 | open |\n";
const ANSWER: &str = "Core comes first; Fee and Docs then run side by side, and the peer tests Fee as it is written.";

/// A desk whose task has [`ROWS`] as its plan, with the question on.
struct Split(Desk);

impl Split {
    fn new() -> Split {
        let split = Split(Desk::new());
        split.0.routes("asks_split = false", "asks_split = true");
        split.0.plans(&plan(&ROWS));
        split
    }

    /// `co plan` that writes `text`, with the answer `split` where there is one: why it is refused.
    fn plan(&self, text: &str, split: Option<&str>) -> Option<String> {
        let (body, base) = (self.0.saved("body.md", text), self.0.saved("base.md", &self.0.plan()));
        let mut args = vec![
            "plan",
            self.0.task(),
            "plan.md",
            "--body-file",
            &body,
            "--base-file",
            &base,
        ];
        let split = split.map(|split| self.0.saved("split.md", split));
        args.extend(split.iter().flat_map(|split| ["--split-file", split]));
        self.0.runs("team-lead", &args).err().map(|why| why.to_string())
    }

    #[track_caller]
    fn writes(&self, text: &str, split: Option<&str>) {
        assert_eq!(self.plan(text, split), None);
        assert_eq!(self.0.plan(), text);
    }

    /// The write is refused and leaves the plan as it stood.
    #[track_caller]
    fn refused(&self, text: &str, split: Option<&str>) {
        let before = self.0.plan();
        let why = self.plan(text, split).expect("a refusal");
        assert!(why.contains("--split-file"), "{why}");
        assert_eq!(self.0.plan(), before);
    }
}

/// The plan of `rows`.
fn plan(rows: &[&str]) -> String {
    format!("{HEAD}{}", rows.concat())
}

/// Break: write the row and ask afterwards.
#[test]
fn a_new_row_without_an_answer_writes_nothing() {
    let split = Split::new();
    let more = plan(&[&ROWS[..], &[MENU]].concat());
    split.refused(&more, None);
    split.writes(&more, Some(ANSWER));
}

/// Break: ask at each write, and members learn to answer without a look.
#[test]
fn words_a_hold_and_a_drop_ask_nothing() {
    let split = Split::new();
    for (was, now) in [
        ("Docs: its part", "Docs: its other part"),
        ("| `docs.md` | 1 | open |", "| `docs.md` | 1 | held (next week) |"),
        ("| `docs.md` | 1 | held (next week) |", "| `docs.md` | 1 | dropped |"),
    ] {
        split.writes(&split.0.plan().replace(was, now), None);
    }
    split.writes(&(split.0.plan() + "\nA word on the whole plan.\n"), None);
}

/// Breaks: ask of new rows alone; or compare one of these cells no more.
#[test]
fn each_change_of_how_the_work_is_split_asks() {
    let split = Split::new();
    let was = split.0.plan();
    for (from, to) in [
        ("| Core | `fee.rs` |", "|  | `fee.rs` |"),
        ("| `fee.rs` | 3 |", "| `fee.rs` | 2 |"),
        ("| `fee.rs` |", "| `fee.rs`, `core.rs` |"),
        ("| Fee: its part | free (developer) |", "| Fee: its part | dev-1 |"),
    ] {
        assert!(was.contains(from), "{from}");
        split.refused(&was.replace(from, to), None);
    }
}

/// Breaks: take an answer of blanks; take the one of the write before, also with other blanks round it; or hold it against
/// the write that follows a refused one.
#[test]
fn an_empty_answer_and_the_one_of_the_last_write_are_refused() {
    let split = Split::new();
    let more = plan(&[&ROWS[..], &[MENU]].concat());
    split.refused(&more, Some(" \n"));
    split.writes(&more, Some(ANSWER));

    let less = more.replace("| `fee.rs` | 3 |", "| `fee.rs` | 2 |");
    split.refused(&less, Some(ANSWER));
    split.refused(&less, Some(&format!("\n{ANSWER}  \n")));
    // A write that asked nothing stands between, and the answer before it is still the last one.
    let words = more.replace("Docs: its part", "Docs: its other part");
    split.writes(&words, None);
    split.refused(&words.replace("| `fee.rs` | 3 |", "| `fee.rs` | 2 |"), Some(ANSWER));
    split.writes(&less, Some("Fee is smaller now, so Page may begin sooner."));
}

/// Breaks: keep the answer in no log; or show the first one, or none once a write that asks nothing came after.
#[test]
fn the_last_answer_stands_on_the_task_s_screen() {
    let split = Split::new();
    let more = plan(&[&ROWS[..], &[MENU]].concat());
    split.writes(&more, Some(ANSWER));
    assert!(split.0.shown().contains(ANSWER), "{}", split.0.shown());
    let second = "Menu waits for Docs now, since both own one file.";
    let waits = more.replace(MENU, &MENU.replace("(developer) |  |", "(developer) | Docs |"));
    split.writes(&waits, Some(second));
    split.writes(&waits.replace("Fee: its part", "Fee: its other part"), None);
    let shown = split.0.shown();
    assert!(shown.contains(second) && !shown.contains(ANSWER), "{shown}");
}
