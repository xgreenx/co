//! The task store of a company without a repository on GitHub.

use std::error::Error;

use co_core::{
    Env,
    company::{
        REPOSITORY,
        remote,
    },
};
use co_fixtures::{
    renamed::Renamed,
    store::{
        Clones,
        git,
    },
};
use co_store::{
    origin::Origin,
    store::{
        StoreError,
        Writers,
    },
};

/// The suite runs this again as a program of such a company, in a clone whose `origin` has a task store. Break: go by git's
/// remotes, so that a write takes that store or waits for a push; or make an address on GitHub of the company's name.
#[test]
fn a_store_without_a_remote_takes_nothing_from_origin_and_owes_it_nothing()
-> Result<(), Box<dyn Error>> {
    if remote() {
        return Ok(Renamed::alone()?.passes(&[
            "alone::a_store_without_a_remote_takes_nothing_from_origin_and_owes_it_nothing",
        ])?);
    }
    assert_eq!(REPOSITORY.to_string(), "this.computer/company");
    assert_eq!(Origin::company(&Env::current()), None);

    let clones = Clones::open();
    let other = clones.clone("other");
    git(&other, &["push", "-q", "origin", "HEAD:refs/heads/tasks"]);
    let main = clones.clone("main");
    git(&main, &["fetch", "-q", "origin"]);
    let theirs = git(&main, &["rev-parse", "refs/remotes/origin/tasks"]);
    let store = clones.store(&main, Writers::Any);
    store.log("reminders", "reminder", |_| {
        Ok::<_, StoreError>(vec!["ours".to_owned()])
    })?;

    assert_eq!(store.read_log("reminders")?, "ours\n");
    let ours = git(&main, &["rev-list", "refs/heads/tasks"]);
    assert!(!ours.contains(theirs.trim()), "{ours}");
    assert_eq!(store.unpublished()?, None);
    Ok(())
}
