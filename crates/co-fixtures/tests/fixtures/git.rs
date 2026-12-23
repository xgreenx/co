//! The git a suite drives its repositories with.

use std::error::Error;

use co_fixtures::Suite;
use co_fixtures::github::Repo;

/// A person who signs their commits and tags runs the suites too. Break: drop either setting of the fixtures' git, and
/// it asks for a signature `false` never gives.
#[test]
fn a_commit_and_a_tag_ask_for_no_signature() -> Result<(), Box<dyn Error>> {
    let suite = Suite::open()?;
    let repo = suite.root().join("signed");
    repo.init("main");
    for (key, value) in [
        ("commit.gpgsign", "true"),
        ("tag.gpgsign", "true"),
        ("gpg.program", "/usr/bin/false"),
    ] {
        repo.git(&["config", key, value])?;
    }
    repo.git(&["commit", "-q", "--allow-empty", "-m", "one"])?;
    repo.git(&["tag", "-m", "first", "v1"])?;
    assert_eq!(repo.run(&["describe"]), "v1");
    Ok(())
}
