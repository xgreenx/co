//! `co plan steps`: the steps in which a row of a plan is built are written, marked and printed.

use crate::company::Desk;

const PLAN: &str = "# The plan\n\n| task | owner | after | points | state |\n|---|---|---|---|---|\n\
                    | Fee: what a sale costs | free (developer) |  | 3 | open |\n\
                    | Page: its part | dry-developer |  | 2 | open |\n\
                    | Sign: a word | dry-developer |  | 1 | open |\n";

/// A desk whose task has a free row and two of its developer.
struct Rows(Desk);

impl Rows {
    fn new() -> Rows {
        let desk = Desk::new();
        desk.plans(PLAN);
        Rows(desk)
    }

    /// `co plan steps <task>/<row> <args>` by `key`: what it printed without the row's name, or why it is refused.
    fn steps(&self, key: &str, row: &str, args: &[&str]) -> Result<String, String> {
        let row = format!("{}/{row}", self.0.task());
        let line = [&["plan", "steps", &row][..], args].concat();
        let told = self.0.runs(key, &line).map_err(|why| why.to_string())?;
        Ok(told.replacen(&format!("{row}: "), "", 1))
    }

    fn writes(&self, key: &str, row: &str, text: &str) -> Result<String, String> {
        let file = self.0.saved("steps.md", text);
        self.steps(key, row, &["--body-file", &file])
    }
}

/// Breaks: lose the mark of a step that stays, or say nothing of one that goes; or mark the step beside the one named.
#[test]
fn a_row_s_owner_writes_its_steps_and_marks_them() {
    let desk = Rows::new();
    let written = desk.writes("developer", "Page", "- draw it\n- print it\n- see it live\n");
    let open = "0 of 3 steps done\n1. open: draw it\n2. open: print it\n3. open: see it live\n";
    assert_eq!(written.as_deref(), Ok(open));
    let one = "1 of 3 steps done\n1. open: draw it\n2. done: print it\n3. open: see it live\n";
    assert_eq!(desk.steps("developer", "Page", &["--done", "2"]).as_deref(), Ok(one));
    let two = "2 of 3 steps done\n1. done: draw it\n2. done: print it\n3. open: see it live\n";
    assert_eq!(desk.steps("team-lead", "Page", &["--done", "1"]).as_deref(), Ok(two));
    assert_eq!(desk.steps("reviewer", "Page", &[]).as_deref(), Ok(two));

    let anew = desk.writes("team-lead", "Page", "draw it\nprint it in colour\nsee it live\n");
    let left = "1 of 3 steps done\n1. done: draw it\n2. open: print it in colour\n3. open: see it live\n\
                no longer a step, and its mark went with it: print it\n";
    assert_eq!(anew.as_deref(), Ok(left));
}

/// Breaks: let any member write them; take any number of them; or mark a step that is not there.
#[test]
fn steps_that_a_row_cannot_have_are_refused_and_change_nothing() {
    let desk = Rows::new();
    let three = "draw it\nprint it\nsee it live";
    let eight = "a\nb\nc\nd\ne\nf\ng\nh";
    for (key, row, text, told) in [
        ("developer", "Fee", three, "by its owner or the"),
        ("developer", "Page", "draw it\nsee it live", "2 steps for "),
        ("developer", "Page", eight, "has 3 to 7"),
        ("developer", "Sign", "", "has 1 to 7"),
        ("developer", "Till", three, "0 rows `Till`"),
        (
            "developer",
            "Page",
            "draw it\ndraw it\nsee it",
            "two steps say the same",
        ),
    ] {
        let why = desk.writes(key, row, text).expect_err("a refusal");
        assert!(why.contains(told), "{row}: {why}");
    }
    let unwritten = desk.steps("developer", "Page", &["--done", "1"]).expect_err("no steps");
    assert!(unwritten.contains("has no steps yet"), "{unwritten}");
    assert_eq!(
        desk.steps("developer", "Page", &[]).as_deref(),
        Ok("0 of 0 steps done\n")
    );

    let one = "0 of 1 steps done\n1. open: read it live\n";
    assert_eq!(desk.writes("developer", "Sign", "read it live").as_deref(), Ok(one));
    for number in ["0", "2"] {
        let why = desk
            .steps("developer", "Sign", &["--done", number])
            .expect_err("a refusal");
        assert!(why.contains(&format!("no step {number}")), "{why}");
    }
    assert_eq!(desk.steps("developer", "Sign", &[]).as_deref(), Ok(one));
}
