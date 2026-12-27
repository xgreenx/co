//! Which row of a plan a name stands for where one of its rows is written.

use co_store::{
    Plan,
    RowError,
};

/// Breaks: take the first of two rows with one name, or the finished one before the open one.
#[test]
fn a_name_stands_for_its_one_open_row() {
    let plan = |rows: &str| format!("| task | owner | state |\n|---|---|---|\n{rows}");
    let done = "| Menu: the first | dev-2 | done |\n";
    let open = "| Menu: the second | dev-3 | open |\n";

    let text = plan(&[done, open].concat());
    let written = Plan::from(text.as_str()).with_cells_of("Menu", &[], Some("It lists."));
    let second = "| Menu: the second It lists. | dev-3 | open |\n";
    assert_eq!(written, Ok(plan(&[done, second].concat())));

    let text = plan(&[open, open].concat());
    let written = Plan::from(text.as_str()).with_cells_of("Menu", &[], Some("It lists."));
    let twice = RowError::Named {
        row: "Menu".to_owned(),
        found: 2,
    };
    assert_eq!(written, Err(twice));
}
