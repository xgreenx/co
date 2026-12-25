//! `co daemon --tasks <copy> --rehearse`: the watcher's duties over a copy of a store, which reach nothing outside it.

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::os::unix::fs::{PermissionsExt as _, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use co_cli::cmd::daemon::Daemon;
use co_cli::unwound::Unwound;
use co_core::daemon::Restart;
use co_core::{Build, Home};
use co_fixtures::store::GitStore;
use co_github::GitHub as _;
use tempfile::TempDir;

use crate::context::copy;
use crate::ran::short_home;

/// Names the settings folder, the home and the copy of a daemon child.
const BUILD: &str = "CO_REHEARSAL_TEST_BUILD";
const HOME: &str = "CO_REHEARSAL_TEST_HOME";
const TASKS: &str = "CO_REHEARSAL_TEST_TASKS";
/// The test that is its own daemon child.
const RUNS: &str = "rehearsal::the_duties_run_over_the_copy_and_start_no_gh";
/// How long a child has for its first passes.
const DEADLINE: Duration = Duration::from_secs(60);

/// A company with a watched workflow, a copy of a store beside it, and an empty home.
struct Lab {
    company: TempDir,
    copy: GitStore,
    home: TempDir,
}

impl Lab {
    fn open() -> Lab {
        let company = TempDir::new().expect("a folder");
        let lab = Lab {
            company,
            copy: GitStore::open(),
            home: short_home(),
        };
        copy(Build::compiled().path(), lab.build().path());
        for made in [".git", ".tasks"] {
            fs::create_dir(lab.main().join(made)).expect("a folder of the checkout");
        }
        fs::write(lab.main().join(".git").join("HEAD"), "ref: refs/heads/main\n").expect("the checkout's head");
        let runs =
            "[[watch]]\nrepo = \"acme/app\"\nworkflows = [\"night.yml\"]\nevent = \"schedule\"\nto = \"team-lead\"\n";
        fs::write(lab.build().path().join("runs.toml"), runs).expect("the watched runs");
        lab
    }

    fn main(&self) -> PathBuf {
        self.company.path().join("main")
    }

    fn build(&self) -> Build {
        Build::at(self.main().join("build"))
    }

    /// The rehearsal of `copy` under `home`, or why there is none.
    fn rehearsing(&self, copy: &Path, home: &Path) -> Result<Daemon, String> {
        let daemon = Daemon::rehearsing(&self.build(), Home::at(home), copy.to_owned());
        daemon.map_err(|refused| refused.reason().to_owned())
    }
}

/// Breaks: leave out one of the four checks.
#[test]
fn a_rehearsal_needs_a_copy_of_its_own_and_a_home_without_the_company() {
    let lab = Lab::open();
    let (copy, home) = (lab.copy.root(), lab.home.path());
    let refused = |copy: &Path, home: &Path| lab.rehearsing(copy, home).err();
    assert_eq!(refused(copy, home), None);

    let own = refused(&lab.main().join(".tasks"), home).expect("the company's own store");
    assert!(own.contains("the company's own store"), "{own}");
    let linked = lab.home.path().join("linked");
    symlink(lab.main().join(".tasks"), &linked).expect("a link to the store");
    let own = refused(&linked, home).expect("a link to the company's own store");
    assert!(own.contains("the company's own store"), "{own}");

    let lived = refused(copy, lab.company.path()).expect("the company's home");
    assert!(
        lived.contains("the home that the company's checkout stands in"),
        "{lived}"
    );

    let inside = copy.join("T-0001");
    fs::create_dir(&inside).expect("a task");
    symlink("../.gitignore", inside.join("within")).expect("a link within the copy");
    assert_eq!(refused(copy, home), None);
    for (name, to) in [("out", lab.main()), ("nowhere", copy.join("none"))] {
        let link = inside.join(name);
        symlink(to, &link).expect("a link");
        let out = refused(copy, home).expect("a link out of the copy");
        assert!(
            out.contains(&format!("{name} is a link that leads out of the copy")),
            "{out}"
        );
        fs::remove_file(link).expect("the link goes");
    }

    let git = copy.join(".git");
    let moved = lab.copy.outside().join("elsewhere");
    fs::rename(&git, &moved).expect("the repository elsewhere");
    fs::write(&git, format!("gitdir: {}\n", moved.display())).expect("a work tree's file");
    let tree = refused(copy, home).expect("a work tree of another repository");
    assert!(tree.contains("has no repository of its own"), "{tree}");
}

/// Breaks: read GitHub as the company's daemon does; fetch from there.
#[test]
fn a_rehearsal_asks_no_gh_and_fetches_from_nowhere() {
    let lab = Lab::open();
    let daemon = lab.rehearsing(lab.copy.root(), lab.home.path()).expect("a rehearsal");
    let repo = "acme/app".parse().expect("a repository");
    let read = daemon.github().pull_request(Some("1"), Some(&repo), lab.home.path());
    let read = read.expect_err("no gh").to_string();
    let mirrors = daemon.mirrors("mirrors");
    let mirror = mirrors.of(&repo);
    let fetched = mirror.fetch(&BTreeSet::from(["main".to_owned()]), &BTreeSet::new());

    assert!(
        read.contains("/dev/null/gh ") && read.contains("did not start"),
        "{read}"
    );
    let fetched = fetched.expect_err("no repository").to_string();
    assert!(fetched.contains("/dev/null/acme/app.git"), "{fetched}");
}

/// The run watch asks `gh` in its first pass. Breaks: run no duty over the copy; read GitHub through the `gh` of the PATH.
#[test]
fn the_duties_run_over_the_copy_and_start_no_gh() {
    if let (Some(build), Some(home), Some(tasks)) = (env::var_os(BUILD), env::var_os(HOME), env::var_os(TASKS)) {
        let daemon = Daemon::rehearsing(&Build::at(build), Home::at(home), tasks.into());
        let started = daemon
            .and_then(|daemon| daemon.start())
            .expect("a rehearsal that serves");
        let unwound = Unwound::hold().expect("the signals");
        return started.serve(&unwound).expect("it serves until it is stopped");
    }
    let lab = Lab::open();
    let daemon = lab.rehearsing(lab.copy.root(), lab.home.path()).expect("a rehearsal");
    let (programs, called) = (lab.company.path().join("programs"), lab.company.path().join("called"));
    fs::create_dir(&programs).expect("a folder of programs");
    for program in ["gh", "claude", "curl"] {
        let file = programs.join(program);
        fs::write(
            &file,
            format!("#!/bin/sh\necho {program} \"$@\" >> '{}'\n", called.display()),
        )
        .expect("a program");
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).expect("one that runs");
    }
    let path = env::var_os("PATH").expect("a PATH");
    let path = env::join_paths([programs].into_iter().chain(env::split_paths(&path))).expect("a longer PATH");

    let record = daemon.folder().with_file_name("watch-told").join("runs.json");
    let records = record.parent().expect("the records' folder");
    fs::create_dir_all(records).expect("the records' folder");
    let mut kept = Restart::of(records, DEADLINE).expect("a watch on it");
    let mut serving = Command::new(env::current_exe().expect("this program"))
        .args(["--exact", RUNS, "--nocapture"])
        .env("PATH", path)
        .env(BUILD, lab.build().path())
        .env(HOME, lab.home.path())
        .env(TASKS, lab.copy.root())
        .spawn()
        .expect("a daemon");
    while !record.exists() && kept.wait() {}
    let ran = record.exists();
    serving.kill().expect("the daemon stops");
    serving.wait().expect("its end");

    assert!(ran, "the run watch kept no record within {DEADLINE:?}");
    assert_eq!(fs::read_to_string(&called).unwrap_or_default(), "");
}
