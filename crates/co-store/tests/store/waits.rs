//! What a plan's rows wait for, as their `after` column and their state say it.

use co_store::{Need, Outside, Plan, Row, What};

/// The rows of a plan whose lines give the label, the owner, the `after` cell and the state.
fn rows(lines: &[&str]) -> Vec<Row> {
    let table = "| task | owner | after | state |\n|---|---|---|---|\n".to_owned();
    Plan::from((table + &lines.join("\n")).as_str()).rows()
}

/// Why nobody can start the row `id` of `own`, where T-0002's plan has the rows `other`; empty for a row to start.
fn wait(own: &[Row], other: &[Row], id: &str) -> String {
    let row = own.iter().find(|row| row.id() == id).expect("the row");
    let wait = row.wait(
        own,
        |task| (task.as_str() == "T-0002").then_some(other),
        &Outside::default(),
    );
    wait.map(|wait| wait.to_string()).unwrap_or_default()
}

/// Break: let the end of one name open the row, or read the rows of its own plan alone.
#[test]
fn a_row_waits_until_every_name_of_its_after_cell_is_done() {
    let last = "| Last | dev-1 | after `Mark`, T-0002 Runs | waiting |";
    let (open, done) = (
        rows(&["| Mark: it | dev-1 | | open |", last]),
        rows(&["| Mark: it | dev-1 | none | done |", last]),
    );
    let (runs, ran) = (
        rows(&["| Runs | dev-2 | | open |"]),
        rows(&["| Runs | dev-2 | | done (merged) |"]),
    );
    assert_eq!(wait(&open, &runs, "Last"), "waits for `Mark`, `T-0002 Runs`");
    assert_eq!(wait(&done, &runs, "Last"), "waits for `T-0002 Runs`");
    assert_eq!(wait(&open, &ran, "Last"), "waits for `Mark`");
    assert_eq!(wait(&done, &ran, "Last"), "");
}

/// Break: take a row that was given up for one that is done, or pass over a name that no plan has.
#[test]
fn a_name_that_never_comes_holds_the_row() {
    let own = rows(&[
        "| Mark | dev-1 | | dropped |",
        "| Last | dev-1 | Mark | open |",
        "| Typo | dev-1 | Mrak and T-0009 Runs | open |",
    ]);
    assert_eq!(wait(&own, &[], "Last"), "waits for `Mark` (dropped)");
    assert_eq!(
        wait(&own, &[], "Typo"),
        "waits for `Mrak` (no such row), `T-0009 Runs` (no such row)"
    );
}

/// Break: take a day or a release's page for a row's name, or open the row while the day is still ahead.
#[test]
fn a_day_a_release_and_an_unknown_request_hold_the_row() {
    let (request, release) = (
        "https://github.com/o/r/pull/7",
        "https://github.com/o/r/releases/tag/v1.2",
    );
    let own = rows(&[&format!(
        "| Last | dev-1 | 2026-12-31, {release} and <{request}> | waiting |"
    )]);
    let said = format!("waits for `2026-12-31`, `{release}`, `{request}` (linked in no task)");
    assert_eq!(wait(&own, &[], "Last"), said);
}

/// Break: take a draft's page for a release's, and the row waits for good for an address that goes.
#[test]
fn a_drafts_page_never_comes() {
    let draft = "https://github.com/o/r/releases/tag/untagged-0a1b2c";
    let own = rows(&[&format!("| Last | dev-1 | {draft} | waiting |")]);
    assert_eq!(wait(&own, &[], "Last"), format!("waits for `{draft}` (a draft's page)"));
}

/// Breaks, each in turn: keep the signs as a browser writes them, and GitHub is asked for a tag that no release has; or
/// take a space into the tag, and the name does not read back from a log.
#[test]
fn a_releases_page_names_its_tag_as_git_has_it() {
    let page = Need::of("https://github.com/acme/site/releases/tag/%40acme%2Fsite%401.2.0");
    assert_eq!(page.what, Need::of("release:acme/site@@acme/site@1.2.0").what);
    assert!(matches!(page.what, What::Release(_)), "{page:?}");
    let spaced = Need::of("https://github.com/acme/site/releases/tag/v1%20beta");
    assert!(matches!(spaced.what, What::Row { .. }), "{spaced:?}");
}

/// Break: open a parked row with what it names, or a waiting one whose table has no `after` column to read.
#[test]
fn a_state_a_person_wrote_holds_the_row_whatever_it_names() {
    let own = rows(&["| Mark | dev-1 | | done |", "| Later | dev-1 | Mark | parked (a yes) |"]);
    assert_eq!(wait(&own, &[], "Later"), "is parked (a yes)");
    let old = "| task | owner | runs in parallel with | state |\n|---|---|---|---|\n| Mark | dev-1 | any | done |\n\
               | Later | dev-1 | after Mark | waiting |\n";
    assert_eq!(wait(&Plan::from(old).rows(), &[], "Later"), "is waiting");
}

/// Break: look for each row's first word in a sentence, and a label that begins with `the` holds every row that says it.
#[test]
fn a_first_word_in_small_letters_names_no_row_in_a_sentence() {
    let old = "| task | owner | runs in parallel with | state |\n|---|---|---|---|\n| the fee page | dev-1 | any | open \
               |\n| Mark | dev-1 | any | open |\n| Later | dev-1 | after the release and Mark | open |\n";
    assert_eq!(wait(&Plan::from(old).rows(), &[], "Later"), "waits for `Mark`");
}

/// Break: write the state into the first table alone, or into every row of the id.
#[test]
fn a_new_state_changes_its_row_alone() {
    let text = "| task | owner |\n|---|---|\n| A | dev-1 |\n\n| task | state | owner |\n|---|---|---|\n| A: one | open | \
                dev-1 |\r\n| A: two | open | dev-2 |\n";
    let plan = Plan::from(text);
    let row = plan.named(&["A", "one"]).remove(0);
    assert_eq!(
        plan.with_state(&row, "done"),
        text.replace("| A: one | open |", "| A: one | done |")
    );
}
