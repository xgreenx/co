//! A run: what it deletes, what it leaves, and how the next one ends the work of one that died.

use std::{
    fs::{
        self,
        File,
    },
    os::unix::fs::{
        MetadataExt as _,
        symlink,
    },
    path::PathBuf,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    RunError,
    System,
    SystemClock,
};
use co_disk::{
    Cache,
    Disk,
    KeepError,
    Kind,
    KindName,
    Ran,
    Run,
    RunLog,
    Users,
    UsersError,
};
use co_docker::{
    Docker as Dockers,
    GaveBack,
    UNHURRIED,
};
use co_sys::LSOF;
use rustix::fs::{
    FlockOperation,
    flock,
};

use crate::{
    Home,
    TARGET,
};

/// The folder that takes what goes of the clone's build folder.
const ASIDE: &str = "work/ada/engine/target/.co-disk-goes";

/// The machine as it is, with a Docker that prints this.
struct Docker(&'static str);

impl CommandRunner for Docker {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        if command.argv()[0] != "docker" {
            return System::default().run(command);
        }
        Ok(Done {
            program: "docker".to_owned(),
            code: Some(0),
            signal: None,
            stdout: self.0.into(),
            stderr: Vec::new(),
        })
    }
}

impl Home {
    fn log(&self) -> RunLog {
        RunLog::at(self.path("runs.jsonl"))
    }

    /// The last run's account, once one over `chosen` ended with nobody using anything.
    fn free(&self, chosen: &[Kind]) -> Ran {
        self.free_until(chosen, &|| false)
    }

    fn free_until(&self, chosen: &[Kind], stopped: &dyn Fn() -> bool) -> Ran {
        let log = self.log();
        let disk = Disk {
            rules: &self.rules,
            home: self.folder.path(),
            runner: &Docker("/disk: 2 KiB (2048 bytes) trimmed\n"),
            unpressed: None,
        };
        let run = Run {
            disk: &disk,
            log: &log,
            users: &|| Ok(Users::default()),
            stopped,
            clock: &SystemClock,
        };
        run.free(chosen).expect("a run");
        log.last().expect("the log").expect("a run")
    }

    /// Asserts that a run over what the look before `changed` showed leaves the build folder whole, and why.
    fn left_after(&mut self, changed: impl FnOnce(&mut Home), why: &str) {
        let seen = self.kind(KindName::Builds);
        changed(self);
        let ran = self.free(&[seen]);
        assert_eq!(ran.went, []);
        assert_eq!(ran.stays.len(), 1);
        assert_eq!(ran.stays[0].stay.why, why);
        assert!(self.path(TARGET).join("debug/deps/engine.o").exists());
    }

    fn is_there(&self, path: &str) -> bool {
        fs::symlink_metadata(self.path(path)).is_ok()
    }
}

/// Breaks: delete the folder whole, let what a run does not know go with the rest, or keep it all for a change in the
/// clone that no commit holds.
#[test]
fn a_run_deletes_what_cargo_wrote_and_nothing_else() {
    let home = Home::new();
    home.write(&format!("{TARGET}/debug/results.json"), "{}");
    home.write("work/ada/engine/new.rs", "");
    let seen = home.kind(KindName::Builds);
    let ran = home.free(std::slice::from_ref(&seen));

    let [gone] = ran.went.as_slice() else {
        panic!("{ran:?}")
    };
    assert_eq!(
        (gone.kind, gone.things, gone.bytes),
        (KindName::Builds, 1, seen.goes[0].bytes)
    );
    assert!(ran.ended.is_some() && ran.free_after.is_some());
    assert_eq!(ran.docker, Some(GaveBack::Bytes(2048)));
    for left in ["CACHEDIR.TAG", "debug/.cargo-lock", "debug/results.json"] {
        assert!(home.is_there(&format!("{TARGET}/{left}")), "{left}");
    }
    assert!(home.is_there("work/ada/engine/new.rs"));
    for gone in [
        "debug/deps",
        "debug/engine",
        "debug/engine.d",
        ".co-disk-goes",
    ] {
        assert!(!home.is_there(&format!("{TARGET}/{gone}")), "{gone}");
    }
}

/// Break: follow a link while deleting.
#[test]
fn a_link_in_a_build_folder_goes_and_what_it_leads_to_stays() {
    let home = Home::new();
    home.write("results/one", "a result");
    symlink(
        home.path("results"),
        home.path(TARGET).join("debug/deps/results"),
    )
    .expect("a link");
    home.free(&[home.kind(KindName::Builds)]);
    assert!(!home.is_there(&format!("{TARGET}/debug/deps")));
    assert!(home.is_there("results/one"));
}

/// Break: take what the look showed without looking again.
#[test]
fn a_build_that_began_since_the_look_keeps_its_folder() {
    let mut home = Home::new();
    let lock = File::open(home.path(TARGET).join("debug/.cargo-lock")).expect("the lock");
    let begins =
        |_: &mut Home| flock(&lock, FlockOperation::LockExclusive).expect("a build");
    home.left_after(begins, "a build runs in it");
}

/// Break: go by the settings of the look.
#[test]
fn a_folder_the_settings_name_no_more_stays() {
    let mut home = Home::new();
    home.left_after(
        |home| home.rules.clones.clear(),
        "we don't know what it is, so it stays",
    );
    home.rules.clones.push("work/ada".into());
    home.left_after(
        |home| home.rules.keep.push(TARGET.into()),
        "it is marked to be kept",
    );
}

/// Break: look for the stop once, before the first thing.
#[test]
fn a_stop_ends_the_run_after_the_thing_it_is_at() {
    let mut home = Home::new();
    home.build("shared");
    home.rules.builds.push("shared".into());
    let seen = home.kind(KindName::Builds);
    assert_eq!(seen.goes.len(), 2);
    let first = seen.goes[0].name.clone();
    let path = home.path(&first).join("debug/deps");
    let ran = home.free_until(&[seen], &|| !path.exists());
    assert_eq!(ran.went.iter().map(|gone| gone.things).sum::<usize>(), 1);
    assert!(ran.ended.is_some());
}

/// Breaks: move first and write it down after; or delete the folder by its path alone.
#[test]
fn the_next_run_ends_what_a_dead_one_moved_aside_and_only_that() {
    let home = Home::new();
    let aside = home.path(ASIDE);
    fs::create_dir(&aside).expect("a folder");
    fs::rename(home.path(TARGET).join("debug/deps"), aside.join("0")).expect("a move");
    let held = fs::symlink_metadata(&aside).expect("the folder");
    let takes = |ino: u64| {
        format!(
            r#"{{"takes":{{"kind":"builds","name":"{TARGET}","aside":"{}","dev":{},"ino":{ino},"paths":[]}}}}"#,
            aside.display(),
            held.dev()
        )
    };

    // Another folder stands where the log names one.
    home.write("runs.jsonl", &takes(held.ino() + 1));
    home.free(&[]);
    assert!(aside.join("0/engine.o").exists());

    // A line that a death cut short stands before it.
    home.write(
        "runs.jsonl",
        &format!("{{\"takes\":{{\"ki\n{}", takes(held.ino())),
    );
    let ran = home.free(&[]);
    assert!(!aside.exists());
    assert_eq!(ran.stays, []);
}

/// Breaks: take a cache while a program fetches into it; or take the empty folder of a run that died for a part of it.
#[test]
fn a_cache_goes_once_nobody_fetches_into_it() {
    let mut home = Home::new();
    home.write("cache/crates/engine.crate", "a crate");
    home.write("cache/.lock", "");
    fs::create_dir(home.path("cache/crates/.co-disk-goes")).expect("a dead run's folder");
    home.rules.caches = vec![Cache {
        path: PathBuf::from("cache/crates"),
        locks: vec!["cache/.lock".into()],
        by_press: false,
    }];
    let seen = home.kind(KindName::Caches);
    let lock = File::open(home.path("cache/.lock")).expect("the lock");
    flock(&lock, FlockOperation::LockShared).expect("a fetch");
    let ran = home.free(std::slice::from_ref(&seen));
    assert_eq!(ran.stays[0].stay.why, "a program fetches into it");
    assert!(home.is_there("cache/crates/engine.crate"));

    flock(&lock, FlockOperation::Unlock).expect("its end");
    assert_eq!(home.free(&[seen]).went.len(), 1);
    assert!(home.is_there("cache/crates") && !home.is_there("cache/crates/engine.crate"));
}

/// Break: count the folder of a run that died among what a cache holds.
#[test]
fn a_cache_goes_whole_after_a_run_that_died_before_its_first_move() {
    let mut home = Home::new();
    home.write("cache/engine.crate", "a crate");
    fs::create_dir(home.path("cache/.co-disk-goes")).expect("a folder");
    home.rules.caches = vec![Cache {
        path: PathBuf::from("cache"),
        locks: Vec::new(),
        by_press: false,
    }];
    let ran = home.free(&[home.kind(KindName::Caches)]);
    assert_eq!(ran.stays, []);
    assert_eq!(
        fs::read_dir(home.path("cache")).expect("the cache").count(),
        0
    );
}

/// Breaks: compare the spelling of a kept folder, or let a misspelt one pass unheard.
#[test]
fn a_kept_folder_holds_by_any_of_its_names_and_a_lost_one_stops_the_run() {
    let mut home = Home::new();
    symlink(home.path("work"), home.path("other")).expect("a link");
    home.rules.keep = vec!["other/ada/engine".into()];
    home.stays("it is marked to be kept");

    home.rules.keep = Vec::new();
    let seen = home.kind(KindName::Builds);
    home.rules.keep = vec!["work/adda".into()];
    let disk = Disk {
        rules: &home.rules,
        home: home.folder.path(),
        runner: &System::default(),
        unpressed: None,
    };
    let run = Run {
        disk: &disk,
        log: &home.log(),
        users: &|| Ok(Users::default()),
        stopped: &|| false,
        clock: &SystemClock,
    };
    let refused = run
        .free(&[seen])
        .expect_err("a kept folder that is not there");
    assert!(refused.to_string().contains("work/adda"), "{refused}");
    assert!(home.is_there(&format!("{TARGET}/debug/deps/engine.o")));
}

/// Breaks: take a kept path for one that is gone, or that is there, where the system does not say.
#[test]
fn a_kept_path_that_does_not_read_stops_the_run_with_the_reason() {
    let mut home = Home::new();
    home.write("work/note", "a file");
    home.rules.keep = vec!["work/note/deep".into()];
    let why = home
        .rules
        .keep_holds(home.folder.path())
        .expect_err("a path through a file");
    assert!(matches!(why, KeepError::Unread { .. }), "{why}");
}

/// A machine whose `lsof` ends with this code and prints this, and whose Docker has no container.
struct Lsof<'a>(Option<i32>, &'a str);

impl CommandRunner for Lsof<'_> {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let stdout = match command.argv()[0].as_str() {
            LSOF => self.1,
            _ => "",
        };
        Ok(Done {
            program: command.argv()[0].clone(),
            code: self.0,
            signal: None,
            stdout: stdout.into(),
            stderr: Vec::new(),
        })
    }
}

/// Break: take what a killed `lsof` had printed for the whole list.
#[test]
fn a_list_of_open_files_that_was_cut_off_is_none() {
    let now = |code| Users::now(&Lsof(code, "p1\ncinit\nn/\n"), None);
    assert!(matches!(now(None), Err(UsersError::CutOff)));
    assert!(matches!(now(Some(2)), Err(UsersError::CutOff)));
    assert_eq!(now(Some(0)).expect("a list").open.len(), 1);
}

/// Break: start `lsof` by its name alone: launchd's search path has no `/usr/sbin`, and everything stays.
#[cfg(target_os = "macos")]
#[test]
fn lsof_is_started_without_a_search_path() {
    let there = std::path::Path::new(LSOF);
    assert!(there.is_absolute() && there.exists(), "{LSOF}");
    assert_eq!(
        Users::now(&Lsof(Some(0), "p1\ncinit\nn/\n"), None)
            .expect("a list")
            .open
            .len(),
        1
    );
}

/// A machine whose Docker is off, where `lsof` prints this.
struct Off(String);

impl CommandRunner for Off {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let docker = command.argv()[0] == "docker";
        Lsof(Some(i32::from(docker)), &self.0).run(command)
    }
}

/// A machine whose Docker is there and does not answer in time.
struct Silent;

impl CommandRunner for Silent {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        match command.argv()[0].as_str() {
            "docker" => Err(RunError::Timeout {
                program: "docker".to_owned(),
                deadline: Duration::from_secs(1),
            }),
            _ => Lsof(Some(0), "p1\ncinit\nn/\n").run(command),
        }
    }
}

/// Breaks: let every folder stay while Docker is off; let one go that a container can see; compare a link's own path; go
/// by the settings alone, and not by the processes; go by another Docker's answer alone; or take a silent one for off.
#[test]
fn while_docker_is_off_a_folder_stays_only_where_a_container_can_see_it() {
    let home = Home::new();
    let idle = || Off("p1\ncinit\nn/\n".to_owned());
    let next = |folder: &str| Users::now(&idle(), Some(vec![home.path(folder)]));

    let builds = home.look(&next("work/shared")).kinds.swap_remove(0);
    assert_eq!(builds.goes[0].name, TARGET);
    assert_eq!(builds.stays, []);

    symlink(home.path("work/ada"), home.path("shared")).expect("a link");
    for seen in [
        "",
        "work/ada/engine",
        "work/ada/engine/target/debug",
        "shared",
    ] {
        home.stays_beside(&next(seen), "a container can see it once Docker is on");
    }

    let open = fs::canonicalize(home.path(TARGET))
        .expect("the folder")
        .join("debug/engine");
    let used = Off(format!("p7\ncengine\nn{}\n", open.display()));
    home.stays_beside(
        &Users::now(&used, Some(Vec::new())),
        "engine is using it (process 7)",
    );

    let another = Users::now(
        &Lsof(Some(0), "p1\ncinit\nn/\n"),
        Some(vec![home.path("work")]),
    );
    home.stays_beside(&another, "a container can see it once Docker is on");

    assert!(matches!(
        Users::now(&idle(), None),
        Err(UsersError::Docker(_))
    ));
    let silent = Users::now(&Silent, Some(Vec::new()));
    assert!(matches!(
        silent,
        Err(UsersError::Docker(RunError::Timeout { .. }))
    ));
}

/// Break: go by the files a process has open alone; it closes each module once it has read it.
#[test]
fn packages_that_a_process_reads_through_a_link_stay() {
    let home = Home::new();
    home.write("work/ada/engine/web/node_modules/left/index.js", "a module");
    home.write("work/ada/engine/web/package-lock.json", "{}");
    home.git(&["add", "web/package-lock.json"]);
    home.commit();
    home.write("elsewhere/web/tests/a.js", "a test");
    let packages = home.path("work/ada/engine/web/node_modules");
    symlink(packages, home.path("elsewhere/web/node_modules")).expect("a link");

    let works = home.path("elsewhere/web/tests");
    let printed = format!("p7\ncnode\nfcwd\nn{}\nf0\nn/dev/null\n", works.display());
    let users = Users::now(&Lsof(Some(0), &printed), None);
    let packages = home.look(&users).kinds.swap_remove(2);
    assert_eq!(packages.goes, []);
    assert_eq!(packages.stays[0].why, "node is using it (process 7)");
}

/// Break: take an answer without a number for nothing to give back.
#[test]
fn a_docker_that_names_no_bytes_gave_nothing_back_and_says_so() {
    let gave = GaveBack::from(
        Dockers::of_account(&Docker("the operation is not supported"))
            .give_back(UNHURRIED),
    );
    let GaveBack::Nothing(why) = gave else {
        panic!("{gave:?}")
    };
    assert!(why.contains("not supported"), "{why}");
}
