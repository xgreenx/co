//! The hook git runs after a merge in the main checkout: `co update` in the background.

use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
    sync::mpsc,
    thread,
    time::Duration,
};

use co_command::laid::{
    Laid,
    Places,
};
use co_core::company::{
    Settings,
    WORK,
};
use co_fixtures::Program as _;
use tempfile::TempDir;

/// Says how it was started into the fifo beside the checkout, whose reader so waits for it.
const CO: &str = r#"#!/bin/sh
echo "$@" > "$(dirname "$0")/../../said"
"#;

/// A home with a main checkout whose hook is the one co lays and whose `bin/co` is [`CO`], and a branch `merged` one
/// commit ahead of its main branch.
struct Fixture {
    home: TempDir,
}

impl Fixture {
    /// The company of the tests, whose main branch is called `main`.
    fn on(main: &str) -> Fixture {
        let fixture = Fixture {
            home: tempfile::tempdir().expect("a folder"),
        };
        let checkout = fixture.main();
        fs::create_dir_all(checkout.join("bin")).expect("a folder");
        checkout.join("bin/co").script(CO).expect("a program");
        let made = Command::new("mkfifo").arg(fixture.said()).status();
        assert!(made.expect("mkfifo runs").success());
        fixture.git(&["init", "-q", "-b", main]);
        for commit in ["one", "two"] {
            fixture.git(&["commit", "-q", "--allow-empty", "-m", commit]);
        }
        fixture.git(&["branch", "merged"]);
        fixture.git(&["reset", "-q", "--hard", "HEAD~1"]);
        checkout
            .join(".git/hooks/post-merge")
            .script(&Laid::PostMerge.text(&Fixture::places(main)))
            .expect("the hook");
        fixture
    }

    fn places(main: &str) -> Places {
        let named = format!("[company]\nmain = {main:?}\n");
        let settings = include_str!("../../../../co-fixtures/build/company.toml")
            .replacen("[company]\n", &named, 1);
        let settings = Settings::read(Path::new("company.toml"), &settings);
        Places::of(
            &settings.expect("the settings"),
            [".cargo/bin", ".node/bin"],
        )
        .expect("its places")
    }

    fn main(&self) -> PathBuf {
        self.home.path().join("main")
    }

    fn said(&self) -> PathBuf {
        self.home.path().join("said")
    }

    fn git(&self, args: &[&str]) {
        let done = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-C"])
            .arg(self.main())
            .args(args)
            .env("HOME", self.home.path())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .status();
        assert!(done.expect("git runs").success(), "{args:?}");
    }

    /// What `co` says of its start after the merge of `merged`.
    fn merge(&self) -> String {
        self.git(&["merge", "-q", "--ff-only", "merged"]);
        let (sent, said) = mpsc::channel();
        let fifo = self.said();
        // The read waits for the hook's `co` to open the fifo; a hook that starts none leaves it waiting.
        thread::spawn(move || sent.send(fs::read_to_string(fifo)));
        said.recv_timeout(Duration::from_secs(60))
            .expect("co starts within a minute")
            .expect("co's line")
    }
}

/// Break: leave the start of `bin/co` out, or the `mkdir` of its log's folder.
#[test]
fn a_merge_updates_co_in_a_home_without_a_work_folder() {
    let fixture = Fixture::on("main");
    assert!(!fixture.home.path().join(&*WORK).exists());

    assert_eq!(fixture.merge(), "update --keep\n");
}

/// Break: write `main` for `@MAIN@` in the hook.
#[test]
fn a_merge_updates_co_on_a_main_branch_of_another_name() {
    assert_eq!(Fixture::on("trunk").merge(), "update --keep\n");
}

/// Breaks: name rustup's folder in the hook itself, or leave out one that the settings name.
#[test]
fn the_hook_looks_for_programs_where_the_settings_say() {
    let text = Laid::PostMerge.text(&Fixture::places("main"));
    let path = "\nPATH=\"$HOME/.cargo/bin:$HOME/.node/bin:$PATH\"\n";
    assert!(text.contains(path), "{text}");
}
