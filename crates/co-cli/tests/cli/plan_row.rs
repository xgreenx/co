//! `co plan row`: one row of a plan is changed or added over the plan as it stands, by the checks of the whole file.

use co_core::{
    Designs,
    PrUntagged,
    PullRequestRef,
};

use crate::company::Desk;

const HEAD: &str = "# The plan\n\n| task | owner | files it owns | after | points | state |\n|---|---|---|---|---|---|\n";
const FEE: &str = "| **Fee:** what a sale costs \\| in cents | free (developer) | `fee.rs` |  | 3 | open |\n";
const PAGE: &str = "| Page: its part | dry-developer | `page.rs` | Fee | 2 | open |\n";
const TAIL: &str = "\nA word on the whole plan.\n";

/// A desk whose task has two rows.
struct TwoRows(Desk);

impl TwoRows {
    fn new() -> TwoRows {
        let desk = Desk::new();
        desk.plans(&[HEAD, FEE, PAGE, TAIL].concat());
        TwoRows(desk)
    }

    /// The same, where a repository holds designs.
    fn designing() -> TwoRows {
        let desk = TwoRows::new();
        desk.0.routes(
            "[[review.path]]",
            "[[review.path]]\nrepo = \"acme/designs\"\nglobs = [\"designs/**\"]\nimportance = \"security\"\n\n[[review.path]]",
        );
        desk
    }

    /// `co plan row <task>/<row> <args>` by `key`: why it is refused.
    fn row(&self, key: &str, row: &str, args: &[&str]) -> Option<String> {
        let row = format!("{}/{row}", self.0.task());
        let line = [&["plan", "row", &row][..], args].concat();
        self.0.runs(key, &line).err().map(|why| why.to_string())
    }
}

/// Breaks: write another row too, or the bars of a cell anew; or put the text behind another cell.
#[test]
fn the_cells_of_one_row_change_and_every_other_line_stays() {
    let desk = TwoRows::new();
    let args = [
        "--set",
        "points=5",
        "--set",
        "Files=`fee.rs`, `rate.rs`",
        "--add",
        "Rates | too.",
    ];
    assert_eq!(desk.row("team-lead", "Fee", &args), None);
    let fee = "| **Fee:** what a sale costs \\| in cents Rates \\| too. | free (developer) | `fee.rs`, `rate.rs` |  | 5 | open |\n";
    assert_eq!(desk.0.plan(), [HEAD, fee, PAGE, TAIL].concat());

    assert_eq!(
        desk.row(
            "team-lead",
            "Page",
            &["--set", "after=run 128", "--set", "state=open"]
        ),
        None
    );
    let page = "| Page: its part | dry-developer | `page.rs` | run 128 | 2 | open |\n";
    assert_eq!(desk.0.plan(), [HEAD, fee, page, TAIL].concat());
}

/// Breaks: say nothing in the task's log of a row that was over and is open again; or say it of one that was open, or that
/// ends, or of one whose id an open row had too.
#[test]
fn a_row_opened_by_hand_is_told_in_the_log() {
    for over in ["done", "dropped"] {
        let desk = TwoRows::new();
        desk.0
            .plans(&[HEAD, &FEE.replace("open", over), PAGE, TAIL].concat());
        let sets = |row, cell| desk.row("team-lead", row, &["--set", cell]);
        assert_eq!(sets("Fee", "points=5"), None);
        assert_eq!(sets("Page", "state=open"), None);
        assert_eq!(desk.0.opened_rows(), [""; 0], "{over}");
        assert_eq!(sets("Fee", "state=open"), None);
        assert_eq!(desk.0.opened_rows(), ["Fee"], "{over}");
    }
    let desk = TwoRows::new();
    let twice = [HEAD, &FEE.replace("open", "done"), FEE, PAGE, TAIL].concat();
    desk.0.plans(&twice);
    assert_eq!(desk.row("team-lead", "Page", &["--set", "points=1"]), None);
    assert_eq!(desk.0.opened_rows(), [""; 0], "one id twice");
}

/// Breaks: write the row at the end; leave its state empty; or take a name the plan has.
#[test]
fn a_new_row_stands_open_below_the_one_named() {
    let desk = TwoRows::new();
    let args = [
        "--below",
        "Fee",
        "--add",
        "what a buyer sees.",
        "--set",
        "owner=free (developer)",
        "--set",
        "points=1",
    ];
    assert_eq!(desk.row("team-lead", "Menu", &args), None);
    let menu = "| Menu: what a buyer sees. | free (developer) |  |  | 1 | open |\n";
    let stands = [HEAD, FEE, menu, PAGE, TAIL].concat();
    assert_eq!(desk.0.plan(), stands);
    let why = desk.row("team-lead", "Menu", &args).expect("a refusal");
    assert!(why.contains("has a row `Menu`"), "{why}");
    assert_eq!(desk.0.plan(), stands);
}

/// Breaks: write past the checks of the whole file; let any member write; or guess a row or a column.
#[test]
fn what_the_whole_file_may_not_say_no_row_says() {
    let desk = TwoRows::new();
    let before = desk.0.plan();
    for (key, name, args, told) in [
        (
            "team-lead",
            "Fee",
            &["--set", "state=done"][..],
            "co finish",
        ),
        ("team-lead", "Fee", &["--set", "after=Nobody"], "Nobody"),
        ("team-lead", "Fee", &["--set", "points=4"], "points"),
        (
            "team-lead",
            "Fee",
            &["--set", "colour=blue"],
            "files it owns",
        ),
        ("team-lead", "Till", &["--set", "points=2"], "0 rows `Till`"),
        (
            "team-lead",
            "Menu",
            &["--below", "Till", "--add", "a menu"],
            "0 rows `Till`",
        ),
        (
            "developer",
            "Fee",
            &["--set", "points=2"],
            "manager or team-lead",
        ),
    ] {
        let why = desk.row(key, name, args).expect("a refusal");
        assert!(why.contains(told), "{args:?}: {why}");
        assert_eq!(desk.0.plan(), before, "{args:?}");
    }
}

/// Break: write the row past the question on the split of the work.
#[test]
fn a_row_split_anew_answers_for_it() {
    let desk = TwoRows::new();
    desk.0.routes("asks_split = false", "asks_split = true");
    let before = desk.0.plan();
    let why = desk
        .row("team-lead", "Fee", &["--set", "points=5"])
        .expect("a refusal");
    assert!(why.contains("--split-file"), "{why}");
    assert_eq!(desk.0.plan(), before);
    assert_eq!(desk.row("team-lead", "Fee", &["--add", "In cents."]), None);
    let split = desk.0.saved(
        "split.md",
        "first = \"Fee\"\nbeside = \"nothing\"\ntests = \"dry-peer\"\n",
    );
    assert_eq!(
        desk.row(
            "team-lead",
            "Fee",
            &["--set", "points=5", "--split-file", &split]
        ),
        None
    );
}

/// No command of a test reaches GitHub, so a design that opens stops there, behind the row.
const OPENS: &str = "is written and its design is not open";

/// Breaks: write a row of 13 points and open no design, or do so where the heading has a capital; open one of a smaller row, of
/// one that somebody builds, or where no repository holds designs; or write the row before a role is refused.
#[test]
fn a_large_row_opens_its_design() {
    let large = ["--set", "points=13"];
    let desk = TwoRows::new();
    assert_eq!(desk.row("team-lead", "Fee", &large), None);
    let roled = ["--set", "points=21", "--role", "on-call"];
    let why = desk.row("team-lead", "Fee", &roled).expect("a refusal");
    assert!(why.contains("no repository for designs"), "{why}");

    for large in [large, ["--set", "Points=13"]] {
        let desk = TwoRows::designing();
        let why = desk.row("team-lead", "Page", &large).expect("no GitHub");
        assert!(why.contains(OPENS), "{why}");
        let page = PAGE.replace("| 2 |", "| 13 |");
        assert_eq!(desk.0.plan(), [HEAD, FEE, &page, TAIL].concat());
    }

    let desk = TwoRows::designing();
    let before = desk.0.plan();
    let cook = ["--set", "points=13", "--role", "cook"];
    let why = desk.row("team-lead", "Page", &cook).expect("a refusal");
    assert!(why.contains("\"cook\" is no role"), "{why}");
    assert_eq!(desk.0.plan(), before);
    assert_eq!(desk.row("team-lead", "Page", &["--set", "points=5"]), None);
    let built = PAGE.replace(
        "dry-developer",
        "dry-developer (took; was free (developer))",
    );
    desk.0.plans(&[HEAD, FEE, &built, TAIL].concat());
    assert_eq!(desk.row("team-lead", "Page", &large), None);
}

/// Breaks: write a row of 8 points that says nothing of its risk; ask of it again at the next write, of a row that somebody
/// took, of another number, or where no repository holds designs; take a word that names nothing; or open no design of a risky
/// one.
#[test]
fn a_row_of_eight_points_says_once_what_it_touches() {
    let eight = ["--set", "points=8"];
    assert_eq!(TwoRows::new().row("team-lead", "Fee", &eight), None);

    let desk = TwoRows::designing();
    let before = desk.0.plan();
    let why = desk.row("team-lead", "Fee", &eight).expect("a refusal");
    for part in ["--set \"risk=money\"", "A contract is money", "- Fee"] {
        assert!(why.contains(part), "{part}: {why}");
    }
    let bad = ["--set", "points=8", "--set", "risk=luck"];
    let why = desk.row("team-lead", "Fee", &bad).expect("a refusal");
    assert!(why.contains("`luck` is none of money, keys"), "{why}");
    assert_eq!(desk.0.plan(), before);

    let none = ["--set", "points=8", "--set", "risk=none"];
    assert_eq!(desk.row("team-lead", "Fee", &none), None);
    assert!(
        desk.0.plan().contains("| points | state | risk |"),
        "{}",
        desk.0.plan()
    );
    assert_eq!(desk.row("team-lead", "Fee", &["--add", "In cents."]), None);
    desk.0.hired("dev-9");
    let risky = ["--set", "risk=money, keys", "--without", "dev-9"];
    let why = desk.row("team-lead", "Fee", &risky).expect("no GitHub");
    assert!(why.contains(OPENS), "{why}");
    assert!(why.contains("/Fee --without dev-9` opens it"), "{why}");
    let emptied = desk.row("team-lead", "Fee", &["--set", "risk="]);
    let why = emptied.expect("only `none` takes it back");
    assert!(why.contains("--set \"risk=money\""), "{why}");

    let taken = "dry-developer (took; was free (developer))";
    let built = PAGE.replace("dry-developer", taken);
    let old = FEE.replace("| 3 |", "| 8 |");
    desk.0.plans(&[HEAD, &old, &built, TAIL].concat());
    assert_eq!(desk.row("team-lead", "Page", &eight), None, "it is taken");
    assert_eq!(
        desk.row("team-lead", "Fee", &["--add", "So."]),
        None,
        "an old one"
    );
}

/// Breaks: write no large row of a task whose texts stay with its members, since nobody else may read its design; or say
/// nothing of that.
#[test]
fn a_row_whose_texts_stay_with_its_members_is_written_without_a_design() {
    let desk = TwoRows::designing();
    desk.0.closes_its_task();
    let row = format!("{}/Fee", desk.0.task());
    let line = ["plan", "row", &row, "--set", "points=8", "--set"];
    let told = |risk: &str| {
        let line = [&line[..], &[risk]].concat();
        desk.0.runs("team-lead", &line).expect("written")
    };
    assert!(!told("risk=none").contains("read one by hand"));
    let told = told("risk=money");
    assert!(told.contains("read one by hand"), "{told}");
}

/// Breaks: say nothing of such a row that the whole plan brings; say it again at each later write; or leave it out at the take,
/// whose member then builds without a design.
#[test]
fn a_row_whose_texts_stay_says_at_the_plan_and_the_take_that_its_design_is_read_by_hand()
{
    const SAID: &str = "read one by hand";
    let desk = TwoRows::designing();
    desk.0.closes_its_task();
    let before = desk.0.plan();
    let large = before.replacen("| 3 |", "| 13 |", 1);
    assert_ne!(before, large);
    let writes = |base: &str, text: &str| {
        let base = desk.0.saved("base.md", base);
        let body = desk.0.saved("body.md", text);
        let task = desk.0.task();
        let line = [
            "plan",
            task,
            "plan.md",
            "--base-file",
            &base,
            "--body-file",
            &body,
        ];
        desk.0.runs("team-lead", &line).expect("written")
    };
    let told = writes(&before, &large);
    assert!(told.contains("/Fee gets no design by `co`"), "{told}");
    assert!(told.contains(SAID), "{told}");
    let again = large.replace("**Page", "**Page ");
    assert!(!writes(&large, &again).contains(SAID));
    desk.0.hired("dev-9");
    let took = desk.0.runs("dev-9", &["take", desk.0.task(), "Fee"]);
    let took = took.expect("a take");
    assert!(took.contains(SAID), "{took}");
}

/// Breaks: leave the open design of a row without its auditor once the row names money, by itself or with the whole plan; call one
/// for a format alone; name the seat twice; or give it back at the same `risk` once the manager took it off.
#[test]
fn a_risk_named_later_has_an_auditor_read_the_open_design() {
    const DESIGN: &str = "https://github.com/acme/designs/pull/7";
    let desk = TwoRows::designing();
    desk.0.designed(DESIGN, "Page");
    let row = format!("{}/Page", desk.0.task());
    let told = |risk: &str| {
        let line = ["plan", "row", &row, "--set", "points=13", "--set", risk];
        desk.0.runs("team-lead", &line).expect("written")
    };
    let seat = "has a seat for a security auditor too now";
    assert!(!told("risk=shared format").contains(seat));
    let names = format!("{DESIGN}, the design of {row}, {seat}");
    let first = told("risk=money, shared format");
    assert!(first.contains(&names), "{first}");
    assert!(!told("risk=money").contains(seat), "it has one");
    let untagged = PrUntagged {
        url: DESIGN.parse::<PullRequestRef>().expect("a link").into(),
        importance: Designs::seat("security-auditor"),
        reason: Some("no key is near it".to_owned()),
    };
    desk.0.records([untagged.into()]);
    assert!(
        !told("risk=money").contains(seat),
        "the manager took it off"
    );

    assert!(!told("risk=shared format").contains(seat));
    let before = desk.0.plan();
    let after = before.replace("shared format", "money");
    assert_ne!(before, after);
    let base = desk.0.saved("base.md", &before);
    let body = desk.0.saved("body.md", &after);
    let task = desk.0.task();
    let line = [
        "plan",
        task,
        "plan.md",
        "--base-file",
        &base,
        "--body-file",
        &body,
    ];
    let whole = desk.0.runs("team-lead", &line).expect("written");
    assert!(whole.contains(&names), "{whole}");
}

/// Breaks: ask for a second design of a row whose design is open, or merged; or write the row before a role is refused there.
#[test]
fn a_row_with_a_design_is_asked_for_no_other() {
    const DESIGN: &str = "https://github.com/acme/designs/pull/7";
    let desk = TwoRows::designing();
    desk.0.designed(DESIGN, "Page");
    for (points, merged) in [("points=13", false), ("points=21", true)] {
        if merged {
            desk.0.settled(DESIGN);
        }
        let before = desk.0.plan();
        let roled = ["--set", points, "--role", "on-call"];
        let why = desk.row("team-lead", "Page", &roled).expect("a refusal");
        assert!(why.contains(&format!("has its design: {DESIGN}")), "{why}");
        assert_eq!(desk.0.plan(), before);
        assert_eq!(desk.row("team-lead", "Page", &roled[..2]), None);
        assert_ne!(desk.0.plan(), before);
    }
}
