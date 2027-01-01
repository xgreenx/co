//! `co callers unsorted`: the files that some entry points reach and nobody sorted, and the list of a merge's own.

use std::{
    collections::BTreeSet,
    env,
    error::Error,
    fs::{
        self,
        File,
    },
    iter,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    time::{
        Duration,
        SystemTime,
    },
};

use co_callers::{
    Index,
    Shelf,
    Starts,
};
use co_cli::cmd::{
    daemon::pressing::LiveLines,
    update::CommandPath,
};
use co_core::{
    Home,
    daemon::{
        Route as _,
        StoreId,
    },
};
use co_fixtures::{
    Program as _,
    github::FakeGitHub,
};
use co_github::{
    CarryRoute,
    Gh,
};
use co_watch::{
    duty::Duty as _,
    lints::{
        LintStopsRoute,
        Lints,
    },
    selfmerge::SelfMerging,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use tempfile::TempDir;

use crate::{
    done::Done,
    ran::short_home,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// The newest commit of the main branch, the one before it, and one that a merge brought beside them.
const NEWEST: &str = "1111111111111111111111111111111111111111";
const BEFORE: &str = "2222222222222222222222222222222222222222";
const BESIDE: &str = "3333333333333333333333333333333333333333";
const STARTS: &str = "commands = [\"send\"]\nfiles = [\"crates/post/src/served.rs\"]\n";

/// A company whose GitHub has `acme/station`, with a list of entry points there.
struct World(TempDir);

impl World {
    fn new(starts: &str) -> Outcome<World> {
        World::merged(starts, SignedDuration::ZERO)
    }

    /// The same where the request of the newest commit merged so long `ago`.
    fn merged(starts: &str, ago: SignedDuration) -> Outcome<World> {
        let at = (Timestamp::now() - ago).strftime("%Y-%m-%dT%H:%M:%SZ");
        let world = World(short_home());
        fs::create_dir(world.at("tasks"))?;
        fs::create_dir(world.at("tools"))?;
        let commit = |commit: &str, parent: &str| {
            format!(
                r#"{{"oid":"{commit}","tree":{{"oid":"{commit}"}},"parents":{{"nodes":[{{"oid":"{parent}"}}]}},"associatedPullRequests":{{"nodes":[{{"number":7}}]}}}}"#
            )
        };
        let history = [
            commit(NEWEST, BEFORE),
            commit(BESIDE, BEFORE),
            commit(BEFORE, BEFORE),
        ];
        let history = history.join(",");
        let starts = serde_json::to_string(starts)?;
        world.at("tools/gh").stand_in(&format!(
            "#!/bin/sh\ncase \"$*\" in\n*history*) cat <<'END'\n{{\"data\":{{\"repository\":{{\"object\":{{\"history\":{{\"nodes\":[{history}]}}}}}}}}}}\nEND\n;;\n\
             *mergedAt*) cat <<'END'\n{{\"data\":{{\"p0\":{{\"pullRequest\":{{\"state\":\"MERGED\",\"title\":\"One\",\
             \"author\":{{\"login\":\"somebody\",\"__typename\":\"User\"}},\"authorAssociation\":\"MEMBER\",\"mergedAt\":\"{at}\",\
             \"mergedBy\":null,\"closedAt\":\"{at}\",\"baseRefName\":\"main\",\"headRefName\":\"change\",\
             \"isCrossRepository\":false,\"changedFiles\":1,\"additions\":1,\"deletions\":0,\"headRefOid\":\"{NEWEST}\",\"mergeCommit\":{{\"oid\":\"{NEWEST}\"}}}}}}}}}}\nEND\n;;\n\
             *graphql*) cat <<'END'\n{{\"data\":{{\"repository\":{{\"commit\":{{\"oid\":\"{NEWEST}\"}},\"file\":{{\"text\":{starts}}}}}}}}}\nEND\n;;\n\
             *) echo '{{\"default_branch\":\"main\"}}';;\nesac\n"
        ))?;
        Ok(world)
    }

    fn at(&self, name: &str) -> PathBuf {
        self.0.path().join(name)
    }

    fn state(&self) -> Outcome<PathBuf> {
        Ok(Home::at(self.0.path()).state_dir(&StoreId::of(&self.at("tasks"))?))
    }

    /// Keeps an index of `commit` with `items`, as the daemon does.
    fn indexed(&self, commit: &str, items: &[String]) -> Outcome {
        let index = format!(r#"{{"commit":"{commit}","items":[{}]}}"#, items.join(","));
        let shelf = Shelf::of(&self.state()?, &"acme/station".parse()?);
        Ok(shelf.keep(&Index::read(index.as_bytes())?, None)?)
    }

    /// `co callers unsorted` of that list, with `args` behind it.
    fn unsorted(&self, args: &[&str]) -> Outcome<Done> {
        let path = env::var_os("PATH").unwrap_or_default();
        let paths = iter::once(self.at("tools")).chain(env::split_paths(&path));
        let done = Command::new(env!("CARGO_BIN_EXE_co"))
            .args(["callers", "unsorted", "acme/station", "starts.toml"])
            .args(["--importance", "gate"])
            .args(args)
            .env("PATH", env::join_paths(paths)?)
            .env("CO_STORE", self.at("tasks"))
            .env("HOME", self.0.path())
            .env("CLAUDE_CODE_HOST_SESSION_ID", "local_reader")
            .current_dir(self.0.path())
            .output()?;
        Done::of(done)
    }
}

/// An item of `file`, called by the items `callers`, each by its number and how it names this one.
fn item(file: &str, more: &str, callers: &[(u32, &str)]) -> String {
    let callers = callers
        .iter()
        .map(|(by, how)| format!(r#"{{"by":{by},"line":1,"how":"{how}"}}"#));
    let callers = callers.collect::<Vec<_>>().join(",");
    format!(
        r#"{{"name":"{file}","at":{{"file":"{file}","line":1}},"first":1,"last":2,"what":"function","tested":false,{more},"callers":[{callers}]}}"#
    )
}

/// The code of a station: `send` calls `sent.rs`, which calls `deep.rs`, a test and, by a trait, `other.rs`; `served.rs` calls
/// itself and `below.rs`, and a test in it `mock.rs`; and nobody calls `alone.rs`. The code of `deep.rs` stands at the root.
fn station() -> Vec<String> {
    let code = r#""test":false,"entry":null"#;
    vec![
        item(
            "crates/post/src/send.rs",
            r#""test":false,"entry":["command","send"]"#,
            &[],
        ),
        item("crates/post/src/sent.rs", code, &[(0, "Named")]),
        item("src/deep.rs", code, &[(1, "Named"), (2, "Named")]),
        item(
            "crates/post/src/checks.rs",
            r#""test":true,"entry":null"#,
            &[(1, "Named")],
        ),
        item("crates/post/src/other.rs", code, &[(1, "Trait")]),
        item("crates/post/src/served.rs", code, &[(5, "Named")]),
        item("crates/post/src/below.rs", code, &[(5, "Named")]),
        item("crates/post/build.rs", code, &[(1, "Named")]),
        item("crates/post/src/alone.rs", code, &[]),
        item(
            "crates/post/src/served.rs",
            r#""test":true,"entry":null"#,
            &[],
        ),
        item("crates/post/src/mock.rs", code, &[(9, "Named")]),
    ]
}

/// Breaks: follow a call by a trait or into a test, stop below the first call, leave out the files that are named, tell a
/// file that the list here carries, or one that a test in a named file calls; or miss a file at the root of the repository.
#[test]
fn a_file_that_the_entry_points_reach_is_told_until_somebody_sorts_it() -> Outcome {
    let world = World::new(STARTS)?;
    world.indexed(NEWEST, &station())?;
    let told = world.unsorted(&[])?;
    let files = ["below", "send", "sent", "served"]
        .map(|file| format!("crates/post/src/{file}.rs"));
    let files = [&files[..], &["src/deep.rs".to_owned()]].concat();
    let lines: Vec<_> = files.iter().map(|file| format!("- `{file}`\n")).collect();
    assert_eq!(
        told.stdout,
        format!(
            "**The entry points of `starts.toml` newly reach 5 files of `acme/station` that nobody has sorted,** at {NEWEST}:\n{}",
            lines.concat()
        ),
        "{told}"
    );

    fs::write(world.at("carried"), files.join("\n"))?;
    let told = world.unsorted(&["--carried", "carried"])?;
    assert_eq!((told.code, told.stdout.as_str()), (Some(0), ""), "{told}");
    Ok(())
}

/// Breaks: say nothing where a name is gone, where the walk ends as it begins, or where nobody reads the main branch.
#[test]
fn a_walk_that_nobody_can_trust_says_why() -> Outcome {
    let world = World::new(STARTS)?;
    let none = world.unsorted(&[])?;
    assert!(none.stdout.contains("none of the newest commits"), "{none}");
    // A commit that a merge brought is none of the main branch.
    world.indexed(BESIDE, &station())?;
    let none = world.unsorted(&[])?;
    assert!(none.stdout.contains("none of the newest commits"), "{none}");

    let mut quiet = station();
    quiet.truncate(1);
    quiet.push(item(
        "crates/post/src/served.rs",
        r#""test":false,"entry":null"#,
        &[],
    ));
    world.indexed(NEWEST, &quiet)?;
    let told = world.unsorted(&[])?;
    assert!(
        told.stdout.contains("no call from any of the starts"),
        "{told}"
    );

    let world = World::new(
        "commands = [\"send\", \"post\"]\nduties = [\"ring\"]\nroutes = [\"way\"]\nfiles = [\"src/a.rs\"]\n",
    )?;
    world.indexed(NEWEST, &station())?;
    let told = world.unsorted(&[])?;
    let names = "does not know the command `post`, the duty `ring`, the file `src/a.rs`, the route `way`.";
    assert!(told.stdout.contains(names), "{told}");
    Ok(())
}

/// Breaks: read an older index without a word though the commit after it has waited for a day; or say so where the index is
/// old and that commit new, as after a day without a push.
#[test]
fn a_commit_that_waits_a_day_for_its_index_is_told() -> Outcome {
    let late = format!(
        "The newest index of `acme/station` is of {BEFORE}, and the commit after it has waited 30 hours for one."
    );
    for (hours, is_late) in [(1, false), (30, true)] {
        let world = World::merged(STARTS, SignedDuration::from_hours(hours))?;
        world.indexed(BEFORE, &station())?;
        for entry in fs::read_dir(world.state()?.join("indexes/acme/station"))? {
            let then = SystemTime::now() - Duration::from_secs(48 * 60 * 60);
            File::open(entry?.path())?.set_modified(then)?;
        }
        let told = world.unsorted(&[])?;
        assert_eq!(told.stdout.starts_with(&late), is_late, "{told}");
        assert!(told.stdout.contains("**The entry points"), "{told}");
    }
    Ok(())
}

/// Break: rename a command, a duty, a route or a file and leave its old name in the list, which then finds nothing.
#[test]
fn each_name_of_the_list_of_a_merge_is_one_of_ours() -> Outcome {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR"));
    let list = fs::read_to_string(crates.join("merges.toml"))?;
    let Starts {
        commands,
        duties,
        routes,
        files,
    } = toml::from_str(&list)?;
    let every: BTreeSet<String> = CommandPath::every()
        .iter()
        .map(ToString::to_string)
        .collect();
    let gone: Vec<_> = commands.difference(&every).collect();
    assert!(gone.is_empty(), "no such command: {gone:?}");
    let ours = |names: &[&str]| names.iter().map(|name| (*name).to_owned()).collect();
    let known: BTreeSet<String> = ours(&[
        Lints::<Gh>::NAME,
        SelfMerging::<Gh, LiveLines, FakeGitHub>::NAME,
    ]);
    assert_eq!(duties, known, "name the type of a new duty here");
    let known: BTreeSet<String> = ours(&[CarryRoute::NAME, LintStopsRoute::NAME]);
    assert_eq!(routes, known, "name the type of a new route here");
    let gone: Vec<_> = files
        .iter()
        .filter(|file| !crates.join("../..").join(file).is_file())
        .collect();
    assert!(gone.is_empty(), "no such file: {gone:?}");
    Ok(())
}
