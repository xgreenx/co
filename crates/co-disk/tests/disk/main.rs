//! co-disk's suite: what a look lets go, and each reason for which a folder stays.

mod checkouts;
mod ended;
mod finished;
mod images;
mod run;
mod unpressed;

use std::{
    fs::{
        self,
        File,
    },
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    sync::atomic::{
        AtomicUsize,
        Ordering,
    },
};

use co_core::{
    Clock as _,
    Command as Asked,
    CommandRunner,
    Done,
    RunError,
    System,
    SystemClock,
};
use co_disk::{
    Cache,
    Container,
    Disk,
    DiskRules,
    Kind,
    KindName,
    Look,
    Open,
    Stay,
    Users,
    UsersError,
};
use co_fixtures::Program as _;
use rustix::fs::{
    FlockOperation,
    flock,
};
use tempfile::TempDir;

/// The clone's build folder, from the home on.
const TARGET: &str = "work/ada/engine/target";

/// A home with one clone of ours whose build folder may go.
struct Home {
    folder: TempDir,
    rules: DiskRules,
}

impl Home {
    fn new() -> Home {
        let folder = tempfile::tempdir().expect("a folder");
        let home = Home {
            folder,
            rules: DiskRules {
                repos: vec!["acme/engine".parse().expect("a repository")],
                clones: vec!["work/ada".into()],
                builds: Vec::new(),
                caches: Vec::new(),
                images: Vec::new(),
                keep: Vec::new(),
                by_itself: None,
                finished: None,
            },
        };
        let clone = home.path("work/ada/engine");
        fs::create_dir_all(&clone).expect("a clone");
        home.git(&["init", "--quiet", "--initial-branch=main"]);
        home.git(&[
            "remote",
            "add",
            "origin",
            "https://github.com/acme/engine.git",
        ]);
        home.write("work/ada/engine/.gitignore", "target\n");
        home.git(&["add", ".gitignore"]);
        home.commit();
        home.push();
        home.build(TARGET);
        home
    }

    fn path(&self, path: impl AsRef<Path>) -> PathBuf {
        self.folder.path().join(path)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.path(path);
        fs::create_dir_all(path.parent().expect("a folder")).expect("its folder");
        fs::write(path, text).expect("a file");
    }

    fn git(&self, args: &[&str]) {
        let who = ["-c", "user.name=Ada", "-c", "user.email=ada@acme.test"];
        let run = Command::new("git")
            .args(who)
            .args(args)
            .current_dir(self.path("work/ada/engine"))
            .status();
        assert!(run.expect("git runs").success(), "{args:?}");
    }

    fn commit(&self) {
        self.git(&[
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "--allow-empty",
            "-m",
            "a step",
        ]);
    }

    /// Stands for a push: the remote's branch is where ours is.
    fn push(&self) {
        self.git(&["update-ref", "refs/remotes/origin/main", "HEAD"]);
    }

    /// What cargo writes into the build folder `target`.
    fn build(&self, target: &str) {
        for file in [
            "CACHEDIR.TAG",
            ".rustc_info.json",
            "debug/.cargo-lock",
            "debug/deps/engine.o",
            "debug/engine",
            "debug/engine.d",
        ] {
            self.write(&format!("{target}/{file}"), &"x".repeat(5000));
        }
    }

    fn look(&self, users: &Result<Users, UsersError>) -> Look {
        let disk = Disk {
            rules: &self.rules,
            home: self.folder.path(),
            runner: &System::default(),
            unpressed: None,
        };
        let now = "2026-12-23T00:00:00+00:00".parse().expect("a moment");
        disk.look(now, users).expect("a look")
    }

    /// The kind `kind` while nobody uses anything.
    fn kind(&self, kind: KindName) -> Kind {
        let kinds = self.look(&Ok(Users::default())).kinds;
        kinds
            .into_iter()
            .find(|found| found.kind == kind)
            .expect("the kind")
    }

    /// Asserts that the clone's build folder stays whole, and why.
    fn stays(&self, why: &str) {
        self.stays_beside(&Ok(Users::default()), why);
    }

    fn stays_beside(&self, users: &Result<Users, UsersError>, why: &str) {
        let builds = self.look(users).kinds.swap_remove(0);
        assert_eq!(builds.goes, []);
        let stay = Stay {
            name: TARGET.to_owned(),
            why: why.to_owned(),
        };
        assert_eq!(builds.stays, [stay]);
    }
}

#[test]
fn what_cargo_wrote_goes_and_is_counted() {
    let home = Home::new();
    let builds = home.kind(KindName::Builds);
    let [thing] = builds.goes.as_slice() else {
        panic!("{builds:?}")
    };
    assert_eq!(thing.name, TARGET);
    // Three files of 5000 bytes each take whole blocks of the disk.
    assert!((15_000..200_000).contains(&thing.bytes), "{thing:?}");
    assert_eq!(builds.stays, []);
}

/// Break: take a profile's folder whole, and a file somebody put there is lost.
#[test]
fn a_file_that_is_not_cargos_stays_and_is_named() {
    let home = Home::new();
    home.write(&format!("{TARGET}/debug/results.json"), "{}");
    home.write(&format!("{TARGET}/debug/engine.sh"), "true");
    home.write(&format!("{TARGET}/tmp/notes"), "a note");
    let builds = home.kind(KindName::Builds);
    let names: Vec<&str> = builds.stays.iter().map(|stay| stay.name.as_str()).collect();
    let others = ["debug/engine.sh", "debug/results.json", "tmp"]
        .map(|other| format!("{TARGET}/{other}"));
    assert_eq!(names, others);
    assert_eq!(builds.goes.len(), 1);
}

/// Break: ask no lock, and a build loses its files while it runs.
#[test]
fn a_folder_with_a_build_in_it_stays() {
    let home = Home::new();
    let lock = File::open(home.path(TARGET).join("debug/.cargo-lock")).expect("the lock");
    flock(&lock, FlockOperation::LockExclusive).expect("it is free");
    home.stays("a build runs in it");
}

/// Breaks: leave out either use, or take an answer that did not come for "nobody".
#[test]
fn a_folder_in_use_stays() {
    let home = Home::new();
    let target = fs::canonicalize(home.path(TARGET)).expect("the folder");
    let open = Open {
        pid: 7,
        program: "engine".to_owned(),
        path: target.join("debug/engine"),
    };
    let runs = Users {
        open: vec![open],
        ..Users::default()
    };
    home.stays_beside(&Ok(runs), "engine is using it (process 7)");
    for mounted in [
        target.join("debug"),
        target.parent().expect("the clone").to_owned(),
    ] {
        let mounts = Users {
            containers: vec![Container {
                name: "ada-shop-pg".to_owned(),
                image: "sha256:bb".to_owned(),
                mounts: vec![mounted],
            }],
            ..Users::default()
        };
        home.stays_beside(&Ok(mounts), "the container ada-shop-pg mounts it");
    }
    home.stays_beside(
        &Err(UsersError::NoFiles),
        "we can't tell who uses it: lsof named no open file",
    );
}

#[test]
fn a_folder_with_a_tracked_file_stays() {
    let home = Home::new();
    home.git(&["add", "--force", "target/debug/engine"]);
    home.commit();
    home.push();
    home.stays("it has a file that is part of the code");
}

/// Break: judge a clone by its place alone, and the builds of whoever's code is there go.
#[test]
fn a_clone_the_settings_do_not_name_keeps_its_build_folder() {
    let mut home = Home::new();
    home.rules.repos = vec!["acme/brakes".parse().expect("a repository")];
    home.stays("we don't know its repository acme/engine, so it stays");
}

/// Break: compare one way only, and a folder above a kept one goes with it.
#[test]
fn what_the_settings_keep_stays_with_all_above_and_below_it() {
    for keep in ["work/ada", TARGET, "work/ada/engine/target/debug/deps"] {
        let mut home = Home::new();
        home.rules.keep = vec![keep.into()];
        home.stays("it is marked to be kept");
    }
}

/// Break: follow the link, and what it leads to goes.
#[test]
fn a_link_leads_nowhere() {
    let home = Home::new();
    fs::rename(home.path(TARGET), home.path("elsewhere")).expect("it moves");
    symlink(home.path("elsewhere"), home.path(TARGET)).expect("a link");
    home.stays("it belongs to another place");

    let home = Home::new();
    let before = home.kind(KindName::Builds).bytes();
    home.write("big", &"x".repeat(1_000_000));
    symlink(home.path("big"), home.path(TARGET).join("debug/deps/big")).expect("a link");
    assert!(home.kind(KindName::Builds).bytes() < before + 100_000);
}

/// Break: take a path as it is written, and one with `..` in it leads out of the home.
#[test]
fn a_cache_goes_only_where_the_settings_name_it_plainly() {
    let mut home = Home::new();
    home.write("cache/crates/one", &"x".repeat(5000));
    let cache = |path: &str| Cache {
        path: path.into(),
        locks: Vec::new(),
        by_press: false,
    };
    home.rules.caches = vec![
        cache("cache/crates"),
        cache("cache/none"),
        cache("cache/../work"),
    ];
    let caches = home.kind(KindName::Caches);
    let goes: Vec<&str> = caches
        .goes
        .iter()
        .map(|thing| thing.name.as_str())
        .collect();
    assert_eq!(goes, ["cache/crates"]);
    let stays: Vec<&str> = caches.stays.iter().map(|stay| stay.name.as_str()).collect();
    assert_eq!(stays, ["cache/../work"]);
}

/// Break: take any folder the settings name for a build folder.
#[test]
fn a_named_folder_without_cargos_marks_stays() {
    let mut home = Home::new();
    home.build("shared");
    home.write("plain/debug/deps/x", "x");
    home.rules.clones.clear();
    home.rules.builds = vec!["shared".into(), "plain".into()];
    let builds = home.kind(KindName::Builds);
    assert_eq!(
        builds
            .goes
            .iter()
            .map(|thing| thing.name.as_str())
            .collect::<Vec<_>>(),
        ["shared"]
    );
    assert_eq!(builds.stays[0].why, "it is no build folder of cargo's");
}

/// Breaks: go by the folder's name alone, by a lockfile that git does not hold as it stands, by who uses the packages and
/// not the clone; or count a folder once for each of its lockfiles.
#[test]
fn packages_go_only_where_a_committed_lockfile_installs_them_again() {
    let home = Home::new();
    home.write("work/ada/engine/.gitignore", "target\nnode_modules\n");
    home.write(
        "work/ada/engine/web/node_modules/left/index.js",
        &"x".repeat(5000),
    );
    home.write("work/ada/engine/web/package-lock.json", "{}");
    let stays = |why: &str| {
        let packages = home.kind(KindName::Packages);
        assert_eq!(
            (packages.goes.len(), packages.stays[0].why.as_str()),
            (0, why)
        );
    };
    let packages = home.kind(KindName::Packages);
    assert_eq!(
        (packages.goes, packages.stays),
        (Vec::new(), Vec::new()),
        "git tracks no lockfile"
    );

    home.git(&["add", "web/package-lock.json", ".gitignore"]);
    stays("we couldn't install exactly the same again");
    home.commit();
    // git lists the inner lockfile between the two of `web`.
    home.write("work/ada/engine/web/bun.lock", "{}");
    home.write("work/ada/engine/web/inner/yarn.lock", "");
    home.git(&["add", "web/bun.lock", "web/inner/yarn.lock"]);
    home.commit();
    let packages = home.kind(KindName::Packages);
    assert_eq!(packages.goes.len(), 1);
    assert_eq!(packages.goes[0].name, "work/ada/engine/web/node_modules");
    assert!(packages.goes[0].bytes >= 5000);

    let works = Open {
        pid: 7,
        program: "node".to_owned(),
        path: fs::canonicalize(home.path("work/ada/engine")).expect("the clone"),
    };
    let users = Users {
        open: vec![works],
        ..Users::default()
    };
    let packages = home.look(&Ok(users)).kinds.swap_remove(2);
    assert_eq!(packages.stays[0].why, "node is using it (process 7)");

    home.write("work/ada/engine/web/package-lock.json", "{ }");
    stays("we couldn't install exactly the same again");
}

/// Breaks: follow the link; or pass over a lockfile that git doesn't hold beside one that it does.
#[test]
fn packages_stay_beside_a_lockfile_that_is_a_link_or_unknown_to_git() {
    let home = Home::new();
    home.write("work/ada/engine/.gitignore", "target\nnode_modules\n");
    home.write("work/ada/engine/web/node_modules/left/index.js", "x");
    home.write("work/ada/engine/web/package-lock.json", "{}");
    home.git(&["add", "web/package-lock.json", ".gitignore"]);
    home.commit();
    let goes = || home.kind(KindName::Packages).goes.len();
    assert_eq!(goes(), 1);
    home.write("work/ada/engine/web/yarn.lock", "");
    assert_eq!(goes(), 0);
    fs::remove_file(home.path("work/ada/engine/web/yarn.lock")).expect("it goes");
    assert_eq!(goes(), 1);
    let lockfile = home.path("work/ada/engine/web/package-lock.json");
    fs::rename(&lockfile, home.path("elsewhere")).expect("it moves");
    symlink(home.path("elsewhere"), &lockfile).expect("a link");
    assert_eq!(goes(), 0);
}

/// Breaks: tell it on the error side alone, and the list looks whole; or take no answer for one that names no file, and a
/// build folder goes that git may keep files of.
#[test]
fn a_clone_whose_index_does_not_read_is_listed_with_why() {
    let home = Home::new();
    home.write("work/ada/engine/.git/index", "no index");
    let packages = home.kind(KindName::Packages);
    assert_eq!(packages.stays.len(), 1);
    assert_eq!(packages.stays[0].name, "work/ada/engine");
    assert!(
        packages.stays[0].why.starts_with("it does not read: "),
        "{:?}",
        packages.stays
    );
    let builds = home.kind(KindName::Builds);
    assert_eq!((builds.goes.len(), builds.stays.len()), (0, 1));
    assert_eq!(builds.stays[0].name, TARGET);
    assert!(
        builds.stays[0].why.starts_with("it does not read: "),
        "{:?}",
        builds.stays
    );
}

/// Break: ask one question with other switches.
#[test]
fn each_question_to_a_clone_goes_with_the_same_switches() {
    let home = Home::new();
    let (program, mark) = (home.path("program"), home.path("mark"));
    let script = format!("#!/bin/sh\ntouch '{}'\n", mark.display());
    program.script(&script).expect("a program");
    let (program, late) = (program.to_string_lossy(), home.path("late.git"));
    home.git(&["init", "-q", "--bare", &late.to_string_lossy()]);
    for (name, value) in [
        ("core.repositoryFormatVersion", "1"),
        ("extensions.partialClone", "late"),
        ("remote.late.url", &late.to_string_lossy()),
        ("remote.late.promisor", "true"),
        ("remote.late.uploadpack", &program),
    ] {
        home.git(&["config", name, value]);
    }
    let objects = home.path("work/ada/engine/.git/objects");
    fs::rename(&objects, home.path("elsewhere")).expect("they move");
    fs::create_dir(&objects).expect("a folder");
    home.kind(KindName::Packages);
    assert!(!mark.exists());
}

/// Break: ask for its commit as for its paths, and the clone doesn't read.
#[test]
fn a_clone_before_its_first_commit_lets_its_build_folder_go() {
    let home = Home::new();
    home.git(&["update-ref", "-d", "HEAD"]);
    home.write("work/ada/engine/web/node_modules/left/index.js", "x");
    home.write("work/ada/engine/web/package-lock.json", "{}");
    home.git(&["rm", "-rq", "--cached", "."]);
    home.git(&["add", "web/package-lock.json"]);
    assert_eq!(home.kind(KindName::Builds).goes.len(), 1);
    let packages = home.kind(KindName::Packages);
    assert_eq!(
        packages.stays[0].why,
        "we couldn't install exactly the same again"
    );
}

/// A system that counts what it starts.
#[derive(Default)]
struct Counts(AtomicUsize);

impl CommandRunner for Counts {
    fn run(&self, command: &Asked) -> Result<Done, RunError> {
        self.0.fetch_add(1, Ordering::Relaxed);
        System::default().run(command)
    }
}

/// Break: read the clone again for each folder, or each lockfile by itself.
#[test]
fn a_look_starts_one_program_more_for_each_folder_of_packages() {
    let home = Home::new();
    home.write("work/ada/engine/.gitignore", "target\nnode_modules\n");
    let started = |folders: usize| {
        for n in 0..folders {
            home.write(
                &format!("work/ada/engine/web{n}/node_modules/left/index.js"),
                "x",
            );
            home.write(&format!("work/ada/engine/web{n}/package-lock.json"), "{}");
        }
        home.git(&["add", "."]);
        home.commit();
        let counts = Counts::default();
        let disk = Disk {
            rules: &home.rules,
            home: home.folder.path(),
            runner: &counts,
            unpressed: None,
        };
        let look = disk
            .look(SystemClock.now().into(), &Ok(Users::default()))
            .expect("a look");
        assert_eq!(look.kinds[2].goes.len(), folders);
        counts.0.into_inner()
    };
    assert_eq!(started(1) + 4, started(5));
}

/// Breaks: ask the clone with a git that follows its settings; or in a sandbox, which a caller that runs in one gets
/// none of.
#[test]
fn no_program_that_a_clone_names_starts_as_its_packages_are_looked_at() {
    let home = Home::new();
    home.write("work/ada/engine/.gitignore", "target\nnode_modules\n");
    home.write("work/ada/engine/web/node_modules/left/index.js", "x");
    home.write("work/ada/engine/web/package-lock.json", "{}");
    home.git(&["add", "web/package-lock.json", ".gitignore"]);
    home.commit();
    let (program, mark) = (home.path("program"), home.path("mark"));
    let script = format!("#!/bin/sh\ntouch '{}'\n", mark.display());
    program.script(&script).expect("a program");
    for name in [
        "core.fsmonitor",
        "filter.mark.clean",
        "filter.mark.smudge",
        "diff.external",
    ] {
        home.git(&["config", name, &program.to_string_lossy()]);
    }
    home.write("work/ada/engine/.git/info/attributes", "* filter=mark\n");
    assert_eq!(home.kind(KindName::Packages).goes.len(), 1);
    assert!(!mark.exists());
}
