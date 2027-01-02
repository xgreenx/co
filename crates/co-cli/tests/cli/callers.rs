//! `co callers`: an index is kept, and a change is answered by it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    env,
    error::Error,
    ffi::OsString,
    fs,
    iter,
    num::TryFromIntError,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicBool,
            AtomicUsize,
            Ordering,
        },
    },
};

use co_callers::{
    Answer as Followed,
    Index,
    NoIndex,
    Shelf,
    TraceShelf,
    Traces,
    Why,
};
use co_cli::{
    Company,
    cmd::{
        callers::InClone,
        daemon::compiler::beside::Came,
    },
};
use co_core::{
    Build,
    Env,
    Home,
    Repo,
    SystemClock,
    daemon::{
        Request,
        Route as _,
        StoreId,
    },
};
use co_fixtures::{
    Program as _,
    github::{
        Repo as _,
        opened,
    },
    renamed::Renamed,
    tasks::commit_id,
};
use co_github::{
    FetchLogin,
    PullRequest,
    Source,
};
use co_lints::{
    Find,
    Found,
    Gap,
    Lint,
    Linted,
    Origin,
};
use co_review::{
    answers::Callers as _,
    change::{
        AtHand,
        Checkout,
    },
};
use co_watch::{
    clonetexts::{
        CloneTexts,
        TextsRead,
        TextsRoute,
    },
    lints::{
        LintAsk,
        LintRoute,
    },
    pointed::{
        Before,
        PointAsk,
        PointRoute,
        Pointed,
        Pointing,
    },
};
use jiff::Timestamp;
use serde::Deserialize;
use tempfile::TempDir;

use crate::{
    done::Done,
    ran::short_home,
    run::OpenRequest as _,
    stand_in::{
        Answer,
        StandIn,
    },
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// What an index says that an indexer made without compiling the code.
const GAP: &str = "Many calls are missing: the code was read, not compiled.\n";
/// What an answer says of an index that `co callers keep` kept.
const OWN: &str = " that a member made by hand";
/// The one file of the clone, before its change.
const CODE: &str = "fn main() {}\n";

/// The request that a reader names by its link.
const REQUEST: &str = "https://github.com/acme/station/pull/7";
/// The function `fresh` in an index of the daemon's.
const FRESH: &str = r#"{"name":"fresh","at":{"file":"src/main.rs","line":3},"first":3,"last":5,"what":"function","test":false,
    "tested":false,"callers":[]}"#;

/// A clone whose origin is `acme/station`, beside a store.
struct World {
    folder: TempDir,
    base: String,
    /// The `co` that is asked.
    program: PathBuf,
}

impl World {
    fn new() -> Outcome<World> {
        let folder = short_home();
        fs::create_dir(folder.path().join("tasks"))?;
        let clone = folder.path().join("station");
        fs::create_dir_all(clone.join("src"))?;
        clone.init("main");
        clone.run(&[
            "remote",
            "add",
            "origin",
            "https://github.com/acme/station.git",
        ]);
        fs::write(clone.join("src/main.rs"), CODE)?;
        fs::write(clone.join("callers.toml"), "entry = []\n")?;
        let base = clone.commit_all("a station");
        clone.holds_origins("main", &base);
        Ok(World {
            folder,
            base,
            program: env!("CARGO_BIN_EXE_co").into(),
        })
    }

    /// Keeps the traces of `pr`, between `items` by their `calls`.
    fn keeps(&self, pr: &str, items: &[String], calls: &[String]) -> Outcome {
        let text = format!(
            r#"{{"form":1,"head":"{0}","index":"{0}","items":[{1}],"calls":[{2}]}}"#,
            self.base,
            items.join(","),
            calls.join(",")
        );
        let state = Home::at(self.folder.path())
            .state_dir(&StoreId::of(&self.folder.path().join("tasks"))?);
        TraceShelf::of(&state, &pr.parse()?).keep(&Traces::read(text.as_bytes())?)?;
        Ok(())
    }

    /// `co callers <args>` in the clone.
    fn co(&self, args: &[&str]) -> Outcome<Done> {
        self.co_as("local_reader", args)
    }

    /// `co callers <args>` run from `session`.
    fn co_as(&self, session: &str, args: &[&str]) -> Outcome<Done> {
        self.co_in(&self.folder.path().join("station"), session, args)
    }

    /// The same in the folder `at`.
    fn co_in(&self, at: &Path, session: &str, args: &[&str]) -> Outcome<Done> {
        let mut command = Command::new(&self.program);
        command
            .arg("callers")
            .args(args)
            .env("CO_STORE", self.folder.path().join("tasks"))
            .env("HOME", self.folder.path())
            .env("CLAUDE_CODE_HOST_SESSION_ID", session)
            .current_dir(at);
        Done::of(command.output()?)
    }

    /// `co callers <args>` in the clone, with the programs in `tools` before all others.
    fn co_with(&self, tools: &Path, args: &[&str]) -> Outcome<Done> {
        let path = env::var_os("PATH").unwrap_or_default();
        let paths = iter::once(tools.to_owned()).chain(env::split_paths(&path));
        let mut command = Command::new(&self.program);
        command
            .arg("callers")
            .args(args)
            .env("PATH", env::join_paths(paths)?)
            .env("CO_STORE", self.folder.path().join("tasks"))
            .env("HOME", self.folder.path())
            .env("CLAUDE_CODE_HOST_SESSION_ID", "local_reader")
            .current_dir(self.folder.path().join("station"));
        Done::of(command.output()?)
    }

    /// `co callers <args>` in a folder that is in no clone, with a `gh` that shows [`REQUEST`] from `base` to `head`.
    fn co_elsewhere(&self, (base, head): (&str, &str), args: &[&str]) -> Outcome<Done> {
        self.co_shown((base, head), ("OPEN", (1, 1, 0), "null"), args)
    }

    /// The same where [`REQUEST`] is in `state`, changes as many `files` and has as many lines `added` and `removed`, and merged as `landed`,
    /// GitHub's answer in JSON.
    fn co_shown(
        &self,
        (base, head): (&str, &str),
        (state, (files, added, removed), landed): (&str, (u64, u64, u64), &str),
        args: &[&str],
    ) -> Outcome<Done> {
        let elsewhere = self.folder.path().join("elsewhere");
        let tools = self.folder.path().join("tools");
        fs::create_dir_all(&elsewhere)?;
        fs::create_dir_all(&tools)?;
        tools.join("gh").stand_in(&format!(
            "#!/bin/sh\ncase \"$*\" in *graphql*) cat <<'END'\n{{\"data\":{{\"p0\":{{\"pullRequest\":{{\"state\":\"{state}\",\
             \"title\":\"One\",\"author\":{{\"login\":\"somebody\",\"__typename\":\"User\"}},\"authorAssociation\":\"MEMBER\",\
             \"mergedAt\":null,\"mergedBy\":null,\"closedAt\":null,\"baseRefName\":\"main\",\"headRefName\":\"change\",\
             \"isCrossRepository\":false,\"changedFiles\":1,\"additions\":1,\"deletions\":0,\"headRefOid\":\"{head}\",\"mergeCommit\":{landed}}}}}}}}}\nEND\nexit;; esac\n\
             cat <<'END'\n{{\"url\":\"{REQUEST}\",\"headRefOid\":\"{head}\",\"baseRefName\":\"main\",\
             \"baseRefOid\":\"{base}\",\"author\":{{\"login\":\"somebody\"}},\"changedFiles\":{files},\"additions\":{added},\
             \"deletions\":{removed},\"state\":\"{state}\",\"headRefName\":\"change\",\"isDraft\":false}}\nEND\n"
        ))?;
        let path = env::var_os("PATH").unwrap_or_default();
        let paths = iter::once(tools).chain(env::split_paths(&path));
        let mut command = Command::new(&self.program);
        command
            .arg("callers")
            .args(args)
            .env("PATH", env::join_paths(paths)?)
            .env("CO_STORE", self.folder.path().join("tasks"))
            .env("HOME", self.folder.path())
            .env("CLAUDE_CODE_HOST_SESSION_ID", "local_reader")
            .current_dir(elsewhere);
        Done::of(command.output()?)
    }

    /// The daemon's folder.
    fn state(&self) -> Outcome<PathBuf> {
        let id = StoreId::of(&self.folder.path().join("tasks"))?;
        Ok(Home::at(self.folder.path()).state_dir(&id))
    }

    /// Commits a function `fresh` after the code, and writes what an indexer finds there to `head.scip`.
    fn freshened(&self) -> Outcome<String> {
        let clone = self.folder.path().join("station");
        let text = format!("{CODE}\nfn fresh() {{\n    1;\n}}\n");
        fs::write(clone.join("src/main.rs"), text)?;
        // The fields of a protocol buffer that hold bytes.
        let field = |of: u8, bytes: &[u8]| -> Result<Vec<u8>, TryFromIntError> {
            Ok([&[of << 3 | 2, u8::try_from(bytes.len())?], bytes].concat())
        };
        let name = [
            field(1, &[2, 3, 8])?,
            field(2, b"scip cargo station 1.0.0 fresh().")?,
            vec![3 << 3, 1],
            field(7, &[2, 0, 4, 1])?,
        ];
        let document = [field(1, b"src/main.rs")?, field(2, &name.concat())?].concat();
        let scip = [field(1, b"")?, field(2, &document)?].concat();
        fs::write(self.folder.path().join("head.scip"), scip)?;
        Ok(clone.commit_all("a function"))
    }

    /// Keeps an index with `items` of `commit`, as the daemon does.
    fn indexed(&self, commit: &str, items: &str) -> Outcome {
        self.kept(&format!(r#"{{"commit":"{commit}","items":[{items}]}}"#))
    }

    /// Keeps an index of `commit` with two tests: one of `main`, one of nothing.
    fn tested(&self, commit: &str) -> Outcome {
        self.tested_as(commit, r#""reads":[]}]"#)
    }

    /// The same where `last` ends the test of nothing.
    fn tested_as(&self, commit: &str, last: &str) -> Outcome {
        self.kept(&format!(
            r#"{{"commit":"{commit}","items":[],"tests":{{"commit":"{commit}","files":[],"left_out":[["src/mac.rs","it_wakes"]],
                "lacks":[],"scripts":{{}},"links":{{"packages":{{"":{{"name":"station","workspace":"",
                "targets":{{"src/main.rs":{{"Program":"station"}},"tests/main.rs":{{"Test":"main"}}}}}}}},"pieces":[
                {{"package":"station","name":"station main().","file":"src/main.rs","first":1,"last":1,"test":null,
                  "for_tests":false,"uses":[],"by_trait":[],"means":0,"stands_for":null,"reads":[]}},
                {{"package":"station","name":"station it_runs().","file":"tests/main.rs","first":1,"last":4,
                  "test":"station::main","for_tests":true,"uses":[0],"by_trait":[],"means":0,"stands_for":null,"reads":[]}},
                {{"package":"station","name":"station it_brakes().","file":"tests/main.rs","first":6,"last":9,
                  "test":"station::main","for_tests":true,"uses":[],"by_trait":[],"means":0,"stands_for":null,{last}}}}}}}"#
        ))
    }

    fn kept(&self, index: &str) -> Outcome {
        Ok(Shelf::of(&self.state()?, &"acme/station".parse()?)
            .keep(&Index::read(index.as_bytes())?, None)?)
    }
}

/// Breaks: say no word of a clone whose main has no list; print the tests alone, and not the commit that they are held
/// against or why all are named; or say nothing of a test that was not compiled.
#[test]
fn the_tests_of_a_change_are_printed_by_program_and_name() -> Outcome {
    let world = World::new()?;
    let base = &world.base[..7];
    let none = world.co(&["tests"])?;
    assert_eq!(none.code, Some(1), "{none}");
    let why = format!("no commit of main at or before {base} has a list of its tests");
    assert!(none.stderr.contains(&why), "{none}");

    world.tested(&world.base)?;
    let left_out = "Not known, since it is not compiled where the index was made: it_wakes, src/mac.rs.\n";
    let clone = world.folder.path().join("station");
    fs::write(clone.join("src/main.rs"), "fn main() {\n    1;\n}\n")?;
    let head = clone.commit_all("a number");
    let some = world.co(&["tests"])?;
    let expected = format!(
        "1 of 2 tests, {} against {base}.\nWhat each test runs is not recorded there: these are all that its code can reach.\nstation::main it_runs\n{left_out}",
        &head[..7]
    );
    assert_eq!(some.stdout, expected, "{some}");

    fs::write(clone.join("rust-toolchain"), "stable\n")?;
    let head = clone.commit_all("a toolchain");
    let all = world.co(&["tests", &head])?;
    let expected = format!(
        "All 2 tests, {} against {base}: `rust-toolchain` differs, by which everything is built or run.\n{left_out}",
        &head[..7]
    );
    assert_eq!(all.stdout, expected, "{all}");
    Ok(())
}

/// Break: leave out of the list a test that may run each test of its own program.
#[test]
fn a_test_that_starts_its_own_program_is_among_those_that_run() -> Outcome {
    let world = World::new()?;
    world.tested_as(&world.base, r#""reads":[],"starts_unnamed":true}]"#)?;
    let clone = world.folder.path().join("station");
    fs::write(clone.join("src/main.rs"), "fn main() {\n    1;\n}\n")?;
    clone.commit_all("a number");
    let some = world.co(&["tests"])?;
    let line = "\nstation::main it_brakes\n";
    assert!(some.stdout.contains(line), "{some}");
    Ok(())
}

/// Breaks: refuse a clone whose repository no setting names; hand its change over where the daemon builds it by itself, or
/// before it is asked; hand over again
/// what builds already; let whoever asks for one that waits go without waiting; take the end of the build for no answer;
/// send whoever has no daemon to wait for one; or tell no name that git alone finds where the daemon refuses.
#[test]
fn a_clone_that_nobody_named_is_answered_by_a_build_of_its_own() -> Outcome {
    let world = World::new()?;
    let clone = world.folder.path().join("station");
    let head = world.freshened()?;
    let alone = world.co(&["of"])?;
    assert!(alone.stderr.contains("`co daemon` starts one"), "{alone}");

    let pointed = Pointed {
        repo: "acme/station".parse()?,
        base: world.base.parse()?,
        head: head.parse()?,
    };
    let id = StoreId::of(&world.folder.path().join("tasks"))?;
    let members = Home::at(world.folder.path()).members_dir(&id);
    let pack = members.join(format!("pointed/acme/station/{}-{head}.pack", world.base));
    let shelf = Shelf::of(&world.state()?, &pointed.repo).pointed();
    let index = format!(r#"{{"commit":"{head}","items":[{FRESH}]}}"#);
    let index = Index::read(index.as_bytes())?;
    let after = |others| Pointing::Behind(Before { own: false, others });
    // Whether each ask waits, and its answer, the last first.
    let mut stands = vec![
        (true, after(1)),
        (false, after(2)),
        (true, Pointing::UnderWay),
        (false, Pointing::UnderWay),
        (false, Pointing::Rests),
        (false, Pointing::Soon),
    ];
    let handed = pack.clone();
    // The tests are told by the commit that the change starts from alone.
    let start = Pointed {
        head: pointed.base.clone(),
        ..pointed.clone()
    };
    let tasks = world.folder.path().join("tasks");
    StandIn {
        home: world.folder.path(),
        tasks: &tasks,
    }
    .serve(move |asked: Request<PointAsk>| {
        assert_eq!(asked.route, PointRoute::NAME);
        if ![&pointed, &start].contains(&&asked.ask.pointed) {
            return Answer::refused("another change");
        }
        if handed.exists() {
            assert!(asked.ask.waits);
            fs::remove_file(&handed).expect("taken");
            shelf.keep(&index, None).expect("kept");
            return Answer::of(&Pointing::Rests);
        }
        let (waits, stands) = stands.pop().expect("one more answer");
        assert_eq!(asked.ask.waits, waits);
        Answer::of(&stands)
    });
    let soon = world.co(&["of"])?;
    let said = "the head of an open request of ours is, within minutes";
    assert!(soon.stderr.contains(said), "{soon}");
    assert!(!pack.exists());
    let tools = world.folder.path().join("tools");
    fs::create_dir(&tools)?;
    tools.join("gh").answers_open(&head, false)?;
    let built = world.co_with(&tools, &["of"])?;
    let expected = format!(
        "No entry point known for 1: fresh.\nBy the index of {}.\n",
        &head[..7]
    );
    assert_eq!(built.stdout, expected, "{built}");
    let long = world.co(&["tests"])?;
    assert!(long.stderr.contains("the daemon builds it now"), "{long}");
    let behind = world.co(&["tests"])?;
    let said = "the daemon builds it after 1 other build";
    assert!(behind.stderr.contains(said), "{behind}");
    assert!(
        !pack.exists(),
        "what builds already is not handed over again"
    );
    let again = world.co(&["of"])?;
    assert_eq!(again.stdout, expected, "it is asked for once: {again}");
    fs::write(clone.join("src/main.rs"), "fn main() {}\n\nfn stale() {}\n")?;
    let stale = clone.commit_all("another function");
    let uses = world.co(&["uses"])?;
    assert_eq!(uses.code, Some(0), "git alone tells the names: {uses}");

    // Both its commits were read, and another try comes later: the daemon, which knows no such change, is not asked.
    let shelf = Shelf::of(&world.state()?, &"acme/station".parse()?).pointed();
    for commit in [&world.base, &stale] {
        let not_now = NoIndex::NotNow {
            why: "no room".to_owned(),
            again: Timestamp::MAX,
        };
        shelf.keep_none(&commit.parse()?, None, not_now)?;
    }
    let later = world.co(&["of"])?;
    assert!(later.stderr.contains("no room; the next try"), "{later}");
    Ok(())
}

/// Breaks: want a pull request of the change; parse its texts, or say that the lints found nothing in them; pass over what the
/// compiler's lints did not look at, or have it wait for a daemon that does not run; call a change without code one without
/// finds; or say that they found nothing where none is on.
#[test]
fn the_lints_of_a_change_in_a_clone_are_printed() -> Outcome {
    let mut world = World::new()?;
    let none = world.co(&["lints"])?;
    let said = "No lint is on: `build/lints.toml` turns them on.\n";
    assert_eq!(none.stdout, said, "{none}");
    let company = Renamed::open()?;
    company.at("").init("main");
    world.program = company.at("bin/co");
    world.program.copy_of(Path::new(env!("CARGO_BIN_EXE_co")))?;
    fs::write(company.at("build/lints.toml"), "")?;
    let clone = world.folder.path().join("station");
    let calls = |many| format!("function f() {{\n{}}}\n", "  go();\n".repeat(many));
    fs::write(clone.join("small.ts"), calls(1))?;
    fs::write(clone.join("large.ts"), calls(201))?;
    let base = clone.commit_all("two functions");
    fs::write(clone.join("small.ts"), calls(202))?;
    fs::write(clone.join("large.ts"), calls(203))?;
    let head = clone.commit_all("they grow");
    let found = world.co(&["lints", "--since", &base])?;
    assert_eq!(found.code, Some(0), "{found}");
    assert!(!found.stdout.contains("small.ts:1"), "{found}");
    assert!(!found.stdout.contains("find nothing"), "{found}");
    let unread = "`large.ts`, `small.ts`: a clone's texts are parsed by the daemon alone";
    assert!(found.stdout.contains(unread), "{found}");
    assert_eq!(
        found.stdout.matches("`co daemon` starts one").count(),
        2,
        "of the texts and of the build: {found}"
    );
    assert!(!found.stdout.contains("a minute or two"), "{found}");
    let other = "a".repeat(40).parse()?;
    let untouched = NoIndex::Never(Why::Untouched);
    let shelf = Shelf::of(&world.state()?, &"acme/station".parse()?);
    shelf.keep_none(&head.parse()?, Some(&other), untouched)?;
    let found = world.co(&["lints", "--since", &base])?;
    assert!(found.stdout.contains("`co daemon` starts one"), "{found}");

    fs::write(clone.join("notes.txt"), "a note\n")?;
    clone.commit_all("a note");
    let nothing = world.co(&["lints", "--since", &head])?;
    let said = "No lint reads a file that it changes.\n";
    assert_eq!(nothing.stdout, said, "{nothing}");
    let base = clone.run(&["rev-parse", "HEAD"]);
    fs::write(clone.join("main.go"), "package main\n")?;
    clone.commit_all("another language");
    let other = world.co(&["lints", "--since", &base])?;
    let line = "- no lint reads its code in Go (1 file): \"main.go\"\n";
    assert_eq!(other.stdout, format!("{said}{line}"), "{other}");
    let both = world.co(&["lints", "--since", &head])?;
    assert!(both.stdout.ends_with(line), "{both}");
    fs::write(clone.join("small.ts"), calls(204))?;
    clone.commit_all("it grows on");
    let beside = world.co(&["lints", "--since", &base])?;
    assert!(beside.stdout.contains("`small.ts`: "), "{beside}");
    assert!(beside.stdout.ends_with(line), "{beside}");
    Ok(())
}

/// Breaks: ask a clone for an address at GitHub or for a setting; give two clones of one folder name one index; tell a work tree
/// apart from its clone; or send whoever names no start to an origin that is not there.
#[test]
fn a_clone_from_anywhere_is_answered_under_a_name_of_its_own() -> Outcome {
    let world = World::new()?;
    let tasks = world.folder.path().join("tasks");
    let members = Home::at(world.folder.path()).members_dir(&StoreId::of(&tasks)?);
    let state = world.state()?;
    let asks = Arc::new(Mutex::new(Vec::new()));
    let heard = Arc::clone(&asks);
    StandIn {
        home: world.folder.path(),
        tasks: &tasks,
    }
    .serve(move |asked: Request<PointAsk>| {
        let Pointed { repo, base, head } = &asked.ask.pointed;
        let pack = members.join(format!("pointed/{repo}/{base}-{head}.pack"));
        if pack.exists() {
            let index = format!(r#"{{"commit":"{head}","items":[{FRESH}]}}"#);
            let index = Index::read(index.as_bytes()).expect("an index");
            let shelf = Shelf::of(&state, repo).pointed();
            shelf.keep(&index, None).expect("kept");
            heard.lock().expect("the asks").push(repo.clone());
        }
        Answer::of(&Pointing::Rests)
    });
    let made = |place: &str| -> Outcome<PathBuf> {
        let clone = world.folder.path().join(place).join("shop");
        fs::create_dir_all(clone.join("src"))?;
        clone.init("trunk");
        fs::write(clone.join("src/main.rs"), CODE)?;
        clone.commit_all("a shop");
        fs::write(
            clone.join("src/main.rs"),
            format!("{CODE}\nfn fresh() {{\n    1;\n}}\n"),
        )?;
        clone.commit_all("a function");
        Ok(clone)
    };
    let alone = made("alone")?;
    let far = made("far")?;
    let far_s = "https://git.example/acme/shop.git";
    far.run(&["remote", "add", "origin", far_s]);
    let start = far.run(&["rev-parse", "HEAD~1"]);
    far.run(&["update-ref", "refs/remotes/origin/trunk", &start]);
    let head = "refs/remotes/origin/HEAD";
    far.run(&["symbolic-ref", head, "refs/remotes/origin/trunk"]);
    let copy = world.folder.path().join("copy");
    alone.run(&["clone", "-q", ".", &copy.display().to_string()]);

    let untold = world.co_in(&alone, "local_reader", &["of"])?;
    let next = "name the commit it starts from with `--since <commit>`";
    assert!(untold.stderr.contains(next), "{untold}");
    let since = ["of", "--since", "HEAD~1"];
    for (clone, args) in [(&alone, &since[..]), (&far, &["of"]), (&copy, &since)] {
        let told = world.co_in(clone, "local_reader", args)?;
        assert!(told.stdout.contains("known for 1: fresh"), "{told}");
    }
    let names = asks.lock().expect("the asks").clone();
    assert_eq!(names.len(), 3, "{names:?}");
    let each: BTreeSet<&Repo> = names.iter().collect();
    assert_eq!(each.len(), 3, "{names:?}");
    assert!(names.iter().all(|name| !name.is_on_github()), "{names:?}");

    let tree = world.folder.path().join("tree");
    let tree_s = tree.display().to_string();
    alone.run(&["worktree", "add", "-q", "--detach", &tree_s]);
    let told = world.co_in(&tree, "local_reader", &since)?;
    assert!(told.stdout.contains("known for 1: fresh"), "{told}");
    assert_eq!(asks.lock().expect("the asks").len(), 3, "it has the index");
    let moved = world.folder.path().join("moved");
    fs::rename(&far, &moved)?;
    let told = world.co_in(&moved, "local_reader", &["of"])?;
    assert!(told.stdout.contains("known for 1: fresh"), "{told}");
    assert_eq!(asks.lock().expect("the asks").len(), 4, "a name of its own");
    Ok(())
}

/// What the daemon is asked of a change in a clone: of its texts, or of its build.
#[derive(Deserialize)]
#[serde(untagged)]
enum OfClone {
    Build(PointAsk),
    Texts(CloneTexts),
}

/// Breaks: parse the texts of a clone here in place of the daemon; hand them over before it is asked; leave out what it finds in
/// them; or ask it for them where no lint reads one.
#[test]
fn the_texts_of_a_clone_are_read_by_the_daemon() -> Outcome {
    let mut world = World::new()?;
    let company = Renamed::open()?;
    company.at("").init("main");
    world.program = company.at("bin/co");
    world.program.copy_of(Path::new(env!("CARGO_BIN_EXE_co")))?;
    fs::write(company.at("build/lints.toml"), "")?;
    let clone = world.folder.path().join("station");
    fs::write(clone.join("small.ts"), "const lamp = 1;\n")?;
    let head = clone.commit_all("a lamp");
    let tasks = world.folder.path().join("tasks");
    let members = Home::at(world.folder.path()).members_dir(&StoreId::of(&tasks)?);
    let pack = format!("texts/acme/station/{}-{head}.pack", world.base);
    let pack = members.join(pack);
    let asks = Arc::new(Mutex::new(Vec::new()));
    let heard = Arc::clone(&asks);
    let built = head.clone();
    let mut linted = Linted {
        finds: vec![Found {
            lint: Lint::NO_CALLER.name(),
            file: "small.ts".into(),
            find: Find {
                line: 1,
                key: "lamp".into(),
                says: "a lamp that the daemon found".into(),
            },
        }],
        origin: Origin::NotKnown,
        ..Linted::default()
    };
    let gap = Gap::Tool("the daemon did not read it".into());
    linted.miss(Lint::NO_CALLER.name(), "large.ts", gap);
    StandIn {
        home: world.folder.path(),
        tasks: &tasks,
    }
    .serve(move |asked: Request<OfClone>| match asked.ask {
        OfClone::Build(build) => {
            assert_eq!(build.pointed.head.to_string(), built);
            Answer::of(&Pointing::Soon)
        }
        OfClone::Texts(texts) => {
            assert_eq!(asked.route, TextsRoute::NAME);
            let is_handed = pack.exists();
            heard.lock().expect("the asks").push((texts.0, is_handed));
            Answer::of(&match is_handed {
                true => TextsRead::Said(linted.clone()),
                false => TextsRead::Unknown,
            })
        }
    });
    let told = world.co(&["lints"])?;
    assert_eq!(told.code, Some(0), "{told}");
    for said in [
        "small.ts:1: a lamp that the daemon found",
        "`large.ts`: the daemon did not read it",
    ] {
        assert!(told.stdout.contains(said), "{told}");
    }
    let change = Pointed {
        repo: "acme/station".parse()?,
        base: world.base.parse()?,
        head: head.parse()?,
    };
    let of = |is_handed| (change.clone(), is_handed);
    assert_eq!(*asks.lock().expect("the asks"), [of(false), of(true)]);

    fs::write(clone.join("notes.txt"), "a note\n")?;
    clone.commit_all("a note");
    world.co(&["lints", "--since", &head])?;
    assert_eq!(asks.lock().expect("the asks").len(), 2, "no text is due");
    Ok(())
}

/// Breaks: read the texts of a request here in place of the daemon, or leave out a part of its answer; ask it of another start
/// than `--since` names, or print it as from there where it is not; or take a short id there, which the daemon can't read.
#[test]
fn the_lints_of_a_request_are_the_daemon_s_answer() -> Outcome {
    let mut world = World::new()?;
    let company = Renamed::open()?;
    company.at("").init("main");
    world.program = company.at("bin/co");
    world.program.copy_of(Path::new(env!("CARGO_BIN_EXE_co")))?;
    fs::write(company.at("build/lints.toml"), "")?;
    let [base, head, since, outside] = ["a", "b", "c", "d"].map(commit_id);
    let outside_s = outside.clone();
    let asks = Arc::new(Mutex::new(Vec::new()));
    let heard = Arc::clone(&asks);
    let mut linted = Linted {
        finds: vec![Found {
            lint: Lint::NO_CALLER.name(),
            file: "small.ts".into(),
            find: Find {
                line: 1,
                key: "f".into(),
                says: "`f` has 203 lines".into(),
            },
        }],
        by_hand: vec!["a look by hand".into()],
        ..Linted::default()
    };
    let gap = Gap::Tool("it is long".into());
    linted.miss(Lint::NO_CALLER.name(), "large.ts", gap);
    StandIn {
        home: world.folder.path(),
        tasks: &world.folder.path().join("tasks"),
    }
    .serve(move |asked: Request<LintAsk>| {
        assert_eq!(asked.route, LintRoute::NAME);
        linted.origin = match asked.ask.base == outside_s {
            true => Origin::Outside,
            false => Origin::Ours,
        };
        heard.lock().expect("the asks").push(asked.ask);
        Answer::of(&linted)
    });
    let ends = (base.as_str(), head.as_str());
    let told = world.co_elsewhere(ends, &["lints", REQUEST])?;
    let says =
        "- small.ts:1: `f` has 203 lines\n- `large.ts`: it is long\n- a look by hand\n";
    assert_eq!(told.stdout, says, "{told}");
    world.co_elsewhere(ends, &["lints", REQUEST, "--since", since.as_str()])?;
    let refused = world.co_elsewhere(ends, &["lints", REQUEST, "--since", "ccccccc"])?;
    assert!(refused.stderr.contains("takes the full id"), "{refused}");
    let refused =
        world.co_elsewhere(ends, &["lints", REQUEST, "--since", outside.as_str()])?;
    assert!(refused.stderr.contains("without `--since`"), "{refused}");
    let ask = |base| LintAsk {
        repo: "acme/station".parse().expect("a repository"),
        base,
        head: head.clone(),
        pr: Some(REQUEST.parse().expect("a link")),
    };
    let asks = asks.lock().expect("the asks");
    assert_eq!(*asks, [base, since, outside].map(ask));
    Ok(())
}

/// Break: call it a fault that code in no language of the index has none, or a change that touches no code.
#[test]
fn a_repository_or_a_change_without_code_to_read_is_told_so() -> Outcome {
    let world = World::new()?;
    let shelf = Shelf::of(&world.state()?, &"acme/station".parse()?);
    shelf.keep_main(&world.base.parse()?)?;
    for (nothing, said) in [
        (Why::NoCode, "this repository holds no code"),
        (Why::Untouched, "the change touches no code"),
    ] {
        shelf.keep_none(&world.base.parse()?, None, NoIndex::Never(nothing))?;
        let told = world.co(&["of"])?;
        let said = format!("co: co callers: {said} that can be read here\n");
        assert_eq!(told.stderr, said, "{told}");
    }
    let head = world.freshened()?.parse()?;
    let (untouched, by) = (NoIndex::Never(Why::Untouched), "a".repeat(40).parse()?);
    shelf.keep_none(&head, Some(&by), untouched)?;
    let told = world.co(&["of"])?;
    assert!(
        told.stderr.contains("`co daemon` starts one"),
        "from another commit: {told}"
    );
    Ok(())
}

/// Breaks: count an index of the last commit for the answer from every commit; hand over again what was built, or what a request's build tried; wait for a
/// build that goes on no more, or take one that goes on for that of a head of ours, or say no word of a daemon's that has not begun; or keep to itself why a build gave none.
#[test]
fn a_change_is_built_from_each_commit_that_it_is_asked_from() -> Outcome {
    let mut world = World::new()?;
    let company = Renamed::open()?;
    company.at("").init("main");
    world.program = company.at("bin/co");
    world.program.copy_of(Path::new(env!("CARGO_BIN_EXE_co")))?;
    fs::write(company.at("build/lints.toml"), "")?;
    let clone = world.folder.path().join("station");
    let grown = |name: &str| -> Outcome<String> {
        fs::write(clone.join(format!("src/{name}.rs")), "fn f(_: &Row) {}\n")?;
        Ok(clone.commit_all(name))
    };
    let later = grown("one")?;
    clone.holds_origins("main", &grown("two")?);
    let shelf = Shelf::of(&world.state()?, &"acme/station".parse()?).pointed();
    let members = Home::at(world.folder.path())
        .members_dir(&StoreId::of(&world.folder.path().join("tasks"))?);
    let pointed = members.join("pointed/acme/station");
    let builds = Arc::new(AtomicUsize::new(0));
    let (built, base, asks) = (shelf.clone(), world.base.clone(), pointed);
    let first = later.clone();
    let count = Arc::clone(&builds);
    let long = Arc::new(AtomicBool::new(false));
    let goes_on = Arc::clone(&long);
    StandIn {
        home: world.folder.path(),
        tasks: &world.folder.path().join("tasks"),
    }
    .serve(move |asked: Request<PointAsk>| {
        if goes_on.load(Ordering::Relaxed) {
            return Answer::of(&Pointing::UnderWay);
        }
        let Pointed { base: from, head, .. } = &asked.ask.pointed;
        let pack = asks.join(format!("{from}-{head}.pack"));
        if !asked.ask.waits || !pack.exists() {
            return Answer::of(&Pointing::Rests);
        }
        fs::remove_file(&pack).expect("taken");
        count.fetch_add(1, Ordering::Relaxed);
        for commit in [from, head] {
            let holds = match commit.as_str() {
                commit if commit == base => &[][..],
                commit if commit == first => &["one"],
                _ => &["one", "two"],
            };
            let finds: Vec<String> = holds.iter().map(|name| {
                format!(r#"{{"file":"src/{name}.rs","line":1,"lint":"free-function","key":"{name}","says":"fn {name}"}}"#)
            })
            .collect();
            let index = format!(
                r#"{{"commit":"{commit}","items":[],"files":null,"lints":{{"finds":[{}],"stored":[],"copies":[],"uncalled":[]}}}}"#,
                finds.join(",")
            );
            let index = Index::read(index.as_bytes()).expect("an index");
            built.keep(&index, None).expect("kept");
        }
        Answer::of(&Pointing::Rests)
    });
    let lints = |since: &str| -> Outcome<[bool; 2]> {
        let told = world.co(&["lints", "--since", since])?;
        assert_eq!(told.code, Some(0), "{told}");
        Ok(["src/one.rs:1", "src/two.rs:1"].map(|at| told.stdout.contains(at)))
    };
    assert_eq!(lints(&later)?, [false, true]);
    assert_eq!(lints(&world.base)?, [true, true]);
    assert_eq!(lints(&later)?, [false, true]);
    assert_eq!(builds.load(Ordering::Relaxed), 2);

    clone.holds_origins("main", &world.base);
    let none = world.co(&["tests"])?;
    assert!(none.stderr.contains("its build gave none"), "{none}");
    let never = NoIndex::Never(Why::Hindered("error: no `Rail`".to_owned()));
    shelf.keep_none(&world.base.parse()?, None, never.clone())?;
    let none = world.co(&["tests"])?;
    let said = "has a list of its tests: error: no `Rail`\n";
    assert!(none.stderr.contains(said), "{none}");
    let gap = world.co(&["lints"])?;
    assert!(gap.stdout.contains("began: error: no `Rail`"), "{gap}");
    let three = grown("three")?;
    shelf.keep_none(&three.parse()?, None, never.clone())?;
    let gap = world.co(&["lints"])?;
    assert!(
        gap.stdout.contains("did not look: error: no `Rail`"),
        "{gap}"
    );
    // The head of a request, whose start the daemon tried already.
    let four = grown("four")?;
    let own = Shelf::of(&world.state()?, &"acme/station".parse()?);
    own.keep_none(&world.base.parse()?, None, never)?;
    world.indexed(&four, "")?;
    let gap = world.co(&["lints"])?;
    assert!(gap.stdout.contains("began: error: no `Rail`"), "{gap}");
    assert_eq!(builds.load(Ordering::Relaxed), 2);
    grown("five")?;
    long.store(true, Ordering::Relaxed);
    let gap = world.co(&["lints"])?;
    let said = "the daemon builds the change now";
    assert!(gap.stdout.contains(said), "{gap}");
    Ok(())
}

/// Break: say that the lints did not look, as of a change that nobody builds, once the last commit has its index and the first
/// waits for its own.
#[test]
fn a_change_whose_first_commit_is_built_now_is_not_read_yet() -> Outcome {
    let mut world = World::new()?;
    let company = Renamed::open()?;
    company.at("").init("main");
    world.program = company.at("bin/co");
    world.program.copy_of(Path::new(env!("CARGO_BIN_EXE_co")))?;
    fs::write(company.at("build/lints.toml"), "")?;
    let clone = world.folder.path().join("station");
    fs::write(clone.join("src/one.rs"), "fn f(_: &Row) {}\n")?;
    let head = clone.commit_all("one");
    let shelf = Shelf::of(&world.state()?, &"acme/station".parse()?).pointed();
    let index = format!(r#"{{"commit":"{head}","items":[],"files":null}}"#);
    shelf.keep(&Index::read(index.as_bytes())?, None)?;
    StandIn {
        home: world.folder.path(),
        tasks: &world.folder.path().join("tasks"),
    }
    .serve({
        let two = Pointing::Behind(Before {
            own: false,
            others: 2,
        });
        // Each command asks twice; the last answers come first.
        let mut stands = vec![two, two, Pointing::UnderWay, Pointing::UnderWay];
        move |_: Request<PointAsk>| Answer::of(&stands.pop().expect("one more answer"))
    });
    for when in ["now", "after 2 other builds"] {
        let told = world.co(&["lints", "--since", &world.base])?;
        let said = format!("the daemon builds the change {when}");
        assert!(told.stdout.contains(&said), "{told}");
    }
    Ok(())
}

/// Break: hand over no start whose index is there without the list of its tests, though the daemon would make that.
#[test]
fn a_start_with_an_index_and_no_list_of_its_tests_is_handed_over_once() -> Outcome {
    let world = World::new()?;
    world.freshened()?;
    let base = world.base.clone();
    let tasks = world.folder.path().join("tasks");
    let members = Home::at(world.folder.path()).members_dir(&StoreId::of(&tasks)?);
    let pack = members.join(format!("pointed/acme/station/{base}-{base}.pack"));
    let shelf = Shelf::of(&world.state()?, &"acme/station".parse()?).pointed();
    let behind = format!(r#"{{"commit":"{base}","items":[],"files":[]}}"#);
    shelf.keep(&Index::read(behind.as_bytes())?, None)?;
    let builds = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&builds);
    StandIn {
        home: world.folder.path(),
        tasks: &tasks,
    }
    .serve(move |_: Request<PointAsk>| {
        if fs::remove_file(&pack).is_ok() {
            count.fetch_add(1, Ordering::Relaxed);
            let index = format!(
                r#"{{"commit":"{base}","items":[],"files":[],"tests":{{"commit":"{base}","files":[],"left_out":[],"lacks":["`yard` is gone"],
                    "scripts":{{}},"links":{{"packages":{{}},"pieces":[]}}}}}}"#
            );
            let index = Index::read(index.as_bytes()).expect("an index");
            shelf.keep(&index, None).expect("kept");
        }
        Answer::of(&Pointing::Rests)
    });
    for _ in 0..2 {
        let told = world.co(&["tests"])?;
        assert!(told.stdout.contains("`yard` is gone"), "{told}");
        assert_eq!(builds.load(Ordering::Relaxed), 1);
    }
    Ok(())
}

/// Breaks: have a change without code wait for its turn to be built, behind the builds of others; hand it over from one
/// command; or keep the tests from it, which may read a text.
#[test]
fn a_change_without_code_is_told_so_before_anything_is_built() -> Outcome {
    let world = World::new()?;
    StandIn {
        home: world.folder.path(),
        tasks: &world.folder.path().join("tasks"),
    }
    .serve(|_: Request<PointAsk>| Answer::of(&Pointing::Rests));
    let clone = world.folder.path().join("station");
    fs::write(clone.join("README.md"), "A station.\n")?;
    let head = clone.commit_all("a text");
    let copies = world.state()?.join("copies/callers/acme");
    fs::create_dir_all(&copies)?;
    let copy = copies.join("station.git");
    clone.run(&["clone", "-q", "--bare", ".", &copy.to_string_lossy()]);
    let ends = (world.base.as_str(), head.as_str());
    for told in [
        world.co(&["of"])?,
        world.co(&["traces"])?,
        world.co_elsewhere(ends, &["of", REQUEST])?,
        world.co_elsewhere(ends, &["traces", REQUEST])?,
    ] {
        let said = "co: co callers: the change touches no code that can be read here\n";
        assert_eq!(told.stderr, said, "{told}");
    }
    let uses = world.co(&["uses"])?;
    assert_eq!((uses.code, &*uses.stderr), (Some(0), ""), "{uses}");
    let id = StoreId::of(&world.folder.path().join("tasks"))?;
    let members = Home::at(world.folder.path()).members_dir(&id);
    let pointed = members.join("pointed/acme/station");
    assert!(!pointed.exists(), "nothing is handed over");
    world.co(&["tests"])?;
    let start = pointed.join(format!("{0}-{0}.pack", world.base));
    assert!(start.exists(), "a test may read the text");
    Ok(())
}

/// Breaks: hand the daemon a commit of a stranger's request that is not its last one, or work on top of it.
#[test]
fn a_change_with_a_stranger_s_commit_below_its_last_one_is_not_handed_over() -> Outcome {
    let world = World::new()?;
    StandIn {
        home: world.folder.path(),
        tasks: &world.folder.path().join("tasks"),
    }
    .serve(|_: Request<PointAsk>| Answer::of(&Pointing::Rests));
    let clone = world.folder.path().join("station");
    let theirs = world.freshened()?;
    fs::write(clone.join("src/main.rs"), "fn main() {}\nfn on_top() {}\n")?;
    let on_top = clone.commit_all("on top of it");
    let tools = world.folder.path().join("tools");
    fs::create_dir(&tools)?;
    let id = StoreId::of(&world.folder.path().join("tasks"))?;
    let members = Home::at(world.folder.path()).members_dir(&id);
    let pointed = members.join("pointed/acme/station");
    for (fork, handed) in [(true, false), (false, true)] {
        // The one on top is ours in both.
        let requests: [(&[&str], bool); 2] = [(&[&theirs], fork), (&[&on_top], false)];
        tools.join("gh").answers_each(&requests)?;
        let told = world.co_with(&tools, &["of"])?;
        let said = format!("{told}").contains("nothing of a request from outside");
        assert_eq!((said, pointed.exists()), (fork, handed), "{told}");
    }
    Ok(())
}

/// Break: end as at a commit that never gives an index, which the daemon would keep: once the programs are installed, a later
/// try gives one.
#[test]
fn scripts_wait_for_the_programs_that_read_them() -> Outcome {
    let world = World::new()?;
    let clone = world.folder.path().join("station");
    fs::write(clone.join("package.json"), "{}")?;
    fs::write(clone.join("page.js"), "export const one = 1\n")?;
    let commit = clone.commit_all("a page");
    fs::create_dir(world.folder.path().join("build"))?;
    for whose in [&[][..], &["--others"]] {
        let make = ["make", "../build", &commit, "../build.came"];
        let made = world.co(&[&make, whose].concat())?;
        assert_eq!(made.code, Some(0), "{made}");
        let came = fs::read(world.folder.path().join("build.came"))?;
        let came: Came = serde_json::from_slice(&came)?;
        assert!(
            matches!(&came, Came::NotNow(why) if why.contains("co-typescript/node is not there")),
            "{whose:?}: {came:?}"
        );
    }
    assert!(!world.folder.path().join("build.index").exists());
    Ok(())
}

/// Break: leave why a build failed to its log alone, where whoever waits for it has to guess the line that says it.
#[test]
fn a_build_that_fails_writes_why() -> Outcome {
    let world = World::new()?;
    let make = ["make", "../nowhere", &world.base, "../build.came"];
    let made = world.co(&make)?;
    assert_eq!(made.code, Some(1), "{made}");
    let came = fs::read(world.folder.path().join("build.came"))?;
    let Came::Failed(why) = serde_json::from_slice(&came)? else {
        return Err("it did not fail".into());
    };
    assert_eq!(made.stderr, format!("co: {why}\n"), "{made}");
    assert!(why.contains("../nowhere"), "{why}");
    Ok(())
}

/// Breaks: answer by the index of the base; or keep an index by hand where another session reads it, or in the daemon's
/// folder.
#[test]
fn a_change_is_answered_once_its_head_has_an_index() -> Outcome {
    let world = World::new()?;
    let head = world.freshened()?;
    let short = &head[..7];
    let none = format!("no call paths at {short}: it is not built");
    let refused = world.co(&["of"])?;
    assert_eq!(refused.code, Some(1), "{refused}");
    assert!(refused.stderr.contains(&none), "{refused}");

    // An indexer that found nothing writes nothing.
    fs::write(world.folder.path().join("empty.scip"), "")?;
    let kept = world.co(&["keep", "../empty.scip", &world.base])?;
    assert_eq!(kept.code, Some(0), "{kept}");
    let refused = world.co(&["of"])?;
    assert!(refused.stderr.contains(&none), "{refused}");

    let kept = world.co(&["keep", "../head.scip", &head])?;
    assert_eq!(kept.code, Some(0), "{kept}");
    assert!(
        !world.state()?.exists(),
        "nothing is written in the daemon's folder"
    );
    let answered = world.co(&["of"])?;
    let expected = format!(
        "No entry point known for 1: fresh.\nBy the index of {short}{OWN}.\n{GAP}"
    );
    assert_eq!(answered.stdout, expected, "{answered}");
    let named = world.co(&["of", "--names"])?;
    let expected = format!(
        "fresh, src/main.rs:3\n  no caller known\nBy the index of {short}{OWN}.\n{GAP}"
    );
    assert_eq!(named.stdout, expected, "{named}");
    let other = world.co_as("local_other", &["of"])?;
    assert!(other.stderr.contains(&none), "{other}");

    // The daemon tried to build it.
    let why = Why::Hindered("it does not compile".to_owned());
    Shelf::of(&world.state()?, &"acme/station".parse()?).keep_none(
        &head.parse()?,
        None,
        NoIndex::Never(why),
    )?;
    let broken = world.co_as("local_other", &["of"])?;
    let why = format!("no call paths at {short}: it does not compile\n");
    assert!(broken.stderr.ends_with(&why), "{broken}");
    world.indexed(&world.base, "")?;
    let broken = world.co_as("local_other", &["of"])?;
    let why = format!(
        "no call paths at {short}: it does not compile; the last commit before it that has them is {}\n",
        &world.base[..7]
    );
    assert!(broken.stderr.ends_with(&why), "{broken}");
    Ok(())
}

/// Breaks: tell nothing of a name that the change does not touch, as if nobody called it; leave out the full name of one that
/// is given short; or trace the others where one of them is asked about.
#[test]
fn a_name_that_the_change_does_not_touch_is_refused() -> Outcome {
    let world = World::new()?;
    let head = world.freshened()?;
    world.co(&["keep", "../head.scip", &head])?;
    let short = &head[..7];
    let since = &world.base;
    for asks in [["of", "--name"], ["of", "--stricter"], ["traces", "--name"]] {
        let full = world.co(&[&asks[..], &["fresh"]].concat())?;
        assert_eq!(full.code, Some(0), "{full}");
        let more = ["other", asks[1], "fresh", asks[1], "resh", "--since", since];
        let refused = world.co(&[&asks[..], &more].concat())?;
        assert_eq!(refused.code, Some(1), "{refused}");
        assert_eq!(refused.stdout, "", "{refused}");
        let why = format!(
            "the change to {short} touches no `other`; the change to {short} touches no `resh`, but `fresh`: give the name in \
             full. `co callers of HEAD --since {since} --names` prints each name that it touches"
        );
        assert!(refused.stderr.contains(&why), "{refused}");
    }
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

    let vars = [
        ("CO_STORE", folder.join("tasks")),
        ("HOME", folder.to_owned()),
    ];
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
        checkouts: Default::default(),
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
    assert!(
        matches!(by_hand, Some(Followed::NoIndex { .. })),
        "{by_hand:?}"
    );
    world.indexed(&base, "")?;
    let by_base = follow()?;
    assert!(
        matches!(by_base, Some(Followed::NoIndex { .. })),
        "{by_base:?}"
    );
    world.indexed(&head, FRESH)?;
    let followed = follow()?;
    let Some(Followed::Reaches(reaches)) = followed else {
        return Err(format!("not followed: {followed:?}").into());
    };
    let changed: Vec<&str> = reaches
        .changed
        .iter()
        .map(|one| one.name.as_str())
        .collect();
    assert_eq!(changed, ["fresh"]);
    Ok(())
}

/// Breaks: read the link as a commit; look for the request in the folder that the reader stands in; or start
/// from main, or from the newest commit of the branch that the request goes into, and what others changed counts as its own; or leave out
/// what to type once its head is built.
#[test]
fn a_request_is_followed_by_its_link_in_any_folder() -> Outcome {
    let world = World::new()?;
    let clone = world.folder.path().join("station");
    fs::write(clone.join("src/other.rs"), "fn below() {\n    1;\n}\n")?;
    let below = clone.commit_all("the branch that it goes into");
    let head = world.freshened()?;
    clone.run(&["checkout", "-q", "-b", "moved-on", &below]);
    fs::write(clone.join("src/later.rs"), "fn later() {\n    1;\n}\n")?;
    let tip = clone.commit_all("merged there since");
    clone.run(&["checkout", "-q", "main"]);
    let ends = (tip.as_str(), head.as_str());
    let refused = world.co_elsewhere(ends, &["of", REQUEST])?;
    assert_eq!(refused.code, Some(1), "{refused}");
    let no_copy = "the daemon has no copy of acme/station";
    assert!(refused.stderr.contains(no_copy), "{refused}");

    let copies = world.state()?.join("copies/callers/acme");
    fs::create_dir_all(&copies)?;
    clone.run(&[
        "clone",
        "-q",
        "--bare",
        ".",
        &copies.join("station.git").to_string_lossy(),
    ]);
    let short = &head[..7];
    let refused = world.co_elsewhere(ends, &["of", REQUEST])?;
    let not_built = format!("no call paths at {short}: it is not built");
    assert!(refused.stderr.contains(&not_built), "{refused}");
    let again = format!("ask again then, `co callers of {REQUEST}`");
    assert!(refused.stderr.contains(&again), "{refused}");

    let other = r#"{"name":"below","at":{"file":"src/other.rs","line":1},"first":1,"last":3,"what":"function","test":false,
        "tested":false,"callers":[]}"#;
    world.indexed(&head, &format!("{FRESH},{other}"))?;
    let by = format!("By the index of {short}.\n");
    let of = world.co_elsewhere(ends, &["of", REQUEST])?;
    let expected = format!("No entry point known for 1: fresh.\n{by}");
    assert_eq!(of.stdout, expected, "{of}");
    let since = world.co_elsewhere(ends, &["of", REQUEST, "--since", &world.base])?;
    assert!(since.stdout.contains("known for 2: "), "{since}");
    let traces = world.co_elsewhere(ends, &["traces", REQUEST])?;
    let expected = format!("fresh, src/main.rs:3: no entry point known\n{by}");
    assert_eq!(traces.stdout, expected, "{traces}");
    let uses = world.co_elsewhere(ends, &["uses", REQUEST])?;
    assert_eq!(uses.code, Some(0), "{uses}");
    assert!(uses.stdout.contains("src/main.rs"), "{uses}");
    for others in ["src/other.rs", "src/later.rs"] {
        assert!(!uses.stdout.contains(others), "{uses}");
    }
    Ok(())
}

/// Breaks: read a merged request by its own commits, which nobody builds any more; count what others merged before it; say that its
/// head is built by itself; take the last of several commits for all of it; or take a merge for one of several, as part of what it
/// brings was there before; or count its lines by the git settings of whoever asks, where GitHub counts them by its own.
#[test]
fn a_merged_request_is_read_as_what_its_merge_brought() -> Outcome {
    let mut world = World::new()?;
    let company = Renamed::open()?;
    company.at("").init("main");
    world.program = company.at("bin/co");
    world.program.copy_of(Path::new(env!("CARGO_BIN_EXE_co")))?;
    fs::write(company.at("build/lints.toml"), "")?;
    let clone = world.folder.path().join("station");
    fs::write(clone.join("src/other.rs"), "fn below() {\n    1;\n}\n")?;
    let below = clone.commit_all("merged before it");
    let landed = world.freshened()?;
    clone.run(&["switch", "-q", "-c", "side", &below]);
    fs::write(clone.join("src/side.rs"), "fn side() {}\n")?;
    clone.commit_all("on a side branch");
    clone.run(&["switch", "-q", "-"]);
    clone.run(&["merge", "-q", "--no-ff", "-m", "both", "side"]);
    let joined = clone.head();
    let turns = "fn turns() {\n    1;\n    1;\n    2;\n    2;\n}\n";
    fs::write(clone.join("src/turns.rs"), turns)?;
    clone.commit_all("lines that repeat");
    let moved = "fn turns() {\n    1;\n    2;\n    2;\n    1;\n}\n";
    fs::write(clone.join("src/turns.rs"), moved)?;
    let turned = clone.commit_all("one of them moved");
    // By it two lines differ there, not one.
    let settings = "[diff]\n    algorithm = histogram\n";
    fs::write(world.folder.path().join(".gitconfig"), settings)?;
    let copies = world.state()?.join("copies/callers/acme");
    fs::create_dir_all(&copies)?;
    clone.run(&[
        "clone",
        "-q",
        "--bare",
        ".",
        &copies.join("station.git").to_string_lossy(),
    ]);
    // Its own head is nowhere, as that of a branch that is gone.
    let gone = commit_id("e");
    let ends = (world.base.as_str(), gone.as_str());
    let oid = format!(r#"{{"oid":"{landed}"}}"#);
    let merged = ("MERGED", (1, 4, 0), oid.as_str());

    let unbuilt = world.co_shown(ends, merged, &["traces", REQUEST])?;
    let short = &landed[..7];
    let says = format!("no call paths at {short}: it is not built: the daemon builds it");
    assert!(unbuilt.stderr.contains(&says), "{unbuilt}");
    let lints = world.co_shown(ends, merged, &["lints", REQUEST])?;
    let by_commit = world.co(&["lints", &landed, "--since", &below])?;
    assert_eq!(lints.code, Some(0), "{lints}");
    assert_eq!(lints.stdout, by_commit.stdout, "{lints}");

    let other = r#"{"name":"below","at":{"file":"src/other.rs","line":1},"first":1,"last":3,"what":"function","test":false,
        "tested":false,"callers":[]}"#;
    world.indexed(&landed, &format!("{FRESH},{other}"))?;
    let of = world.co_shown(ends, merged, &["of", REQUEST])?;
    let expected =
        format!("No entry point known for 1: fresh.\nBy the index of {short}.\n");
    assert_eq!(of.stdout, expected, "{of}");
    let since = world.co_shown(
        ends,
        merged,
        &["of", REQUEST, "--since", world.base.as_str()],
    )?;
    assert!(since.stdout.contains("known for 2: "), "{since}");

    // Its other commit changes another file, or the same one.
    for (files, added) in [(2, 4), (1, 5)] {
        let of_several = ("MERGED", (files, added, 0), oid.as_str());
        let refused = world.co_shown(ends, of_several, &["of", REQUEST])?;
        assert_eq!(refused.code, Some(1), "{refused}");
        let says = format!(
            "changes 1 of its {files} files (+4 -0 of its +{added} -0); its other commits may stand below that one. \
             `--since {below}`"
        );
        assert!(refused.stderr.contains(&says), "{refused}");
    }
    let oid = format!(r#"{{"oid":"{joined}"}}"#);
    let of_merge = world.co_shown(ends, ("MERGED", (2, 5, 0), &oid), &["of", REQUEST])?;
    let says = format!("no call paths at {}: it is not built", &joined[..7]);
    assert!(of_merge.stderr.contains(&says), "{of_merge}");
    let oid = format!(r#"{{"oid":"{turned}"}}"#);
    let counted = world.co_shown(ends, ("MERGED", (1, 1, 1), &oid), &["of", REQUEST])?;
    let says = format!("no call paths at {}: it is not built", &turned[..7]);
    assert!(counted.stderr.contains(&says), "{counted}");
    let untold = world.co_shown(ends, ("MERGED", (1, 4, 0), "null"), &["of", REQUEST])?;
    assert!(
        untold.stderr.contains("does not say which commit"),
        "{untold}"
    );
    Ok(())
}

/// Break: promise a build by itself of the head of a request that was closed.
#[test]
fn a_closed_request_waits_for_no_build_of_an_open_one() -> Outcome {
    let world = World::new()?;
    let head = world.freshened()?;
    let copies = world.state()?.join("copies/callers/acme");
    fs::create_dir_all(&copies)?;
    let clone = world.folder.path().join("station");
    clone.run(&[
        "clone",
        "-q",
        "--bare",
        ".",
        &copies.join("station.git").to_string_lossy(),
    ]);
    let ends = (world.base.as_str(), head.as_str());
    let refused =
        world.co_shown(ends, ("CLOSED", (1, 1, 0), "null"), &["of", REQUEST])?;
    assert!(
        refused
            .stderr
            .contains("the daemon builds it, and none runs"),
        "{refused}"
    );
    assert!(!refused.stderr.contains("open request"), "{refused}");
    Ok(())
}

/// Break: hand on what git prints.
#[test]
fn what_is_missing_is_named_with_the_next_command() -> Outcome {
    let world = World::new()?;
    let clone = world.folder.path().join("station");
    let ends = (world.base.as_str(), world.base.as_str());
    for command in ["of", "traces", "uses"] {
        let commit = world.co(&[command, "nowhere"])?;
        let folder = world.co_elsewhere(ends, &[command])?;
        let branch = world.co_elsewhere(ends, &[command, "nowhere"])?;
        for (refused, needs, next) in [
            (&commit, "has no commit `nowhere`", "`git fetch origin`"),
            (&folder, "is in no clone", "/pull/<number>`"),
            (&branch, "is in no clone", "/pull/<number>`"),
        ] {
            assert_eq!(refused.code, Some(1), "{refused}");
            assert!(refused.stderr.contains(needs), "{refused}");
            assert!(refused.stderr.contains(next), "{refused}");
            for words in ["exited", "fatal", "128"] {
                assert!(!refused.stderr.contains(words), "{refused}");
            }
        }
    }
    clone.run(&["update-ref", "-d", "refs/remotes/origin/main"]);
    let refused = world.co(&["of"])?;
    assert!(
        refused
            .stderr
            .contains("does not know origin's default branch"),
        "{refused}"
    );
    assert!(refused.stderr.contains("`--since <commit>`"), "{refused}");
    Ok(())
}

#[test]
fn every_trace_is_printed_on_its_own_line() -> Outcome {
    let world = World::new()?;
    let pr = "https://github.com/acme/station/pull/7";
    let head = world.freshened()?;
    world.co(&["keep", "../head.scip", &head])?;
    let short = &head[..7];

    let answered = world.co(&["traces"])?;
    let expected = format!(
        "fresh, src/main.rs:3: no entry point known\nBy the index of {short}{OWN}.\n{GAP}"
    );
    assert_eq!(answered.stdout, expected, "{answered}");
    // Twelve ways up from `fresh`, each by a caller of its own to the command `go`.
    let step = |n| {
        format!(
            r#"{{"name":"by{n}","at":{{"file":"src/main.rs","line":{n}}},"body":{{"start":1,"end":2}}}}"#
        )
    };
    let items: Vec<String> = (2..14).map(step).collect();
    let calls = (1..13).map(|n| {
        format!(r#"{{"to":0,"by":{n},"line":{n}}},{{"to":{n},"by":13,"line":20}}"#)
    });
    let calls: Vec<String> = calls.collect();
    let place = r#""at":{"file":"src/main.rs","line":3},"body":{"start":3,"end":6}"#;
    let text = format!(
        r#"{{"form":1,"head":"{head}","index":"{head}","items":[{{"name":"fresh",{place},"changed":true}},{},
        {{"name":"main",{place},"entry":{{"kind":"command","name":"go","tested":true}}}}],"calls":[{}]}}"#,
        items.join(","),
        calls.join(",")
    );
    TraceShelf::of(&world.state()?, &pr.parse()?)
        .keep(&Traces::read(text.as_bytes())?)?;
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

/// Nine names call each other and `gate`, which alone has an entry point above it: the count gives up on their many ways
/// that lead nowhere. Break: say that traces are left out where each was printed.
#[test]
fn a_circle_whose_every_trace_is_printed_leaves_none_out() -> Outcome {
    let world = World::new()?;
    let pr = "https://github.com/acme/station/pull/9";
    let place = r#""at":{"file":"src/main.rs","line":3},"body":{"start":3,"end":6}"#;
    let mut items = vec![
        format!(r#"{{"name":"fresh",{place},"changed":true}}"#),
        format!(
            r#"{{"name":"main",{place},"entry":{{"kind":"command","name":"go","tested":true}}}}"#
        ),
        format!(r#"{{"name":"gate",{place}}}"#),
    ];
    items.extend((3..12).map(|n| format!(r#"{{"name":"by{n}",{place}}}"#)));
    let call = |(to, by): (usize, usize)| format!(r#"{{"to":{to},"by":{by},"line":1}}"#);
    let circle = (2..12).flat_map(|to| (2..12).map(move |by| (to, by)));
    let calls = [(0, 2), (2, 1)]
        .into_iter()
        .chain(circle.filter(|(to, by)| to != by));
    world.keeps(pr, &items, &calls.map(call).collect::<Vec<_>>())?;
    let all = world.co(&["traces", pr, "--all"])?;
    assert!(
        all.stdout
            .contains("fresh, src/main.rs:3: more than 1 traces"),
        "{all}"
    );
    assert_eq!(all.stdout.matches("command `go`: ").count(), 1, "{all}");
    assert!(!all.stdout.contains("left out"), "{all}");
    Ok(())
}

/// Fourteen steps, each by one of two callers: 16,384 ways. Breaks: print on, and one name of a large project fills the
/// disk; or leave the name after it without a trace.
#[test]
fn all_traces_end_at_a_bound_and_the_rest_is_counted() -> Outcome {
    let world = World::new()?;
    let pr = "https://github.com/acme/station/pull/8";
    let place = r#""at":{"file":"src/main.rs","line":3},"body":{"start":3,"end":6}"#;
    let mut items = vec![format!(r#"{{"name":"fresh",{place},"changed":true}}"#)];
    let mut calls = Vec::new();
    let mut below = vec![0];
    for step in 0..14 {
        let two = [items.len(), items.len() + 1];
        items.extend(two.map(|n| format!(r#"{{"name":"by{n}",{place}}}"#)));
        for (to, by) in below.iter().flat_map(|to| two.map(|by| (to, by))) {
            calls.push(format!(r#"{{"to":{to},"by":{by},"line":{}}}"#, step + 1));
        }
        below = two.to_vec();
    }
    items.push(format!(r#"{{"name":"later",{place},"changed":true}}"#));
    calls.push(format!(r#"{{"to":{},"by":1,"line":9}}"#, items.len() - 1));
    let main = items.len();
    items.push(format!(
        r#"{{"name":"main",{place},"entry":{{"kind":"command","name":"go","tested":true}}}}"#
    ));
    calls.extend(
        below
            .iter()
            .map(|to| format!(r#"{{"to":{to},"by":{main},"line":20}}"#)),
    );
    world.keeps(pr, &items, &calls)?;
    let all = world.co(&["traces", pr, "--all"])?;
    let (first, later) = all
        .stdout
        .split_once("\nlater, ")
        .ok_or("the name after it")?;
    assert_eq!(first.matches("command `go`: ").count(), 10_000, "the bound");
    assert!(
        later.contains("the shortest from 1 of 1 entry points:\n  command `go`: "),
        "{later}"
    );
    assert!(
        all.stdout
            .contains("\n  6384 left out: one run prints 10000 or 16 MiB at the most\n"),
        "the rest is counted"
    );
    Ok(())
}

/// Break: leave `--since` out of the command for the rest, and it tells of another change.
#[test]
fn the_command_for_the_rest_starts_where_this_one_did() -> Outcome {
    let world = World::new()?;
    let clone = world.folder.path().join("station");
    fs::write(clone.join("src/main.rs"), "fn main() {\n    1;\n}\n")?;
    let head = clone.commit_all("a longer main");
    let main = r#"{"name":"main","at":{"file":"src/main.rs","line":1},"first":1,"last":3,"what":"function","test":false,
        "entry":["command","go"],"tested":true,"callers":[]}"#;
    world.indexed(&head, main)?;
    let told = world.co(&["traces", "--since", &world.base, "--most", "0"])?;
    let rest = format!(
        "`co callers traces HEAD --since {} --name 'main' --all`",
        world.base
    );
    assert!(told.stdout.contains(&rest), "{told}");
    let entries = world.co(&["of", "--since", &world.base])?;
    assert!(entries.stdout.contains("command `go`\n"), "{entries}");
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

/// Breaks: look in this repository alone, or in another folder than the daemon's copies; fail where the daemon has no
/// copy yet; or say that nobody uses a name while the change is not built.
#[test]
fn a_name_taken_away_tells_who_uses_it_in_the_project_s_other_repository() -> Outcome {
    let world = World::new()?;
    let clone = world.folder.path().join("station");
    clone.run(&[
        "remote",
        "set-url",
        "origin",
        "https://github.com/acme-labs/indexer.git",
    ]);
    let args = |option: &str| {
        format!(
            "#[derive(Args)]\nstruct Send {{\n    #[arg(long)]\n    {option}: bool,\n}}\n"
        )
    };
    fs::write(clone.join("src/args.rs"), args("dry_run"))?;
    fs::write(clone.join("send.sh"), "send --dry-run\n")?;
    let base = clone.commit_all("an option");
    clone.holds_origins("main", &base);
    fs::write(clone.join("src/args.rs"), args("trial"))?;
    let head = clone.commit_all("another name");
    let told = world.co(&["uses"])?;
    let unread = "Not read: \"src/args.rs\", the Rust code that the change touches: it is not built: the daemon builds it, \
                  and none runs. `co daemon` starts one.\n";
    assert!(told.stdout.starts_with(unread), "{told}");
    assert!(!told.stdout.contains("No script"), "{told}");

    let shelf = Shelf::of(&world.state()?, &"acme-labs/indexer".parse()?);
    for (commit, option) in [(&base, "dry_run"), (&head, "trial")] {
        let given = r#"[{"word":"arg","text":"","texts":[],"within":[{"word":"long","text":"long","texts":[],"within":[]}]}]"#;
        let field = format!(
            r#"{{"name":"{option}","line":4,"of":"bool","holds":[],"given":{given}}}"#
        );
        let shape = format!(
            r#"{{"file":"src/args.rs","line":2,"name":"Send","path":"station::args::Send","derives":["Args"],"is_enum":false,"given":[],"fields":[{field}],"variants":[]}}"#
        );
        let index = format!(r#"{{"commit":"{commit}","items":[],"shapes":[{shape}]}}"#);
        shelf.keep(&Index::read(index.as_bytes())?, None)?;
    }

    let read = "Read: the names in \"src/args.rs\", the Rust code that the change touches, tests aside.\n";
    let own =
        "--dry-run of Send, src/args.rs:4: gone, 1 uses\n  send.sh:1: send --dry-run\n";
    let told = world.co(&["uses"])?;
    let untold = "Not looked in acme/site: the daemon has no copy of it yet.\n";
    assert_eq!(told.stdout, format!("{read}{own}{untold}"), "{told}");

    let copy = world.state()?.join("copies/names/acme/site.git");
    fs::create_dir_all(&copy)?;
    copy.init("newest");
    fs::write(copy.join("night.sh"), "send --dry-run all\n")?;
    copy.commit_all("a script");
    // The daemon's copy has no folder of its own for git.
    let git = world.state()?.join("copies/names/acme/git");
    fs::rename(copy.join(".git"), &git)?;
    fs::remove_dir_all(&copy)?;
    fs::rename(&git, &copy)?;
    let told = world.co(&["uses", "--name", "--dry-run"])?;
    let both = read.to_owned()
        + &own.replace("1 uses", "2 uses")
        + "  acme/site night.sh:1 (not listed as public: tell the name alone): send --dry-run all\n";
    assert_eq!(told.stdout, both, "{told}");
    Ok(())
}

/// Breaks: tell a file that no compiler saw for read; say that nobody uses a name of the change all the same; or ask for the
/// file on both sides, where one was added or went.
#[test]
fn a_file_that_the_compiler_never_saw_is_told_as_not_read() -> Outcome {
    let world = World::new()?;
    let clone = world.folder.path().join("station");
    clone.run(&[
        "remote",
        "set-url",
        "origin",
        "https://github.com/acme-labs/indexer.git",
    ]);
    clone.holds_origins("main", &world.base);
    fs::write(clone.join("src/aside.rs"), "struct Aside;\n")?;
    fs::write(clone.join("src/new.rs"), "struct New;\n")?;
    let head = clone.commit_all("two files");
    let shelf = Shelf::of(&world.state()?, &"acme-labs/indexer".parse()?);
    for (commit, files) in [(&world.base, "[]"), (&head, r#"["src/new.rs"]"#)] {
        let index =
            format!(r#"{{"commit":"{commit}","items":[],"shapes":[],"files":{files}}}"#);
        shelf.keep(&Index::read(index.as_bytes())?, None)?;
    }
    let told = world.co(&["uses"])?;
    let read = "Read: the names in \"src/new.rs\", the Rust code that the change touches, tests aside.\n";
    let unseen = "Not read: \"src/aside.rs\". No crate that was compiled holds them, so co can't tell what uses their names.\n";
    assert!(
        told.stdout.starts_with(&format!("{read}{unseen}")),
        "{told}"
    );
    assert!(!told.stdout.contains("No script"), "{told}");
    Ok(())
}

/// Breaks: count a change from `main` in a repository that calls its default branch otherwise.
#[test]
fn a_change_is_counted_from_the_main_branch_that_origin_names() -> Outcome {
    for branch in ["master", "main"] {
        let world = World::new()?;
        let clone = world.folder.path().join("station");
        clone.run(&["update-ref", "-d", "refs/remotes/origin/main"]);
        clone.holds_origins(branch, &world.base);
        fs::write(clone.join("src/more.rs"), "fn more() {}\n")?;
        let head = clone.commit_all("a function");
        let told = world.co(&["uses"])?;
        assert!(told.stdout.contains("\"src/more.rs\""), "{branch}: {told}");
        let item = |name: &str, file: &str| {
            format!(
                r#"{{"name":"{name}","at":{{"file":"src/{file}.rs","line":1}},"first":1,"last":1,"what":"function",
                "test":false,"tested":false,"callers":[]}}"#
            )
        };
        world.indexed(
            &head,
            &[item("main", "main"), item("more", "more")].join(","),
        )?;
        for asks in [&["of", "--names"][..], &["traces"]] {
            let told = world.co(asks)?.stdout;
            assert!(told.starts_with("more, src/more.rs:1"), "{branch}: {told}");
            assert!(!told.contains("main.rs"), "{branch}, {asks:?}: {told}");
        }
    }
    Ok(())
}
