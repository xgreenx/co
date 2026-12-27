//! [`OthersClone`]: git reads a clone, and no program that the clone names starts.

use std::{
    error::Error,
    fs,
    path::PathBuf,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    OthersClone,
    RunError,
    System,
};
use co_fixtures::{
    AnySystem,
    Program as _,
    Suite,
    github::Repo,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// A clone with one changed file, and a program that leaves a mark where it starts.
struct Bench {
    suite: Suite,
}

impl Bench {
    fn open() -> Outcome<Bench> {
        let bench = Bench {
            suite: Suite::open()?,
        };
        let clone = bench.clone();
        fs::create_dir_all(&clone)?;
        clone.run(&["init", "-q", "-b", "main"]);
        fs::write(clone.join("engine"), "one\n")?;
        clone.commit_paths(&["engine"], "first");
        fs::write(clone.join("engine"), "two\n")?;
        bench
            .program()
            .script(&format!("#!/bin/sh\ntouch '{}'\n", bench.mark().display()))?;
        Ok(bench)
    }

    fn clone(&self) -> PathBuf {
        self.suite.root().join("clone")
    }

    fn mark(&self) -> PathBuf {
        self.suite.root().join("mark")
    }

    fn program(&self) -> PathBuf {
        self.suite.root().join("program")
    }

    /// The clone's setting `name` is the program.
    fn sets(&self, name: &str) {
        self.clone()
            .run(&["config", name, &self.program().to_string_lossy()]);
    }

    /// What git lists as changed, and that no program of the clone started.
    fn changed(&self) -> Outcome<String> {
        let clone = self.clone();
        let asked = OthersClone::at(&clone, &AnySystem, Duration::from_secs(60))
            .git(&["status", "--porcelain"])?;
        assert!(!self.mark().exists(), "a program of the clone started");
        Ok(String::from_utf8(asked.checked()?.stdout)?)
    }
}

/// Break: leave out one of the settings.
#[test]
fn no_monitor_hook_or_filter_of_the_clone_starts() -> Outcome {
    let bench = Bench::open()?;
    bench.sets("core.fsmonitor");
    assert_eq!(bench.changed()?, " M engine\n");

    let bench = Bench::open()?;
    let hooks = bench.suite.root().join("hooks");
    fs::create_dir(&hooks)?;
    fs::rename(bench.program(), hooks.join("post-index-change"))?;
    bench
        .clone()
        .run(&["config", "core.hooksPath", &hooks.to_string_lossy()]);
    assert_eq!(bench.changed()?, " M engine\n");

    let bench = Bench::open()?;
    bench.sets("filter.mark.clean");
    fs::write(bench.clone().join(".gitattributes"), "* filter=mark\n")?;
    assert_eq!(bench.changed()?, " M engine\n?? .gitattributes\n");

    let bench = Bench::open()?;
    bench.sets("filter.mark.clean");
    let attributes = bench.suite.root().join("attributes");
    fs::write(&attributes, "* filter=mark\n")?;
    bench.clone().run(&[
        "config",
        "core.attributesFile",
        &attributes.to_string_lossy(),
    ]);
    assert_eq!(bench.changed()?, " M engine\n");
    Ok(())
}

/// Breaks: run git without its sandbox; or take a git that failed for one that found nothing.
#[cfg(target_os = "macos")]
#[test]
fn a_filter_of_the_clone_s_own_attributes_is_refused_and_a_required_one_ends_git()
-> Outcome {
    let bench = Bench::open()?;
    bench.sets("filter.mark.clean");
    let info = bench.clone().join(".git/info");
    fs::create_dir_all(&info)?;
    fs::write(info.join("attributes"), "* filter=mark\n")?;
    assert_eq!(bench.changed()?, " M engine\n");
    bench
        .clone()
        .run(&["config", "filter.mark.required", "true"]);
    assert!(bench.changed().is_err());
    assert!(!bench.mark().exists());
    Ok(())
}

/// A caller that itself runs in a sandbox; on Linux, one on a system without any.
struct Boxed;

impl CommandRunner for Boxed {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        if cfg!(not(target_os = "macos")) {
            return System::default().run(command);
        }
        let around = ["/usr/bin/sandbox-exec", "-p", "(version 1)(allow default)"]
            .map(str::to_owned);
        let argv = around.into_iter().chain(command.argv().iter().cloned());
        System::default().run(&command.clone().with_argv(argv))
    }
}

/// Break: run git plainly where the sandbox does not start.
#[test]
fn a_clone_is_not_read_where_the_sandbox_does_not_start() -> Outcome {
    let bench = Bench::open()?;
    bench.sets("filter.mark.clean");
    let info = bench.clone().join(".git/info");
    fs::create_dir_all(&info)?;
    fs::write(info.join("attributes"), "* filter=mark\n")?;
    let clone = bench.clone();
    let asked = OthersClone::at(&clone, &Boxed, Duration::from_secs(60))
        .git(&["status", "--porcelain"]);
    assert!(
        matches!(&asked, Err(RunError::Unread { clone: named, .. }) if *named == clone),
        "{asked:?}"
    );
    assert!(!bench.mark().exists(), "a program of the clone started");
    Ok(())
}

/// Break: let git look for a clone above the folder.
#[test]
fn a_folder_that_is_no_clone_is_none_of_the_clone_around_it() -> Outcome {
    let bench = Bench::open()?;
    let inner = bench.clone().join("inner");
    fs::create_dir(&inner)?;
    let asked = OthersClone::at(&inner, &AnySystem, Duration::from_secs(60))
        .git(&["status", "--porcelain"])?;
    assert!(!asked.succeeded());
    Ok(())
}
