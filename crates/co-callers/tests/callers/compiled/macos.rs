//! What only macOS does.

use std::{
    fs,
    os::unix::fs::symlink,
};

use co_fixtures::github::Repo as _;

use super::{
    Cups,
    FILLS,
    Outcome,
    with_cups,
};
use crate::contracts::Linked as _;

/// Break: lay a submodule's files where a link of the commit leads: a disk that takes both for one name has the link in the
/// folder's place.
#[test]
fn a_submodule_is_not_laid_behind_a_link_of_the_commit() -> Outcome {
    let (cups, program) = (Cups::new()?, with_cups()?);
    program.write("src/lib.rs", FILLS)?;
    let outside = tempfile::tempdir()?;
    symlink(outside.path(), program.path().join("away"))?;
    program.path().run(&["add", "away"]);
    let named = (
        "Away/cups".to_owned(),
        Cups::ADDRESS,
        cups.commits[0].as_str(),
    );
    let commit = program.path().commit_with(&[named]);
    let refused = program.build().run(&commit, &cups.served()).map(drop);
    let refused = refused.expect_err("a link leads out").to_string();
    assert!(refused.contains("leads out of its files"), "{refused}");
    assert_eq!(fs::read_dir(outside.path())?.count(), 0);
    Ok(())
}
