//! The word on an order of the owner's, as the commands take it: with the decision, with the rows that build it and by itself.

use std::{
    fs,
    process::ExitCode,
};

use crate::company::Desk;

const SPEC: &str = "## Chat\n\n| name | feature | state |\n|---|---|---|\n| Talk | A task has a chat. |  |\n\
                    | Files | Pictures open in it. |  |\n";
const PLAN: &str = "| task | owner | files | feature | what | why | gives | points | state |\n|---|---|---|---|---|---|---|---|---|\n\
                    | Room: the room | dry-developer (took; was free (developer)) | `a.rs` | Talk | opens | w | a room | 1 | open |\n";
/// What the owner typed.
const SAID: &str = "Talk to me. Open the pictures. Thanks.";

/// A desk whose settings ask for a word on each order.
struct Worded(Desk);

impl Worded {
    fn new() -> Worded {
        let desk = Worded::unasked();
        desk.0.routes("asks_word = false", "asks_word = true");
        desk
    }

    /// The same, where nobody asks for one.
    fn unasked() -> Worded {
        let desk = Desk::new();
        desk.plans(PLAN);
        desk.spec(SPEC);
        Worded(desk)
    }

    /// `co decision add` of `words` by the manager, which ask for `feature`, with `more`.
    fn adds(&self, words: &str, feature: &str, more: &[&str]) -> Result<String, String> {
        let task = self.0.task();
        let line = [
            "add",
            "--said",
            "2026-11-26",
            "--source",
            "chat:1",
            "--settles",
            "s",
            "--task",
            task,
            "--for",
            "task",
            "--rows",
            "all",
            "--ends",
            "task",
            "--replaces",
            "none",
            "--words",
            words,
            "--feature",
            feature,
        ];
        self.decides("manager", &[&line[..], more].concat())
    }

    /// `co decision <args>` by `key`, which goes through: what it printed, or why it is refused.
    fn decides(&self, key: &str, args: &[&str]) -> Result<String, String> {
        let (code, printed) = self.0.decides(key, args).map_err(|why| why.to_string())?;
        assert_eq!(code, ExitCode::SUCCESS, "{printed}");
        Ok(printed)
    }

    /// The order on Talk, whose other sentences have their places.
    fn ordered(&self) {
        let places = [
            "--asked",
            "Talk=Talk to me.",
            "--no-wish",
            "2-3",
            "--otherwise",
            "nothing",
        ];
        self.adds(SAID, "Talk", &places).expect("it is recorded");
    }

    /// `co plan row <task>/<row> <args>` by the team lead.
    fn row(&self, row: &str, args: &[&str]) -> Result<String, String> {
        let row = format!("{}/{row}", self.0.task());
        let line = [&["plan", "row", &row][..], args].concat();
        self.0
            .runs("team-lead", &line)
            .map_err(|why| why.to_string())
    }

    /// A new row `name` for Talk, with `more`.
    fn opens(&self, name: &str, more: &[&str]) -> Result<String, String> {
        let line = [
            "--below",
            "Room",
            "--add",
            "a door.",
            "--set",
            "owner=free (developer)",
            "--set",
            "points=1",
            "--set",
            "feature=Talk",
            "--set",
            "what=opens a door",
            "--set",
            "gives=a door",
        ];
        self.row(name, &[&line[..], more].concat())
    }
}

/// Breaks: record an order with a sentence that has no place, or without what will be otherwise; name no sentence; or write something
/// of a refused one.
#[test]
fn an_order_is_recorded_once_each_sentence_has_a_place() {
    let desk = Worded::new();
    let asked = ["--asked", "Talk=Talk to me."];
    let refused = desk
        .adds(SAID, "Talk", &asked)
        .expect_err("nothing is said");
    assert!(refused.contains("--otherwise nothing"), "{refused}");
    let refused = desk
        .adds(
            SAID,
            "Talk",
            &[&asked[..], &["--otherwise", "nothing"]].concat(),
        )
        .expect_err("two have no place");
    for line in [
        "2. Open the pictures.\n3. Thanks.\n",
        "1. Talk to me.\n2. Open",
    ] {
        assert!(refused.contains(line), "{refused}");
    }
    assert_eq!(desk.0.decisions(), "");

    let whole = [
        &asked[..],
        &["--otherwise", "nothing", "--follows", "2", "--no-wish", "3"],
    ]
    .concat();
    let printed = desk.adds(SAID, "Talk", &whole).expect("each has a place");
    assert!(
        printed.contains("The word on P-0001 stands, with a place for 2 sentences.\n"),
        "{printed}"
    );
    let shown = desk
        .decides("developer", &["show", "P-0001"])
        .expect("it shows");
    assert!(
        shown.ends_with(
            "A word on it was given: `co decision show P-0001 --said` prints it.\n"
        ),
        "{shown}"
    );
    let shown = desk
        .decides("developer", &["show", "P-0001", "--said"])
        .expect("it shows");
    assert!(
        shown.ends_with("with a place for 2 sentences.\n"),
        "{shown}"
    );
}

/// Breaks: ask for a word where the settings don't; or for one on a single sentence that asks for nothing.
#[test]
fn an_order_that_owes_no_word_is_recorded_as_before() {
    let desk = Worded::unasked();
    desk.adds(SAID, "Talk", &[]).expect("nobody asks for one");
    assert!(desk.opens("Door", &[]).is_ok());
    assert!(!desk.0.decisions().contains("owes_word"));

    let desk = Worded::new();
    let printed = desk.adds("Be brief.", "none", &[]).expect("one sentence");
    assert!(
        printed.contains("with a place for 1 sentence."),
        "{printed}"
    );
    let confirmed = desk
        .decides("team-lead", &["confirm", "P-0001"])
        .expect("the second person");
    assert!(
        confirmed.ends_with("- settled by its line: Be brief.\n"),
        "{confirmed}"
    );
}

/// Break: print no sentence, or no flag, while an answer of the decision is missing.
#[test]
fn the_first_call_names_the_sentences() {
    let desk = Worded::new();
    let line = [
        "add",
        "--said",
        "2026-11-26",
        "--source",
        "chat:1",
        "--words",
        SAID,
    ];
    let (code, printed) = desk.0.decides("manager", &line).expect("it asks");
    assert_eq!(code, ExitCode::FAILURE);
    assert!(
        printed.contains("\n1. Talk to me.\n2. Open the pictures.\n3. Thanks.\n"),
        "{printed}"
    );
    assert!(printed.ends_with(" --otherwise '…'\n"), "{printed}");
}

/// Breaks: drop a word that is said where none is owed, so that whoever said it takes the owner for asked.
#[test]
fn a_word_where_none_is_owed_is_refused() {
    let desk = Worded::unasked();
    let differs = ["--otherwise", "Talk: it writes; why: nobody hears"];
    let refused = desk.adds(SAID, "Talk", &differs).expect_err("none is owed");
    assert!(refused.contains("owes no word"), "{refused}");
    assert_eq!(desk.0.decisions(), "");
    desk.adds(SAID, "Talk", &[]).expect("nothing is said");
    let refused = desk.opens("Door", &differs).expect_err("none is owed");
    assert!(
        refused.contains("no row of this write needs a word"),
        "{refused}"
    );

    desk.0.routes("asks_word = false", "asks_word = true");
    let before = desk.0.decisions();
    let refused = desk
        .decides(
            "team-lead",
            &[&["work", "P-0001", "--feature", "Talk,Files"][..], &differs].concat(),
        )
        .expect_err("it is older than the setting");
    assert!(refused.contains("owes no word"), "{refused}");
    assert_eq!(desk.0.decisions(), before);
}

/// Breaks: take `nothing` for an order with a difference; refuse the name of the difference; or write a row that another order is behind
/// without a line that says so.
#[test]
fn more_work_of_an_order_names_what_stands() {
    let desk = Worded::new();
    desk.ordered();
    let differs = [
        "--asked",
        "Talk=Talk to me.",
        "--no-wish",
        "2",
        "--otherwise",
        "Talk: it writes; why: nobody hears",
    ];
    desk.opens("Door", &["--otherwise", "nothing"])
        .expect("P-0001 alone is behind it");
    desk.adds("Talk to me. Show the pages.", "Talk", &differs)
        .expect("it is recorded");
    let file = tempfile::NamedTempFile::new().expect("a file");
    let text = format!(
        "task = \"{}\"\n[[feature]]\narea = \"Chat\"\nname = \"Pages\"\nfeature = \"Pages open in place.\"\nrow = \"Door\"\n",
        desk.0.task()
    );
    fs::write(&file, text).expect("the features");
    let path = file.path().display().to_string();
    let work = |word: &str| {
        let line = [
            "work",
            "P-0002",
            "--feature",
            "Talk",
            "--features",
            &path,
            "--asked",
            "Pages=Show the pages.",
            "--otherwise",
            word,
        ];
        desk.decides("team-lead", &line)
    };
    let refused = work("nothing").expect_err("d1 stands");
    assert!(refused.contains("P-0002/d1 stand on its rows"), "{refused}");
    let printed = work("d1").expect("it is named");
    assert!(
        printed.contains("P-0001 is behind ") && printed.contains("/Door too: "),
        "{printed}"
    );
    let door = format!("{}/Door", desk.0.task());
    let drop = ["word", "P-0002", "--row", &door, "--drop", "d1"];
    desk.decides("team-lead", &drop).expect("it stands there");
}

/// Breaks: let a feature go whose sentence then has no place; or take the change without what will be otherwise.
#[test]
fn a_feature_that_goes_leaves_its_sentence_open() {
    let desk = Worded::new();
    desk.ordered();
    let work = |more: &[&str]| {
        desk.decides(
            "team-lead",
            &[&["work", "P-0001", "--feature", "Files"][..], more].concat(),
        )
    };
    let before = desk.0.decisions();
    let refused = work(&["--otherwise", "nothing"]).expect_err("Talk went");
    assert!(
        refused.contains("have no place") && refused.contains("\n1. Talk to me.\n"),
        "{refused}"
    );
    assert_eq!(desk.0.decisions(), before);
    work(&["--otherwise", "nothing", "--settled", "1"]).expect("it has one");
}

/// Breaks: write a row for an order without a word; ask again for a change of its points; not ask for one of its text; or ask for a row
/// that somebody took.
#[test]
fn a_row_says_what_it_does_otherwise_before_it_stands() {
    let desk = Worded::new();
    desk.ordered();
    let before = desk.0.plan();
    let refused = desk.opens("Door", &[]).expect_err("nothing is said");
    for part in ["--otherwise nothing", "P-0001, for ", "1. Talk to me.\n"] {
        assert!(refused.contains(part), "{part}: {refused}");
    }
    assert_eq!(desk.0.plan(), before);
    desk.opens("Door", &["--otherwise", "nothing"])
        .expect("it is said");

    desk.row("Door", &["--set", "points=2"])
        .expect("its text stays");
    let refused = desk
        .row("Door", &["--set", "what=shuts a door"])
        .expect_err("another text");
    assert!(refused.contains("P-0001, for "), "{refused}");
    desk.row(
        "Door",
        &["--set", "what=shuts a door", "--otherwise", "nothing"],
    )
    .expect("it is said");
    desk.row("Room", &["--set", "what=shuts"])
        .expect("it is taken");
    let refused = desk.row("Door", &["--set", "points=1", "--otherwise", "nothing"]);
    assert!(refused.is_err_and(|why| why.contains("no row of this write needs a word")));
}

/// Breaks: let a lead pass over the manager's difference; take a word from another member; say that the owner was asked where
/// nobody reached them; or store one that no question can put.
#[test]
fn a_difference_is_named_by_each_row_that_it_stands_on() {
    let desk = Worded::new();
    let differs = [
        "--asked",
        "Talk=Talk to me.",
        "--no-wish",
        "2-3",
        "--otherwise",
        "Talk: it writes; why: nobody hears",
    ];
    let long = format!("Talk: {}; why: nobody hears", "it writes ".repeat(60));
    let too_long = [&differs[..5], &[long.as_str()]].concat();
    let refused = desk.adds(SAID, "Talk", &too_long).expect_err("too long");
    assert!(refused.contains("say it shorter"), "{refused}");
    assert_eq!(desk.0.decisions(), "");

    let printed = desk.adds(SAID, "Talk", &differs).expect("it is recorded");
    for part in [
        "/Talk: it writes; why: nobody hears\n",
        "is not asked yet: ",
        "`co decision word P-0001` asks again\n",
    ] {
        assert!(printed.contains(part), "{part}: {printed}");
    }
    let refused = desk
        .opens("Door", &["--otherwise", "nothing"])
        .expect_err("d1 stands");
    assert!(refused.contains("P-0001/d1 stand on its rows"), "{refused}");
    desk.opens("Door", &["--otherwise", "d1"])
        .expect("it is named");

    let door = format!("{}/Door", desk.0.task());
    let word = |key: &str| {
        desk.decides(key, &["word", "P-0001", "--row", &door, "--drop", "d1"])
    };
    assert!(word("developer").is_err_and(|why| why.contains("its task's lead")));
    let printed = word("team-lead").expect("the lead's");
    assert!(
        printed.contains("- P-0001/d1 is dropped there\n"),
        "{printed}"
    );
}

impl Worded {
    /// `co plan` with each `from` of the plan as `to`, and `--otherwise <says>`, by the team lead.
    fn rewrites(&self, [from, to]: [&str; 2], says: &str) -> Result<String, String> {
        let plan = self.0.plan();
        let body = self.0.saved("body.md", &plan.replace(from, to));
        let base = self.0.saved("base.md", &plan);
        let line = [
            "plan",
            self.0.task(),
            "plan.md",
            "--body-file",
            &body,
            "--base-file",
            &base,
            "--otherwise",
            says,
        ];
        self.0
            .runs("team-lead", &line)
            .map_err(|why| why.to_string())
    }
}

/// Breaks: put a difference that stands on one row on each row of the same write, so that one dropped comes back; or take one that
/// stands on none of them for said.
#[test]
fn a_write_of_several_rows_leaves_a_difference_on_its_own() {
    let desk = Worded::new();
    let differs = [
        "--asked",
        "Talk=Talk to me.",
        "--no-wish",
        "2-3",
        "--otherwise",
        "Talk: it writes; why: nobody hears",
    ];
    desk.adds(SAID, "Talk", &differs).expect("it is recorded");
    for row in ["Door", "Gate"] {
        desk.opens(row, &["--otherwise", "d1"])
            .expect("it is named");
    }
    let drops = |row: &str| {
        let row = format!("{}/{row}", desk.0.task());
        desk.decides(
            "team-lead",
            &["word", "P-0001", "--row", &row, "--drop", "d1"],
        )
    };
    drops("Door").expect("it stands there");

    desk.rewrites(["opens a door", "shuts a door"], "d1")
        .expect("it stands on one of both");
    let refused = drops("Door").expect_err("it came back");
    assert!(refused.contains("stands on none of the rows"), "{refused}");
    drops("Gate").expect("it stays there");

    let before = desk.0.plan();
    let refused = desk
        .rewrites(["shuts a door", "paints a door"], "d1")
        .expect_err("it stands on none");
    assert!(
        refused.contains("stands on none of these 2 rows"),
        "{refused}"
    );
    assert_eq!(desk.0.plan(), before);
    desk.rewrites(["shuts a door", "paints a door"], "nothing")
        .expect("no row holds it");
}

/// Breaks: record a difference by an older decision that does not cover it; take the word of its writer, or of another member, for a
/// second person's; take an older decision whose words nothing proves; show that one no text, or a sum of one; take the order's id for each of its differences; or say after a doubt that it is settled.
#[test]
fn a_second_person_reads_both_texts_and_answers() {
    let desk = Worded::new();
    desk.0.intake("Writing is fine where nobody hears.\n");
    let line = format!(".tasks/{}/intake.md:1", desk.0.task());
    let rule = |source: &str, words: &str| {
        let rule = [
            "add",
            "--said",
            "2026-11-20",
            "--source",
            source,
            "--settles",
            "s",
            "--task",
            desk.0.task(),
            "--for",
            "company",
            "--ends",
            "replaced",
            "--replaces",
            "none",
            "--words",
            words,
            "--feature",
            "none",
        ];
        desk.decides("manager", &rule).expect("an older one")
    };
    rule(&line, "Writing is fine where nobody hears.");
    rule("chat:2", "Pictures are fine too.");
    let order = |by: &str| {
        let differs = format!("Talk: it writes; why: nobody hears; by {by}");
        let places = ["--asked", "Talk=Talk to me.", "--no-wish", "3"];
        let settled = "2=P-0001: Writing is fine; fits: pictures are written";
        let says = ["--settled", settled, "--otherwise", &differs];
        desk.adds(SAID, "Talk", &[places, says].concat())
    };
    let before = desk.0.decisions();
    let refused = order("P-0001=Singing is fine; fits: it is the same")
        .expect_err("the owner did not say it");
    assert!(refused.contains("did not say"), "{refused}");
    let refused = order("P-0002=Pictures are fine; fits: it is the same")
        .expect_err("nothing proves it");
    assert!(refused.contains("is not proven"), "{refused}");
    assert_eq!(desk.0.decisions(), before);
    let printed =
        order("P-0001=Writing is fine; fits: it is the same").expect("it is recorded");
    for id in ["d1", "d2"] {
        let waits = format!(
            "P-0003/{id}: it waits for a second person, dry-team-lead: `co decision confirm P-0003/{id}`\n"
        );
        assert!(printed.contains(&waits), "{printed}");
    }

    for key in ["manager", "developer"] {
        let refused = desk
            .decides(key, &["confirm", "P-0003/d2"])
            .expect_err("no second person");
        assert!(
            refused.contains("your own word") || refused.contains("waits for another"),
            "{refused}"
        );
    }
    let shown = desk
        .decides("team-lead", &["show", "P-0003", "--said"])
        .expect("it shows");
    for text in [
        "> Writing is fine where nobody hears.\n",
        "> Talk to me. Open the pictures. Thanks.\n",
        "No question of ours is kept with them",
        ", not proven:\n",
        "`co decision confirm P-0003/d2 --doubt",
        // Nothing tells how the differences stand here.
        "said no to another difference from these words is not known now",
    ] {
        assert!(shown.contains(text), "{text}: {shown}");
    }
    let refused = desk
        .decides("team-lead", &["confirm", "P-0003"])
        .expect_err("each by its own id");
    assert!(refused.contains("waits for no confirmation"), "{refused}");
    let told = desk
        .decides("team-lead", &["confirm", "P-0003/d1"])
        .expect("its sentence");
    assert_eq!(told, "P-0003/d1: confirmed: P-0001 settles it\n");
    let doubt = ["confirm", "P-0003/d2", "--doubt", "that was for letters"];
    let told = desk.decides("team-lead", &doubt).expect("a doubt");
    for text in [
        "P-0003/d2: in doubt, so ",
        "P-0003/d1: an older decision settles it",
        "is not asked yet: ",
    ] {
        assert!(told.contains(text), "{text}: {told}");
    }
}
