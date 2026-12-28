//! `bin/co`: the launcher that runs the main checkout's binary, `bin/co-current`.

use std::{
    env,
    fs,
    path::{
        Path,
        PathBuf,
    },
    process::{
        Command,
        Output,
    },
};

use co_command::laid::Laid;
use co_fixtures::Program as _;
use tempfile::TempDir;

use super::CompanyText as _;

/// The variable that names a test store, and the one the launcher refuses in its place.
const STORE: [&str; 2] = ["CO_STORE", "COMPANY_TASKS"];

/// A git checkout holding the launcher co lays, with a worktree beside it.
struct Checkouts {
    main: TempDir,
    worktree: TempDir,
}

impl Checkouts {
    /// A main checkout with one commit of `bin/co`, and a worktree of it.
    fn open() -> Checkouts {
        let main = tempfile::tempdir().expect("a main checkout");
        let worktree = tempfile::tempdir().expect("a worktree's parent");
        let checkouts = Checkouts { main, worktree };
        checkouts.git(&["init", "-q", "-b", "main"]);
        fs::create_dir_all(checkouts.main.path().join("bin")).expect("bin");
        checkouts
            .main
            .path()
            .join("bin/co")
            .script(&Laid::Launcher.company_text())
            .expect("the launcher");
        checkouts.git(&["add", "bin/co"]);
        checkouts.git(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "co",
        ]);
        let tree = checkouts.worktree_root();
        checkouts.git(&[
            "worktree",
            "add",
            "-q",
            &tree.to_string_lossy(),
            "-b",
            "work",
        ]);
        checkouts
    }

    fn git(&self, args: &[&str]) {
        let done = Command::new("git")
            .arg("-C")
            .arg(self.main.path())
            .args(args)
            .output()
            .expect("git runs");
        assert!(
            done.status.success(),
            "git {args:?}: {}",
            String::from_utf8_lossy(&done.stderr)
        );
    }

    fn worktree_root(&self) -> PathBuf {
        self.worktree.path().join("tree")
    }

    /// A `bin/co-current` in `checkout` that prints `name` and its arguments.
    fn binary(&self, checkout: &Path, name: &str) {
        let path = checkout.join("bin/co-current");
        path.script(&format!("#!/bin/sh\necho {name} \"$@\"\n"))
            .expect("a binary");
    }

    /// `checkout`'s `bin/co` with `args`, under a test store when given: the variable that names it and its folder.
    fn co(&self, checkout: &Path, args: &[&str], store: Option<(&str, &Path)>) -> Output {
        let mut command = Command::new(checkout.join("bin/co"));
        command.args(args);
        for name in STORE {
            command.env_remove(name);
        }
        command.envs(store);
        command.output().expect("bin/co runs")
    }

    /// `checkout`'s `bin/co` with `args` as git runs a credential helper from `clone`: with `GIT_DIR` naming the
    /// clone's `.git`.
    fn co_from(&self, checkout: &Path, args: &[&str], clone: &Path) -> Output {
        Command::new(checkout.join("bin/co"))
            .args(args)
            .env_remove(STORE[0])
            .env_remove(STORE[1])
            .env("GIT_DIR", clone.join(".git"))
            .output()
            .expect("bin/co runs")
    }

    /// Another repository beside the checkouts, as a member's clone of a product repository is.
    fn clone(&self) -> PathBuf {
        let clone = self.worktree.path().join("clone");
        let made = Command::new("git")
            .args(["init", "-q"])
            .arg(&clone)
            .status();
        assert!(made.expect("git runs").success());
        clone
    }
}

#[test]
fn the_main_checkout_runs_its_binary_with_the_arguments() {
    let checkouts = Checkouts::open();
    checkouts.binary(checkouts.main.path(), "main");
    let ran = checkouts.co(
        checkouts.main.path(),
        &["msg", "send", "dev-3", "a b"],
        None,
    );
    assert!(ran.status.success());
    assert_eq!(
        String::from_utf8_lossy(&ran.stdout),
        "main msg send dev-3 a b\n"
    );
}

#[test]
fn a_worktree_runs_the_main_checkouts_binary_not_its_own() {
    let checkouts = Checkouts::open();
    checkouts.binary(checkouts.main.path(), "main");
    checkouts.binary(&checkouts.worktree_root(), "worktree");
    let ran = checkouts.co(&checkouts.worktree_root(), &["msg", "inbox"], None);
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "main msg inbox\n");
}

#[test]
fn a_test_store_runs_the_checkouts_own_binary_where_it_has_one() {
    let checkouts = Checkouts::open();
    checkouts.binary(checkouts.main.path(), "main");
    let tasks = checkouts.worktree.path().join("tasks");
    let inbox = || {
        checkouts.co(
            &checkouts.worktree_root(),
            &["msg", "inbox"],
            Some((STORE[0], &tasks)),
        )
    };
    assert_eq!(String::from_utf8_lossy(&inbox().stdout), "main msg inbox\n");
    checkouts.binary(&checkouts.worktree_root(), "worktree");
    assert_eq!(
        String::from_utf8_lossy(&inbox().stdout),
        "worktree msg inbox\n"
    );
}

/// Break: run the binary all the same, and a script that means its test store writes to the shared one.
#[test]
fn a_test_store_under_the_older_name_alone_runs_nothing() {
    let checkouts = Checkouts::open();
    let tasks = checkouts.worktree.path().join("tasks");
    checkouts.binary(checkouts.main.path(), "main");
    let ran = checkouts.co(
        &checkouts.worktree_root(),
        &["msg", "inbox"],
        Some((STORE[1], &tasks)),
    );
    assert_eq!(
        (ran.status.code(), ran.stdout.as_slice()),
        (Some(2), &b""[..])
    );
    assert_eq!(
        String::from_utf8_lossy(&ran.stderr),
        "co: COMPANY_TASKS names no store: put the test store's folder in CO_STORE\n"
    );
}

/// Break: name `co update` in a company whose `build/co` pins no program.
#[test]
fn without_a_binary_a_command_refuses_with_the_line_that_builds_one() {
    let checkouts = Checkouts::open();
    let main = fs::canonicalize(checkouts.main.path()).expect("the main checkout");
    let missing = format!("co: {}/bin/co-current is missing: ", main.display());
    let said = |args: &[&str]| {
        let ran = checkouts.co(&checkouts.worktree_root(), args, None);
        assert_eq!(ran.status.code(), Some(1), "{args:?}");
        String::from_utf8_lossy(&ran.stderr).into_owned()
    };
    let setup =
        "put co's program there, as https://github.com/xgreenx/co#the-program says\n";
    assert_eq!(said(&["msg", "inbox"]), format!("{missing}{setup}"));
    fs::create_dir_all(main.join("build/co")).expect("build/co");
    fs::write(main.join("build/co/Cargo.toml"), "").expect("the pin");
    let build = format!("build it once with `{}/bin/co update`\n", main.display());
    for args in [&["msg", "inbox"][..], &["update", "--to", "0.1.0"][..]] {
        assert_eq!(said(args), format!("{missing}{build}"), "{args:?}");
    }
}

#[test]
fn a_helper_git_runs_from_another_clone_runs_the_main_checkouts_binary() {
    let checkouts = Checkouts::open();
    checkouts.binary(checkouts.main.path(), "main");
    let clone = checkouts.clone();
    for checkout in [
        checkouts.main.path().to_path_buf(),
        checkouts.worktree_root(),
    ] {
        let ran =
            checkouts.co_from(&checkout, &["gh-app", "git-credential", "get"], &clone);
        assert_eq!(
            String::from_utf8_lossy(&ran.stdout),
            "main gh-app git-credential get\n",
            "{}: {}",
            checkout.display(),
            String::from_utf8_lossy(&ran.stderr)
        );
    }
}

/// A session's start runs the launcher several times, so it answers from the files of `.git` alone. Break: ask git for
/// the main checkout first, and the worktree's run starts one.
#[test]
fn neither_a_main_checkout_nor_its_worktree_starts_git() {
    let checkouts = Checkouts::open();
    checkouts.binary(checkouts.main.path(), "main");
    let tools = tempfile::tempdir().expect("a folder of tools");
    let git = tools.path().join("git");
    git.script("#!/bin/sh\necho \"$*\" >> \"$0.log\"\nexit 1\n")
        .expect("a git");
    let path =
        env::join_paths([tools.path().to_path_buf(), "/usr/bin".into(), "/bin".into()])
            .expect("a PATH");
    for checkout in [
        checkouts.main.path().to_path_buf(),
        checkouts.worktree_root(),
    ] {
        let ran = Command::new(checkout.join("bin/co"))
            .arg("shims")
            .env_remove(STORE[0])
            .env_remove(STORE[1])
            .env("PATH", &path)
            .output()
            .expect("bin/co runs");
        assert_eq!(String::from_utf8_lossy(&ran.stdout), "main shims\n");
        assert!(
            !tools.path().join("git.log").exists(),
            "{}",
            checkout.display()
        );
    }
}

/// co's git shim runs the launcher, so a git that the launcher starts is the real one: for a checkout whose files don't
/// name the main one, and for the first build, with the shims' folder written on PATH with a slash at its end. Breaks:
/// start git with the shims on PATH, and the two call each other without end; or compare the folder's name with its
/// slash.
#[test]
fn a_git_of_the_launcher_is_no_shim() {
    let checkouts = Checkouts::open();
    let tools = tempfile::tempdir().expect("a folder of tools");
    fs::create_dir(tools.path().join("shims")).expect("a folder of shims");
    for name in ["shims/git", "git"] {
        let git = tools.path().join(name);
        git.script("#!/bin/sh\necho \"$*\" >> \"$0.log\"\nexit 1\n")
            .expect("a git");
    }
    let path = env::join_paths([
        tools.path().join("shims/"),
        tools.path().to_path_buf(),
        "/usr/bin".into(),
        "/bin".into(),
    ])
    .expect("a PATH");
    let asks = |checkout: &Path, word: &str| {
        let ran = Command::new(checkout.join("bin/co"))
            .arg(word)
            .env_remove(STORE[0])
            .env_remove(STORE[1])
            .env("PATH", &path)
            .output()
            .expect("bin/co runs");
        assert!(!ran.status.success());
        assert!(!tools.path().join("shims/git.log").exists(), "{word}");
        fs::remove_file(tools.path().join("git.log")).expect("the real git was asked");
    };
    asks(checkouts.main.path(), "update");
    fs::write(
        checkouts.worktree_root().join(".git"),
        "gitdir: elsewhere\n",
    )
    .expect("a layout of its own");
    asks(&checkouts.worktree_root(), "shims");
}

/// The first build runs the real cargo, past the stand-in of `bin/builds`, which only prints the line to type. Break:
/// take the shims alone off PATH.
#[test]
fn the_first_build_runs_the_real_cargo() {
    let checkouts = Checkouts::open();
    let main = checkouts.main.path();
    fs::create_dir_all(main.join("build/co")).expect("build/co");
    let rev = "0".repeat(40);
    let pin =
        format!("co-cli = {{ git = \"https://github.com/ada/co\", rev = \"{rev}\" }}\n");
    fs::write(main.join("build/co/Cargo.toml"), pin).expect("the pin");
    fs::write(main.join("build/company.toml"), "").expect("the settings");
    checkouts.git(&["add", "build"]);
    checkouts.git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-q",
        "-m",
        "pin",
    ]);
    let tools = tempfile::tempdir().expect("a folder of tools");
    fs::create_dir(tools.path().join("builds")).expect("a folder of stand-ins");
    for name in ["builds/cargo", "cargo"] {
        tools
            .path()
            .join(name)
            .script("#!/bin/sh\necho \"$*\" >> \"$0.log\"\nexit 1\n")
            .expect("a cargo");
    }
    let path = env::join_paths([
        tools.path().join("builds"),
        tools.path().to_path_buf(),
        "/usr/bin".into(),
        "/bin".into(),
    ])
    .expect("a PATH");
    // The first build clears a folder of its own under HOME.
    let home = tempfile::tempdir().expect("a home");
    let ran = Command::new(main.join("bin/co"))
        .arg("update")
        .env_remove(STORE[0])
        .env_remove(STORE[1])
        .env("PATH", &path)
        .env("HOME", home.path())
        .output()
        .expect("bin/co runs");
    assert!(!ran.status.success());
    assert!(
        !tools.path().join("builds/cargo.log").exists(),
        "the stand-in ran"
    );
    let asked = fs::read_to_string(tools.path().join("cargo.log"))
        .expect("the real cargo was asked");
    assert!(
        asked.starts_with("install --git https://github.com/ada/co"),
        "{asked}"
    );
}

/// Break: leave the real git out of the refusal, and nobody in a session knows a way back.
#[test]
fn without_a_binary_a_git_call_is_refused_with_the_way_back() {
    let checkouts = Checkouts::open();
    let tools = tempfile::tempdir().expect("a folder of tools");
    fs::create_dir(tools.path().join("shims")).expect("a folder of shims");
    for name in ["shims/git", "git"] {
        let git = tools.path().join(name);
        git.script("#!/bin/sh\ntouch \"$0.ran\"\n").expect("a git");
    }
    let path = env::join_paths([
        tools.path().join("shims"),
        tools.path().to_path_buf(),
        "/usr/bin".into(),
        "/bin".into(),
    ])
    .expect("a PATH");
    let ran = Command::new(checkouts.main.path().join("bin/co"))
        .args(["git", "--", "commit"])
        .env_remove(STORE[0])
        .env_remove(STORE[1])
        .env("PATH", path)
        .output()
        .expect("bin/co runs");
    let said = String::from_utf8_lossy(&ran.stderr);
    assert!(!ran.status.success());
    let real = tools.path().join("git");
    assert!(
        said.contains(&format!("the real git: {}\n", real.display())),
        "{said}"
    );
    assert!(!real.with_extension("ran").exists());
    assert!(!tools.path().join("shims/git.ran").exists());
}
