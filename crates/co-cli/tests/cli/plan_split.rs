//! The question about the split of the work that a write of a plan's rows answers: which writes it is asked of, which
//! answers it takes and where the last one stands.

use std::fs;

use crate::held_but::Case;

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

/// [`Case`] with [`ROWS`] as its task's plan.
struct Split(Case);

impl Split {
    fn new() -> Split {
        let split = Split(Case::new());
        fs::write(split.0.folder.root().join(&split.0.task).join("plan.md"), plan(&ROWS)).expect("a plan");
        split
    }

    fn stands(&self) -> String {
        self.0.folder.file(&self.0.task, "plan.md")
    }

    /// `co plan` that writes `text`, with the answer `split` where there is one.
    fn args(&self, text: &str, split: Option<&str>) -> Vec<String> {
        let file = |name: &str, text: &str| {
            let path = self.0.home.path().join(name);
            fs::write(&path, text).expect("a file");
            path.display().to_string()
        };
        let mut args = ["plan", &self.0.task, "plan.md", "--body-file"]
            .map(str::to_owned)
            .to_vec();
        args.extend([
            file("plan.md", text),
            "--base-file".to_owned(),
            file("base.md", &self.stands()),
        ]);
        args.extend(
            split
                .into_iter()
                .flat_map(|split| ["--split-file".to_owned(), file("split.md", split)]),
        );
        args
    }

    #[track_caller]
    fn writes(&self, text: &str, split: Option<&str>) {
        let args = self.args(text, split);
        self.0
            .co("team-lead", &args.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(self.stands(), text);
    }

    /// The write is refused and leaves the plan as it stood: why.
    #[track_caller]
    fn refused(&self, text: &str, split: Option<&str>) -> String {
        let (before, args) = (self.stands(), self.args(text, split));
        let why = self
            .0
            .refused("team-lead", &args.iter().map(String::as_str).collect::<Vec<_>>());
        assert_eq!(self.stands(), before, "{why}");
        assert!(why.contains("--split-file"), "{why}");
        why
    }

    fn shown(&self) -> String {
        self.0.co("manager", &["task", "show", &self.0.task])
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
        split.writes(&split.stands().replace(was, now), None);
    }
    split.writes(&(split.stands() + "\nA word on the whole plan.\n"), None);
}

/// Breaks: ask of new rows alone; or compare one of these cells no more.
#[test]
fn each_change_of_how_the_work_is_split_asks() {
    let split = Split::new();
    let was = split.stands();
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
    assert!(split.shown().contains(ANSWER), "{}", split.shown());
    let second = "Menu waits for Docs now, since both own one file.";
    let waits = more.replace(MENU, &MENU.replace("(developer) |  |", "(developer) | Docs |"));
    split.writes(&waits, Some(second));
    split.writes(&waits.replace("Fee: its part", "Fee: its other part"), None);
    let shown = split.shown();
    assert!(shown.contains(second) && !shown.contains(ANSWER), "{shown}");
}
