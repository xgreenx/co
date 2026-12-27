//! A file of the company, as origin's main holds it.

use std::{
    error::Error,
    fs,
    path::Path,
};

use co_cli::cmd::slack::merged::Merged;
use co_core::Env;
use co_fixtures::github::Repo;

const FILE: &str = "count";

/// Merges `text` as [`FILE`].
fn merge(root: &Path, text: &str) -> Result<(), Box<dyn Error>> {
    fs::write(root.join(FILE), text)?;
    root.commit_paths(&[FILE], text);
    root.run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    Ok(())
}

/// An edit counts once it is merged, and a merged file that does not read leaves the last that did.
/// Break: read the working tree's file, or drop the arm that keeps the last.
#[test]
fn a_file_is_what_main_last_held_that_reads() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let root = folder.path();
    root.init("main");
    let count = Merged::<u32>::of(Env::current(), root.to_owned(), FILE);

    merge(root, "many")?;
    let refused = count
        .now()
        .expect_err("no number was ever merged")
        .to_string();
    assert!(refused.contains("does not read"), "{refused}");

    merge(root, "1")?;
    fs::write(root.join(FILE), "2")?;
    assert_eq!(count.now()?.value, 1);

    merge(root, "many")?;
    assert_eq!(count.now()?.value, 1);

    merge(root, "3")?;
    assert_eq!(count.now()?.value, 3);
    Ok(())
}

/// Break: take a file that is gone for one that does not read.
#[test]
fn a_file_that_main_lets_go_of_ends_at_once() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let root = folder.path();
    root.init("main");
    let count = Merged::<u32>::of(Env::current(), root.to_owned(), FILE);
    merge(root, "1")?;
    assert_eq!(count.now()?.value, 1);

    root.run(&["rm", "-q", FILE]);
    root.run(&["commit", "-q", "-m", "gone"]);
    root.run(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    let refused = count.now().expect_err("main holds no count").to_string();
    assert!(refused.contains("holds no count"), "{refused}");

    merge(root, "many")?;
    assert!(
        count.now().is_err(),
        "what was let go of does not come back"
    );
    Ok(())
}
