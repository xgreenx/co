//! `co callers`: an index is kept, and a change is answered by it.

use std::collections::BTreeMap;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

use co_callers::{Answer, Index, Shelf, TraceShelf, Traces};
use co_cli::Company;
use co_cli::cmd::callers::InClone;
use co_core::daemon::StoreId;
use co_core::{Build, Env, Home, SystemClock};
use co_fixtures::github::{Repo as _, opened};
use co_fixtures::tasks::commit_id;
use co_github::{FetchLogin, PullRequest, Source};
use co_review::answers::Callers as _;
use co_review::change::{AtHand, Checkout};
use tempfile::TempDir;

use crate::done::Done;

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// What an index says that an indexer made without compiling the code.
const GAP: &str = "Many calls are missing: the code was read, not compiled.\n";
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
        self.co_as("local_reader", args)
    }

    /// `co callers <args>` run from `session`.
    fn co_as(&self, session: &str, args: &[&str]) -> Outcome<Done> {
        let mut command = Command::new(env!("CARGO_BIN_EXE_co"));
        command
            .arg("callers")
            .args(args)
            .env("CO_STORE", self.folder.path().join("tasks"))
            .env("HOME", self.folder.path())
            .env("CLAUDE_CODE_HOST_SESSION_ID", session)
            .current_dir(self.folder.path().join("station"));
        Done::of(command.output()?)
    }

    /// The daemon's folder.
    fn state(&self) -> Outcome<PathBuf> {
        let id = StoreId::of(&self.folder.path().join("tasks"))?;
        Ok(Home::at(self.folder.path()).state_dir(&id))
    }

    /// Keeps an index with `items` of the base, as the daemon does.
    fn indexed(&self, items: &str) -> Outcome {
        let index = format!(
            r#"{{"commit":"{}","items":[{items}],"traits":[],"test_modules":[]}}"#,
            self.base
        );
        Ok(Shelf::of(&self.state()?, &"acme/station".parse()?).keep(&Index::read(index.as_bytes())?)?)
    }
}

/// Breaks: keep an index by hand where another session reads it, or in the daemon's folder, which a lock closes.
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

    assert!(!world.state()?.exists(), "nothing is written in the daemon's folder");

    let answered = world.co(&["of"])?;
    let short = &world.base[..7];
    let expected = format!("No entry point known for 1: fresh.\nBy the index of {short}.\n{GAP}");
    assert_eq!(answered.stdout, expected, "{answered}");
    let named = world.co(&["of", "--names"])?;
    let expected = format!("fresh, src/main.rs:3\n  no caller known\nBy the index of {short}.\n{GAP}");
    assert_eq!(named.stdout, expected, "{named}");
    let other = world.co_as("local_other", &["of"])?;
    assert!(other.stderr.contains("there is no index of"), "{other}");
    Ok(())
}

/// Breaks: look for the head in the reader's clone alone; start from the main that the clone last fetched, and what
/// others merged since counts as the change's; or follow it by an index that a member made.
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
    let follow = || {
        let here = InClone::at(&company, &clone).ok_or("no clone")?;
        let followed = here.over(at_hand.checkout(), &pull);
        Ok::<_, &str>(followed.reaches(&pull.reference, &pull.head_sha))
    };
    let by_hand = follow()?;
    assert!(matches!(by_hand, Some(Answer::NoIndex { .. })), "{by_hand:?}");
    world.indexed("")?;
    let followed = follow()?;
    let Some(Answer::Reaches(reaches)) = followed else {
        return Err(format!("not followed: {followed:?}").into());
    };
    let changed: Vec<&str> = reaches.changed.iter().map(|one| one.name.as_str()).collect();
    assert_eq!(changed, ["fresh"]);
    Ok(())
}

#[test]
fn every_trace_is_printed_on_its_own_line() -> Outcome {
    let world = World::new()?;
    let (clone, pr) = (
        world.folder.path().join("station"),
        "https://github.com/acme/station/pull/7",
    );
    fs::write(
        clone.join("src/main.rs"),
        format!("{CODE}\nfn fresh() {{\n    1;\n}}\n"),
    )?;
    let head = clone.commit_all("a function");
    fs::write(world.folder.path().join("empty.scip"), "")?;
    world.co(&["keep", "../empty.scip", &world.base])?;
    let short = &world.base[..7];

    let answered = world.co(&["traces"])?;
    let expected = format!("fresh, src/main.rs:3: no entry point known\nBy the index of {short}.\n{GAP}");
    assert_eq!(answered.stdout, expected, "{answered}");
    let other = world.co(&["traces", "--name", "other"])?;
    assert!(other.stdout.starts_with("It changes no such function"), "{other}");
    let refused = world.co(&["traces", pr])?;
    assert_eq!(refused.code, Some(1), "{refused}");
    assert!(refused.stderr.contains("no traces of"), "{refused}");

    // Twelve ways up from `fresh`, each by a caller of its own to the command `go`.
    let step =
        |n| format!(r#"{{"name":"by{n}","at":{{"file":"src/main.rs","line":{n}}},"body":{{"start":1,"end":2}}}}"#);
    let items: Vec<String> = (2..14).map(step).collect();
    let calls = (1..13).map(|n| format!(r#"{{"to":0,"by":{n},"line":{n}}},{{"to":{n},"by":13,"line":20}}"#));
    let calls: Vec<String> = calls.collect();
    let place = r#""at":{"file":"src/main.rs","line":3},"body":{"start":3,"end":6}"#;
    let text = format!(
        r#"{{"form":1,"head":"{head}","index":"{head}","behind":0,"items":[{{"name":"fresh",{place},"changed":true}},{},
        {{"name":"main",{place},"entry":{{"kind":"command","name":"go","tested":true}}}}],"calls":[{}]}}"#,
        items.join(","),
        calls.join(",")
    );
    TraceShelf::of(&world.state()?, &pr.parse()?).keep(&Traces::read(text.as_bytes())?)?;
    let few = world.co(&["traces", pr])?;
    let shortest = "The traces of its commit @HEAD@, the last one that has them.\nfresh, src/main.rs:3: 12 traces\n  the shortest from 1 of 1 entry points:\n  command `go`: main, src/main.rs:20 > ";
    let shortest = shortest.replace("@HEAD@", &head[..7]);
    assert!(few.stdout.starts_with(&shortest), "{few}");
    assert!(
        few.stdout
            .contains(&format!("`co callers traces {pr} --name 'fresh' --all`")),
        "{few}"
    );
    let all = world.co(&["traces", pr, "--name", "fresh", "--all"])?;
    assert_eq!(all.stdout.matches("command `go`: ").count(), 12, "{all}");
    Ok(())
}

/// Break: leave `--since` out of the command for the rest, and it tells of another change.
#[test]
fn the_command_for_the_rest_starts_where_this_one_did() -> Outcome {
    let world = World::new()?;
    let clone = world.folder.path().join("station");
    fs::write(clone.join("src/main.rs"), "fn main() {\n    1;\n}\n")?;
    clone.commit_all("a longer main");
    let main = r#"{"name":"main","at":{"file":"src/main.rs","line":1},"first":1,"last":1,"is_type":false,"test":false,
        "entry":["command","go"],"tested":true,"callers":[]}"#;
    world.indexed(main)?;
    let told = world.co(&["traces", "--since", &world.base, "--most", "0"])?;
    let rest = format!("`co callers traces HEAD --since {} --name 'main' --all`", world.base);
    assert!(told.stdout.contains(&rest), "{told}");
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
