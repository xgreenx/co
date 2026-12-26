//! What a plan's `shares` column says: the row of another repository, and what both hold to.

use co_store::Plan;

/// What the cell `shares` of a row says, a line each, or why it does not read.
fn read(cell: &str) -> Result<Vec<String>, String> {
    let plan = Plan::from(
        format!("| task | owner | shares | state |\n|---|---|---|---|\n| Marks: they show | free (developer) | {cell} | open |\n")
            .as_str(),
    );
    let row = plan.rows().remove(0);
    let shares = row.shares.map_err(|fault| fault.to_string())?;
    let task = "T-0001".parse().expect("a task");
    let told = shares
        .iter()
        .map(|share| format!("{} | {}", share.with(&task), share.what));
    Ok(told.collect())
}

/// Breaks: part two of them at a comma, or leave the task of a row of the same plan out; or cut what they share at its
/// second colon.
#[test]
fn a_cell_names_each_row_and_what_both_hold_to() {
    assert_eq!(
        read("Stream: the marks, and `page: stream`; T-0002/Sign: the frame"),
        Ok(vec![
            "T-0001/Stream | the marks, and `page: stream`".to_owned(),
            "T-0002/Sign | the frame".to_owned(),
        ])
    );
    for none in ["", "–", "none"] {
        assert_eq!(read(none), Ok(Vec::new()), "{none:?}");
    }
}

/// Breaks: take a row without what it shares, or a sentence for a row's name.
#[test]
fn a_cell_that_names_no_row_or_nothing_shared_does_not_read() {
    for cell in [
        "Stream",
        "Stream:",
        ": the marks",
        "the stream: its marks",
        "T-2/: a",
    ] {
        let why = read(cell).expect_err(cell);
        assert!(why.starts_with(&format!("`{}`", cell.trim())), "{why}");
    }
}
