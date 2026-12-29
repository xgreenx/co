//! What a git with the switches of `co` answers.

use std::{
    error::Error,
    ffi::OsString,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    RunError,
    SteadyGit,
};
use co_fixtures::Program as _;

/// `git status` by a git that names itself `version` and refuses each other command as one that it can't read.
fn status_by(version: &str) -> Result<Result<Done, RunError>, Box<dyn Error>> {
    let bin = tempfile::tempdir()?;
    bin.path().join("git").script(&format!(
        "#!/bin/sh\n[ \"$*\" = version ] && echo '{version}' && exit\necho 'unknown option' >&2\nexit 129\n"
    ))?;
    let mut env = Env::current();
    let path: OsString = format!("{}:/usr/bin:/bin", bin.path().display()).into();
    env.0.insert("PATH".into(), path);
    let status = Command::git(["status"], Duration::from_secs(30)).env(env);
    Ok(SteadyGit::default().run(&status))
}

/// Break: give back what git said, and whoever reads it finds git's usage in place of what to do.
#[test]
fn a_git_that_is_too_old_is_named_with_the_version_it_needs() -> Result<(), Box<dyn Error>>
{
    let old = status_by("git version 2.39.5 (Apple Git-154)")?;
    let said = old.map(|_| ()).map_err(|error| error.to_string());
    let needs = "git 2.39 is too old, co needs 2.42 or later: \
                 where it is Apple's, update Xcode or its command line tools";
    assert_eq!(said, Err(needs.to_owned()));
    Ok(())
}

/// Break: take each command that git can't read for one of an old git, and its own words are lost.
#[test]
fn a_git_that_is_new_enough_answers_in_its_own_words() -> Result<(), Box<dyn Error>> {
    for version in ["git version 2.42.0", "a git of another make"] {
        let done = status_by(version)??;
        assert_eq!(
            (done.code, done.said().as_str()),
            (Some(129), "unknown option"),
            "{version}"
        );
    }
    Ok(())
}
