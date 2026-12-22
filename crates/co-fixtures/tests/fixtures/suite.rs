//! `Suite`: one test's temporary folder, removed when the suite drops.

use co_fixtures::Suite;
use std::error::Error;

#[test]
fn a_suite_opens_an_empty_folder_and_removes_it_on_drop() -> Result<(), Box<dyn Error>> {
    let suite = Suite::open()?;
    let root = suite.root().to_path_buf();
    assert_eq!(std::fs::read_dir(&root)?.count(), 0);
    drop(suite);
    assert!(!root.exists());
    Ok(())
}
