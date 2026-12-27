//! The main branch of a company without a repository on GitHub.

use std::error::Error;

use co_cli::main_head::MainHead;
use co_command::git::GitShimError;
use co_core::{
    Env,
    company::remote,
};
use co_fixtures::{
    github::Repo as _,
    renamed::Renamed,
};
use co_github::{
    Git,
    GitReads as _,
    PinState,
};
use tempfile::TempDir;

/// The suite runs this again as a program of such a company, whose checkout has an `origin` that leads nowhere and another
/// main of it. Breaks: read or fetch origin's main there; or name an address on GitHub made of the company's local name.
#[test]
fn main_is_the_checkout_s_own_without_a_remote() -> Result<(), Box<dyn Error>> {
    if remote() {
        return Ok(Renamed::alone()?
            .passes(&["alone::main_is_the_checkout_s_own_without_a_remote"])?);
    }
    let folder = TempDir::new()?;
    let main = folder.path();
    main.init("main");
    main.run(&["commit", "-q", "--allow-empty", "-m", "first"]);
    let first = main.head();
    main.run(&["commit", "-q", "--allow-empty", "-m", "second"]);
    let second = main.head();
    main.run(&["remote", "add", "origin", "/nowhere"]);
    main.run(&["update-ref", "refs/remotes/origin/main", &first]);
    main.run(&["switch", "-q", "-c", "work"]);
    main.run(&["commit", "-q", "--allow-empty", "-m", "unmerged"]);
    let unmerged = main.head();

    let env = Env::current();
    let head = MainHead::of(&env, main);
    assert_eq!(head.pin()?, second);
    assert_eq!(head.newest()?, second);
    let git = Git::new("git");
    assert_eq!(git.pin_state(main, &second.parse()?)?, PinState::Merged);
    assert_eq!(git.pin_state(main, &unmerged.parse()?)?, PinState::Unmerged);
    let refused = GitShimError::Settings {
        command: "config".to_owned(),
    };
    let refused = refused.to_string();
    assert!(refused.contains("`git clone ~/company`"), "{refused}");
    Ok(())
}
