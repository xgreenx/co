//! `co plan steps`: the steps in which a row of a plan is built are written, marked and printed.

use co_fixtures::pr;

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

/// Breaks: lose the mark of a step that stays, or say nothing of one that goes; mark the step beside the one named; or
/// keep a mark that was taken back.
#[test]
fn a_row_s_owner_writes_its_steps_and_marks_them() {
    let desk = Rows::new();
    let written = desk.writes(
        "developer",
        "Page",
        "- draw it\n- print it\n- see it live\n",
    );
    let open =
        "0 of 3 steps done\n1. open: draw it\n2. open: print it\n3. open: see it live\n";
    assert_eq!(written.as_deref(), Ok(open));
    let one =
        "1 of 3 steps done\n1. open: draw it\n2. done: print it\n3. open: see it live\n";
    assert_eq!(
        desk.steps("developer", "Page", &["--done", "2"]).as_deref(),
        Ok(one)
    );
    let two =
        "2 of 3 steps done\n1. done: draw it\n2. done: print it\n3. open: see it live\n";
    assert_eq!(
        desk.steps("team-lead", "Page", &["--done", "1"]).as_deref(),
        Ok(two)
    );
    assert_eq!(desk.steps("reviewer", "Page", &[]).as_deref(), Ok(two));
    assert_eq!(
        desk.steps("developer", "Page", &["--open", "1"]).as_deref(),
        Ok(one)
    );
    assert_eq!(
        desk.steps("developer", "Page", &["--done", "1"]).as_deref(),
        Ok(two)
    );

    let anew = desk.writes(
        "team-lead",
        "Page",
        "draw it\nprint it in colour\nsee it live\n",
    );
    let left = "1 of 3 steps done\n1. done: draw it\n2. open: print it in colour\n3. open: see it live\n\
                no longer a step, and its mark went with it: print it\n";
    assert_eq!(anew.as_deref(), Ok(left));
}

/// Breaks: let any member write them; take any number of them; or mark a step that is not there, or one that `co` marks.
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
    let unwritten = desk
        .steps("developer", "Page", &["--done", "1"])
        .expect_err("no steps");
    assert!(unwritten.contains("has no steps yet"), "{unwritten}");
    assert_eq!(
        desk.steps("developer", "Page", &[]).as_deref(),
        Ok("0 of 0 steps done\n")
    );

    let one = "0 of 1 steps done\n1. open: read it live\n";
    assert_eq!(
        desk.writes("developer", "Sign", "read it live").as_deref(),
        Ok(one)
    );
    let own = "draw it\nmerged: the page\nlive: a guest reads it";
    desk.writes("developer", "Page", own).expect("steps");
    let why = desk
        .steps("developer", "Page", &["--done", "2"])
        .expect_err("a refusal");
    assert!(
        why.contains("`co` marks `merged: the page` by itself"),
        "{why}"
    );
    for number in ["0", "2"] {
        let why = desk
            .steps("developer", "Sign", &["--done", number])
            .expect_err("a refusal");
        assert!(why.contains(&format!("no step {number}")), "{why}");
    }
    assert_eq!(desk.steps("developer", "Sign", &[]).as_deref(), Ok(one));
}

impl Rows {
    /// `co plan` with `text` as the whole plan and `args` behind it, by the team lead: what it printed, or why it is
    /// refused.
    fn plans(&self, text: &str, args: &[&str]) -> Result<String, String> {
        let (body, base) = (
            self.0.saved("body.md", text),
            self.0.saved("base.md", &self.0.plan()),
        );
        let whole = [
            "plan",
            self.0.task(),
            "plan.md",
            "--body-file",
            &body,
            "--base-file",
            &base,
        ];
        let line = [&whole[..], args].concat();
        self.0
            .runs("team-lead", &line)
            .map_err(|why| why.to_string())
    }
}

const SHELF: &str = "| Shelf: where it stands | free (developer) |  | 2 | open |\n";
const LAMP: &str = "| Lamp: a light on it | free (developer) |  | 1 | open |\n";

/// Breaks: drop the steps that come with a new row, or write the row where its steps are refused.
#[test]
fn a_new_row_comes_with_its_steps() {
    let desk = Rows::new();
    let row = format!("{}/Shelf", desk.0.task());
    let new = |steps: &str| {
        let file = desk.0.saved("shelf.md", steps);
        let owner = "owner=free (developer)";
        let said = [
            "--below",
            "Page",
            "--add",
            "where it stands",
            "--set",
            owner,
            "--set",
            "points=2",
        ];
        let line = [&["plan", "row", &row][..], &said, &["--steps-file", &file]].concat();
        desk.0
            .runs("team-lead", &line)
            .map_err(|why| why.to_string())
    };
    let before = desk.0.plan();
    let why = new("cut it\nsee it stand").expect_err("too few steps");
    assert!(why.contains("2 steps for "), "{why}");
    assert_eq!(desk.0.plan(), before);

    new("cut it\nscrew it\nsee it stand").expect("the row with its steps");
    assert!(desk.0.plan().contains("Shelf"));
    let steps =
        "0 of 3 steps done\n1. open: cut it\n2. open: screw it\n3. open: see it stand\n";
    assert_eq!(desk.steps("developer", "Shelf", &[]).as_deref(), Ok(steps));
}

/// Breaks: give one row the steps of another; write a plan whose steps name a row that it does not have; or say nothing
/// of a done step that a new list drops.
#[test]
fn a_whole_plan_comes_with_the_steps_of_its_rows() {
    let desk = Rows::new();
    let text = [PLAN, SHELF, LAMP].concat();
    let before = desk.0.plan();
    for (steps, told) in [
        ("Shelf:\n- cut it\n- see it stand\n", "2 steps for "),
        ("Till:\n- cut it\n- screw it\n- see it\n", "0 rows `Till`"),
        ("- cut it\n", "above its steps"),
        ("Lamp\n- see it\nLamp\n- see it shine\n", "given twice"),
    ] {
        let file = desk.0.saved("steps.md", steps);
        let why = desk
            .plans(&text, &["--steps-file", &file])
            .expect_err("a refusal");
        assert!(why.contains(told), "{steps}: {why}");
        assert_eq!(desk.0.plan(), before);
    }

    let steps = "Shelf:\n- cut it\n- screw it\n- see it stand\n\nLamp\n- see it shine\n";
    let file = desk.0.saved("steps.md", steps);
    desk.plans(&text, &["--steps-file", &file])
        .expect("the plan with its steps");
    assert_eq!(desk.0.plan(), text);
    let shelf =
        "0 of 3 steps done\n1. open: cut it\n2. open: screw it\n3. open: see it stand\n";
    assert_eq!(desk.steps("developer", "Shelf", &[]).as_deref(), Ok(shelf));
    let lamp = "0 of 1 steps done\n1. open: see it shine\n";
    assert_eq!(desk.steps("developer", "Lamp", &[]).as_deref(), Ok(lamp));

    desk.steps("team-lead", "Lamp", &["--done", "1"])
        .expect("a mark");
    let file = desk.0.saved("steps.md", "Lamp\n- see it shine at night\n");
    let told = desk.plans(
        &text.replace("a light", "one light"),
        &["--steps-file", &file],
    );
    let told = told.expect("the plan with other steps");
    assert!(
        told.contains(
            "no longer a step of Lamp, and its mark went with it: see it shine\n"
        ),
        "{told}"
    );
}

/// Break: say nothing of the steps of a row that gets another name; or speak of a row that keeps its own.
#[test]
fn a_row_that_gets_another_name_tells_which_steps_it_leaves() {
    let desk = Rows::new();
    desk.writes("developer", "Page", "draw it\nprint it\nsee it live")
        .expect("steps");
    desk.steps("developer", "Page", &["--done", "1"])
        .expect("a mark");

    let kept = desk
        .plans(&PLAN.replace("its part", "its own part"), &[])
        .expect("a plan");
    assert!(!kept.contains("stay behind"), "{kept}");
    let told = desk
        .plans(&PLAN.replace("Page:", "Sheet:"), &[])
        .expect("a plan");
    assert!(told.contains("row Page goes on no more"), "{told}");
    assert!(told.contains("1 of 3 done"), "{told}");
    assert!(
        told.ends_with("- draw it (done)\n- print it\n- see it live\n"),
        "{told}"
    );
}

/// Break: take steps with a file that has no rows, and lose them.
#[test]
fn steps_go_with_the_plan_alone() {
    let desk = Rows::new();
    let (steps, body, base) = (
        desk.0.saved("steps.md", "Sign\n- read it live\n"),
        desk.0.saved("body.md", "What was found.\n"),
        desk.0.saved("base.md", ""),
    );
    let line = [
        "plan",
        desk.0.task(),
        "discovery.md",
        "--body-file",
        &body,
        "--base-file",
        &base,
        "--steps-file",
        &steps,
    ];
    let why = desk
        .0
        .runs("team-lead", &line)
        .expect_err("a refusal")
        .to_string();
    assert!(why.contains("steps go with plan.md"), "{why}");
}

/// Break: write a step that holds a credential, which goes out with the task's files.
#[test]
fn a_step_with_a_credential_is_refused_and_kept_nowhere() {
    let desk = Rows::new();
    let secret = format!("AKIA{}", "B".repeat(16));
    let why = desk
        .writes("developer", "Sign", &format!("sign in with {secret}"))
        .expect_err("a refusal");
    assert!(
        why.contains("a credential") && !why.contains(&secret),
        "{why}"
    );
    let file = desk
        .0
        .saved("steps.md", &format!("Lamp\n- sign in with {secret}\n"));
    let before = desk.0.plan();
    let why = desk
        .plans(&[PLAN, LAMP].concat(), &["--steps-file", &file])
        .expect_err("a refusal");
    assert!(
        why.contains("a credential") && !why.contains(&secret),
        "{why}"
    );
    assert_eq!(desk.0.plan(), before);
    assert_eq!(
        desk.steps("developer", "Sign", &[]).as_deref(),
        Ok("0 of 0 steps done\n")
    );
}

/// Break: say nothing of the steps of a row that the plan drops, which is how a taken one moves.
#[test]
fn a_dropped_row_tells_which_steps_it_leaves() {
    let desk = Rows::new();
    desk.writes("developer", "Page", "draw it\nprint it\nsee it live")
        .expect("steps");
    let page = "| Page: its part | dry-developer |  | 2 | open |";
    let dropped = PLAN.replace(page, &page.replace("open", "dropped"));
    let told = desk.plans(&dropped, &[]).expect("a plan");
    assert!(
        told.ends_with("- draw it\n- print it\n- see it live\n"),
        "{told}"
    );
}

/// Breaks: lose the marks of a row that gets another name; say that its steps stayed behind though they went along; or
/// take over the steps of a row that has none.
#[test]
fn a_row_that_gets_another_name_takes_its_steps_along() {
    let desk = Rows::new();
    desk.writes("developer", "Page", "draw it\nprint it\nsee it live")
        .expect("steps");
    desk.steps("developer", "Page", &["--done", "1"])
        .expect("a mark");
    let renamed = PLAN.replace("Page:", "Sheet:");
    let given = |from: &str| {
        desk.0.saved(
            "steps.md",
            &format!("Sheet:\n- from {}/{from}\n", desk.0.task()),
        )
    };
    let why = desk
        .plans(&renamed, &["--steps-file", &given("Fee")])
        .expect_err("a refusal");
    assert!(why.contains("/Fee has no steps that "), "{why}");
    assert_eq!(desk.0.plan(), PLAN);

    let told = desk
        .plans(&renamed, &["--steps-file", &given("Page")])
        .expect("a plan");
    assert!(!told.contains("stay behind"), "{told}");
    let steps =
        "1 of 3 steps done\n1. done: draw it\n2. open: print it\n3. open: see it live\n";
    assert_eq!(desk.steps("developer", "Sheet", &[]).as_deref(), Ok(steps));
}

/// Breaks: refuse the mark of a member where an earlier request stands for it, take one more than there are, or take one
/// for the live end; say nothing of the earlier requests, or of one that is marked; or take back a mark of `co`'s, or say nothing of why it stays.
#[test]
fn a_member_marks_what_was_merged_before_the_list() {
    let desk = Rows::new();
    for url in [pr!(21), pr!(22)] {
        desk.0.merged(url, "Page");
    }
    let list = "merged: the page\nmerged: the reader\ndraw it\nmerged: the bill\nlive: a guest pays";
    let told = desk.writes("developer", "Page", list).expect("steps");
    assert!(told.starts_with("0 of 5 steps done\n"), "{told}");
    let before = "2 requests merged before these steps were written: mark each step they did with `--done`.\n";
    assert!(told.ends_with(before), "{told}");
    let done = |number| desk.steps("developer", "Page", &["--done", number]);
    let one = done("1").expect("a mark");
    assert!(
        one.starts_with("1 of 5 steps done\n")
            && one.contains("\n1 request merged before"),
        "{one}"
    );
    let two = done("2").expect("a mark");
    assert!(
        two.starts_with("2 of 5 steps done\n") && !two.contains("merged before"),
        "{two}"
    );
    for number in ["4", "5"] {
        let why = done(number).expect_err("a refusal");
        assert!(
            why.contains("by itself") && why.contains("none is left"),
            "{why}"
        );
    }
    let open = desk
        .steps("developer", "Page", &["--open", "2"])
        .expect("a mark");
    assert!(open.starts_with("1 of 5 steps done\n"), "{open}");

    let named = format!("draw it\nmerged: the page {}\nlive: a guest pays", pr!(21));
    desk.writes("developer", "Page", &named).expect("steps");
    let why = desk
        .steps("developer", "Page", &["--open", "1"])
        .expect_err("a refusal");
    let saw = format!(
        "`co` saw `merged: the page {}`, so `draw it` is done",
        pr!(21)
    );
    assert!(why.contains(&saw), "{why}");
}

/// Breaks: refuse the owner the live step that `co finish` marked; leave the row done with it open; or say nothing of the
/// row, which has to end again.
#[test]
fn a_row_ended_too_early_is_opened_again_with_its_live_step() {
    let desk = Rows::new();
    let task = desk.0.task().to_owned();
    desk.writes("developer", "Sign", "- live: a guest reads it\n")
        .expect("steps");
    let end = [
        "finish",
        &task,
        "Sign",
        "--result",
        "https://example.org/left",
        "--seen",
        "the sign there: it hangs",
        "--part",
        "1=done",
    ];
    desk.0.runs("developer", &end).expect("an end");
    let state = |state: &str| {
        desk.0.plan().contains(&format!(
            "| Sign: a word | dry-developer |  | 1 | {state} |"
        ))
    };
    assert!(state("done"), "{}", desk.0.plan());

    let why = desk
        .steps("peer", "Sign", &["--open", "1"])
        .expect_err("another member's row");
    assert!(why.contains("by its owner"), "{why}");
    assert!(state("done"));
    let told = desk
        .steps("developer", "Sign", &["--open", "1"])
        .expect("a mark");
    assert_eq!(
        told,
        format!(
            "0 of 1 steps done\n1. open: live: a guest reads it\nThe row is open again: `co finish {task} Sign --seen \
             \"<what, where, what it showed>\"` ends it once you saw it work.\n"
        )
    );
    assert!(state("open"), "{}", desk.0.plan());
}

/// Breaks, each in turn: take a new row without steps, ask for those of a row that was there, or refuse them where the
/// company asks for none; name no example that fits the row's size; or refuse a renamed row that takes its steps along.
#[test]
fn a_new_row_without_steps_is_refused_where_the_company_asks_for_them() {
    let desk = Rows::new();
    desk.plans(&[PLAN, LAMP].concat(), &[])
        .expect("no steps are asked for");
    desk.0.routes("asks_steps = false", "asks_steps = true");
    let held = desk.0.plan();
    let why = desk
        .plans(&[&held, SHELF].concat(), &[])
        .expect_err("a refusal");
    let three = "`Shelf` came without: write them into a file and add `--steps-file <the file>`. `Shelf` takes 3 to 7, \
                 a line each:\n- <what is done first>\n- merged: ";
    assert!(why.contains(three), "{why}");
    assert_eq!(desk.0.plan(), held);

    let row = format!("{}/Bulb", desk.0.task());
    let new = |more: &[&str]| {
        let said = [
            "plan",
            "row",
            &row,
            "--below",
            "Page",
            "--add",
            "it shines",
            "--set",
            "points=1",
            "--set",
        ];
        let line = [&said[..], &["owner=free (developer)"], more].concat();
        desk.0
            .runs("team-lead", &line)
            .map_err(|why| why.to_string())
    };
    let why = new(&[]).expect_err("a refusal");
    assert!(
        why.contains("`Bulb` takes 1 to 7, a line each:\n- live: "),
        "{why}"
    );
    let steps = desk.0.saved("steps.md", "- live: it shines\n");
    new(&["--steps-file", &steps]).expect("the row with its step");

    let changed = desk
        .0
        .plan()
        .replace("a light on it", "a light on all of it");
    desk.plans(&changed, &[]).expect("a row that was there");
    let renamed = desk
        .0
        .plan()
        .replace("| Bulb: it shines", "| Torch: it is bright");
    let why = desk.plans(&renamed, &[]).expect_err("a refusal");
    let along = format!("`- from {}/<the name before>` alone", desk.0.task());
    assert!(
        why.contains("`Torch` came without") && why.contains(&along),
        "{why}"
    );
    let from = desk.0.saved("from.md", &format!("Torch:\n- from {row}\n"));
    desk.plans(&renamed, &["--steps-file", &from])
        .expect("a renamed row");
}

/// Breaks: let a row end with a measure over a time; or refuse one before the last step, or a last step that names a limit.
#[test]
fn a_row_ends_with_one_look_and_not_with_a_measure() {
    let desk = Rows::new();
    let lasting =
        "draw it\nmerged: the page\nlive: its calls of a busy hour, counted again";
    let why = desk
        .writes("developer", "Page", lasting)
        .expect_err("a refusal");
    let row = format!("{}/Page", desk.0.task());
    assert!(
        why.contains(&format!("the last step of {row} takes `a busy hour`")),
        "{why}"
    );
    assert!(why.contains(&format!("--row {row}")), "{why}");
    assert_eq!(
        desk.steps("developer", "Page", &[]).as_deref(),
        Ok("0 of 0 steps done\n")
    );

    let look = "count its calls of an hour on a copy\nmerged: the page\nlive: it answers within an hour";
    desk.writes("developer", "Page", look).expect("steps");
}

/// Breaks: say nothing of a row with several merges, in either command that writes its steps; or ask it of one with one, or
/// of a row whose steps are only read.
#[test]
fn a_row_of_several_requests_is_asked_whether_it_is_several_rows() {
    let desk = Rows::new();
    let asks = "has 2 open steps `merged:`. Does it need more than one request?";
    let two = "draw it\nmerged: the page\nmerged: its print\nlive: a guest reads it";
    let told = desk.writes("developer", "Page", two).expect("steps");
    assert!(told.contains(asks), "{told}");
    let read = desk.steps("developer", "Page", &[]).expect("its steps");
    assert!(!read.contains(asks), "{read}");
    let one = desk.writes(
        "developer",
        "Page",
        &two.replace("merged: its print", "print it"),
    );
    assert!(!one.expect("steps").contains(asks));

    let file = desk.0.saved(
        "shelf.md",
        &format!("Shelf:\n- {}\n", two.replace('\n', "\n- ")),
    );
    let text = [PLAN, SHELF].concat();
    let told = desk
        .plans(&text, &["--steps-file", &file])
        .expect("the plan with its steps");
    assert_eq!(told.matches(asks).count(), 1, "{told}");
}
