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
const ANSWER: &str = "first = \"Core\"\nbeside = \"Fee and Docs\"\ntests = \"the peer, as Fee is written\"\n";
/// Another one.
const SECOND: &str =
    "first = \"Core\"\nbeside = \"Docs, then Menu\"\ntests = \"dev-1\"\n";

/// A desk whose task has [`ROWS`] as its plan, with the question on.
struct Split(Desk);

impl Split {
    fn new() -> Split {
        let split = Split(Desk::new());
        split.0.routes("asks_split = false", "asks_split = true");
        split.0.plans(&plan(&ROWS));
        split
    }

    /// What `co plan` that writes `text`, with the answer `split` where there is one, prints, or why it is refused.
    fn runs(&self, text: &str, split: Option<&str>) -> Result<String, String> {
        let (body, base) = (
            self.0.saved("body.md", text),
            self.0.saved("base.md", &self.0.plan()),
        );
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
        self.0
            .runs("team-lead", &args)
            .map_err(|why| why.to_string())
    }

    /// Why `co plan` as [`Split::runs`] has it is refused.
    fn plan(&self, text: &str, split: Option<&str>) -> Option<String> {
        self.runs(text, split).err()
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
        (
            "| `docs.md` | 1 | open |",
            "| `docs.md` | 1 | held (until run 128) |",
        ),
        (
            "| `docs.md` | 1 | held (until run 128) |",
            "| `docs.md` | 1 | dropped |",
        ),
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
        (
            "| Fee: its part | free (developer) |",
            "| Fee: its part | dev-1 |",
        ),
    ] {
        assert!(was.contains(from), "{from}");
        split.refused(&was.replace(from, to), None);
    }
}

/// Breaks: take an answer of blanks, one that leaves a part out, or a word in place of the three; take the one of the write before, also with other blanks round it; or hold it against
/// the write that follows a refused one.
#[test]
fn an_empty_answer_and_the_one_of_the_last_write_are_refused() {
    let split = Split::new();
    let more = plan(&[&ROWS[..], &[MENU]].concat());
    for part in [
        "\"Core\"",
        "\"Fee and Docs\"",
        "\"the peer, as Fee is written\"",
    ] {
        split.refused(&more, Some(&ANSWER.replace(part, "\" \"")));
    }
    split.refused(&more, Some("first = \"Core\"\nbeside = \"Fee and Docs\"\n"));
    for answer in [" \n", "ok"] {
        split.refused(&more, Some(answer));
    }
    split.writes(&more, Some(ANSWER));

    let less = more.replace("| `fee.rs` | 3 |", "| `fee.rs` | 2 |");
    split.refused(&less, Some(ANSWER));
    split.refused(&less, Some(&format!("\n{ANSWER}  \n")));
    // A write that asked nothing stands between, and the answer before it is still the last one.
    let words = more.replace("Docs: its part", "Docs: its other part");
    split.writes(&words, None);
    split.refused(
        &words.replace("| `fee.rs` | 3 |", "| `fee.rs` | 2 |"),
        Some(ANSWER),
    );
    split.writes(&less, Some(SECOND));
}

/// Breaks: keep the answer in no log; or show the first one, or none once a write that asks nothing came after.
#[test]
fn the_last_answer_stands_on_the_task_s_screen() {
    let split = Split::new();
    let more = plan(&[&ROWS[..], &[MENU]].concat());
    split.writes(&more, Some(ANSWER));
    let first = "- First: Core\n- Side by side: Fee and Docs\n- Tests: the peer, as Fee is written\n";
    assert!(split.0.shown().contains(first), "{}", split.0.shown());
    let waits = more.replace(
        MENU,
        &MENU.replace("(developer) |  |", "(developer) | Docs |"),
    );
    split.writes(&waits, Some(SECOND));
    split.writes(&waits.replace("Fee: its part", "Fee: its other part"), None);
    let shown = split.0.shown();
    let second = "- First: Core\n- Side by side: Docs, then Menu\n- Tests: dev-1\n";
    assert!(shown.contains(second) && !shown.contains(first), "{shown}");
}

/// Break: hold the plan's text alone against the patterns of a credential, and the answer carries one into the log.
#[test]
fn an_answer_with_a_credential_is_refused_and_kept_nowhere() {
    let split = Split::new();
    let before = (split.0.plan(), split.0.shown());
    let secret = format!("AKIA{}", "B".repeat(16));
    let more = plan(&[&ROWS[..], &[MENU]].concat());
    let why = split.plan(&more, Some(&ANSWER.replace("Core", &secret)));
    let why = why.expect("a refusal");
    assert!(
        why.contains("a credential") && !why.contains(&secret),
        "{why}"
    );
    assert_eq!((split.0.plan(), split.0.shown()), before);
}

/// Breaks: leave out what a waiting row needs, before the answer or at a save that came with one; or ask it again at a
/// save that opens no row.
#[test]
fn a_new_row_that_waits_for_an_open_one_is_asked_what_it_needs_from_it() {
    let split = Split::new();
    let waits = MENU.replace("(developer) |  |", "(developer) | Core |");
    let more = plan(&[&ROWS[..], &[&waits]].concat());
    let asks = "`Menu` waits for `Core`. What does it need from it: a type, a trait, an endpoint?";
    let why = split.plan(&more, None).expect("a refusal");
    assert_eq!(why.matches("What does it need from it").count(), 1, "{why}");
    assert!(why.contains(asks), "{why}");
    let printed = split.runs(&more, Some(ANSWER)).expect("a saved plan");
    assert_eq!(printed.matches(asks).count(), 1, "{printed}");
    let words = split.runs(
        &more.replace("Docs: its part", "Docs: its other part"),
        None,
    );
    assert!(
        !words
            .expect("a saved plan")
            .contains("What does it need from it")
    );
}

/// Breaks: let a new row's text name an open row that it comes after and its `after` cell leave it out, unasked; or ask it of
/// a row whose cell names it, or of a word that is no open row.
#[test]
fn a_new_row_that_says_it_comes_after_an_open_one_is_asked_for_its_after_cell() {
    let split = Split::new();
    let says = MENU.replace(
        "its part",
        "its part, once Core has merged and after Christmas",
    );
    let asks = "The text of `Menu` says that it comes after `Core`, which is open";
    let more = plan(&[&ROWS[..], &[&says]].concat());
    let why = split.plan(&more, None).expect("a refusal");
    assert_eq!(why.matches("says that it comes after").count(), 1, "{why}");
    assert!(why.contains(asks), "{why}");
    let cell = more.replace(
        "Christmas | free (developer) |  |",
        "Christmas | free (developer) | Core |",
    );
    let why = split.plan(&cell, None).expect("a refusal");
    assert!(!why.contains("says that it comes after"), "{why}");
}

/// An open row of another task, and a new one that asks for much the same.
const COUNTER: &str = "| Counter: the porter counts the letters that come in by hour, day and street, and writes the number on the board in the hall | free (developer) |  | `letters.rs` | 2 | open |\n";
const BOARD: &str = "| Board: a board in the hall shows the number of letters that the porter counts by hour, day and street | free (developer) |  | `letters.rs` | 2 | open |\n";
/// [`ANSWER`], and what sets the new row apart.
const APART: &str = "first = \"Core\"\nbeside = \"Fee and Docs\"\ntests = \"the peer, as Fee is written\"\nnear = \"Counter owns the count\"\n";

/// Breaks: look in the plan's own rows alone; take an answer that says nothing of the near row, or a blank one; or keep
/// what it says in no log.
#[test]
fn a_new_row_near_an_open_one_says_what_differs() {
    let split = Split::new();
    split.0.beside("T-0004", &plan(&[COUNTER]));
    let more = plan(&[&ROWS[..], &[BOARD]].concat());
    let near = "- `Board` asks for much the same as:\n  - T-0004/Counter: The porter counts the letters that come in by \
                hour, day and street, and writes the number on the board in the hall (both own `letters.rs`)\n";
    let blank = format!("{ANSWER}near = \" \"\n");
    for answer in [None, Some(ANSWER), Some(blank.as_str())] {
        split.refused(&more, answer);
        let why = split.plan(&more, answer).expect("a refusal");
        assert!(why.contains(near) && why.contains("\nnear = "), "{why}");
    }
    split.writes(&more, Some(APART));
    let shown = split.0.shown();
    assert!(
        shown.contains("- Near rows: Counter owns the count\n"),
        "{shown}"
    );
}

/// Breaks: hold a row against those of the same write no more; or name such a pair twice.
#[test]
fn two_near_rows_of_one_write_are_named_once() {
    let split = Split::new();
    let why = split.plan(&plan(&[&ROWS[..], &[COUNTER, BOARD]].concat()), None);
    let why = why.expect("a refusal");
    assert_eq!(why.matches("asks for much the same as").count(), 1, "{why}");
    let own = format!(
        "- `Counter` asks for much the same as:\n  - {}/Board: ",
        split.0.task()
    );
    assert!(why.contains(&own), "{why}");
}

/// Break: hold each row of a write against the later ones alone, and a short row is not told of the long one before it, which
/// is not near to it.
#[test]
fn a_short_row_is_near_a_long_one_of_the_same_write() {
    let split = Split::new();
    let long = COUNTER.replace(
        " | free",
        ". A lamp burns in the cellar until morning. Bread is baked twice on market days and sold warm at the back door. The \
         gardener waters roses, trims hedges, sweeps leaves and mends the broken fence behind the old stable. Guests hang \
         coats beside the mirror, leave umbrellas near the stairs and sign their names in a blue book | free",
    );
    let why = split.plan(&plan(&[&ROWS[..], &[&long, BOARD]].concat()), None);
    let why = why.expect("a refusal");
    assert!(!why.contains("- `Counter` asks"), "{why}");
    let own = format!(
        "- `Board` asks for much the same as:\n  - {}/Counter: ",
        split.0.task()
    );
    assert!(why.contains(&own), "{why}");
}

/// Breaks: ask of a row that stood already; name one that is over; or show a row of a task whose texts stay with its members.
#[test]
fn only_a_new_row_and_only_open_ones_that_all_may_read_are_held_together() {
    let split = Split::new();
    split
        .0
        .beside("T-0004", &plan(&[&COUNTER.replace("| open |", "| done |")]));
    split.0.beside("T-0008", &plan(&[COUNTER]));
    let more = plan(&[&ROWS[..], &[BOARD]].concat());
    let why = split.plan(&more, None).expect("a refusal");
    assert!(!why.contains("near") && !why.contains("Counter"), "{why}");
    split.writes(&more, Some(ANSWER));
    split.0.beside("T-0010", &plan(&[COUNTER]));
    split.writes(
        &more.replace("| `letters.rs` | 2 |", "| `letters.rs` | 1 |"),
        Some(SECOND),
    );
}
