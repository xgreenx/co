//! `co callers`: an index is kept, and a change is answered by it.

use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::process::Command;

use co_callers::Answer;
use co_cli::Company;
use co_cli::cmd::callers::InClone;
use co_core::{Build, Env, SystemClock};
use co_fixtures::github::{Repo as _, opened};
use co_fixtures::tasks::commit_id;
use co_github::{FetchLogin, PullRequest, Source};
use co_review::answers::Callers as _;
use co_review::change::{AtHand, Checkout};
use tempfile::TempDir;

use crate::done::Done;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The one file of the clone, before its change.
const CODE: &str = "fn main() {}\n";

/// A clone whose origin is `acme/station`, beside a store.
struct World {
    folder: TempDir,
    base: String,
}

impl World {
    fn new() -> Outcome<World> {
        let folder = tempfile::tempdir()?;
        fs::create_dir(folder.path().join("tasks"))?;
        let clone = folder.path().join("station");
        fs::create_dir_all(clone.join("src"))?;
        clone.init("main");
        clone.run(&["remote", "add", "origin", "https://github.com/acme/station.git"]);
        fs::write(clone.join("src/main.rs"), CODE)?;
        fs::write(clone.join("callers.toml"), "entry = []\n")?;
        let base = clone.commit_all("a station");
        clone.run(&["update-ref", "refs/remotes/origin/main", &base]);
        Ok(World { folder, base })
    }

    /// `co callers <args>` in the clone.
    fn co(&self, args: &[&str]) -> Outcome<Done> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_co"));
        command
            .arg("callers")
            .args(args)
            .env("CO_STORE", self.folder.path().join("tasks"))
            .env("HOME", self.folder.path())
            .current_dir(self.folder.path().join("station"));
        Done::of(command.output()?)
    }
}

#[test]
fn a_change_is_answered_once_its_base_has_an_index() -> Outcome {
    let world = World::new()?;
    let clone = world.folder.path().join("station");
    fs::write(
        clone.join("src/main.rs"),
        format!("{CODE}\nfn fresh() {{\n    1;\n}}\n"),
    )?;
    clone.commit_all("a function");

    let refused = world.co(&["of"])?;
    assert_eq!(refused.code, Some(1), "{refused}");
    assert!(refused.stderr.contains("there is no index of"), "{refused}");

    // An indexer that found nothing writes nothing.
    fs::write(world.folder.path().join("empty.scip"), "")?;
    let kept = world.co(&["keep", "../empty.scip", &world.base])?;
    assert_eq!(kept.code, Some(0), "{kept}");

    let answered = world.co(&["of"])?;
    let short = &world.base[..7];
    let expected = format!("No entry point known for 1: fresh.\nBy the index of {short}.\n");
    assert_eq!(answered.stdout, expected, "{answered}");
    let named = world.co(&["of", "--names"])?;
    let expected = format!("fresh, src/main.rs:3\n  no caller known\nBy the index of {short}.\n");
    assert_eq!(named.stdout, expected, "{named}");
    Ok(())
}

/// Breaks: look for the head in the reader's clone alone; or start from the main that the clone last fetched, and what
/// others merged since counts as the change's.
#[test]
fn a_change_that_the_reader_s_clone_lacks_is_followed_from_its_own_base() -> Outcome {
    let world = World::new()?;
    let folder = world.folder.path();
    let clone = folder.join("station");
    let github = folder.join("github/acme/station.git");
    fs::create_dir_all(folder.join("github/acme"))?;
    clone.copy_to(&github);
    fs::write(github.join("src/other.rs"), "fn merged() {\n    1;\n}\n")?;
    let base = github.commit_all("somebody else's");
    fs::write(
        github.join("src/main.rs"),
        format!("{CODE}\nfn fresh() {{\n    2;\n}}\n"),
    )?;
    let head = github.commit_all("the change");
    fs::write(folder.join("empty.scip"), "")?;
    let kept = world.co(&["keep", "../empty.scip", &world.base])?;
    assert_eq!(kept.code, Some(0), "{kept}");

    let vars = [("CO_STORE", folder.join("tasks")), ("HOME", folder.to_owned())];
    let vars = vars.map(|(name, value)| (OsString::from(name), value.into_os_string()));
    let env = Env(BTreeMap::from(vars));
    let company = Company::new(&env, Build::compiled(), SystemClock);
    let pull = PullRequest {
        base_sha: Some(commit_id(&base)),
        ..opened("https://github.com/acme/station/pull/1".parse()?, &head)
    };
    let source = Source {
        address: format!("file://{}/", folder.join("github").display()),
        protocol: "file",
        login: FetchLogin::Nobody,
    };
    let at_hand = AtHand::of(
        Checkout::at(&clone),
        &source,
        &pull.reference.repo,
        &[&pull.head_sha, &commit_id(&base)],
    );
    let here = InClone::at(&company, &clone).ok_or("no clone")?;
    let followed = here
        .over(at_hand.checkout(), &pull)
        .reaches(&pull.reference, &pull.head_sha);
    let Some(Answer::Reaches(reaches)) = followed else {
        return Err(format!("not followed: {followed:?}").into());
    };
    let changed: Vec<&str> = reaches.changed.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(changed, ["fresh"]);
    Ok(())
}

#[test]
fn a_file_that_is_no_index_is_refused_by_its_name() -> Outcome {
    let world = World::new()?;
    fs::write(world.folder.path().join("broken.scip"), "text")?;
    let refused = world.co(&["keep", "../broken.scip", &world.base])?;
    assert_eq!(refused.code, Some(1), "{refused}");
    assert!(refused.stderr.contains("no SCIP index"), "{refused}");
    Ok(())
}
