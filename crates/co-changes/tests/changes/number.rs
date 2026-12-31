//! A made-up repository of `co` with an origin beside it, whose next number is cut. A stand-in for `gh` plays GitHub.

use std::{
    env,
    fs,
    os::unix::fs::PermissionsExt as _,
    path::{
        Path,
        PathBuf,
    },
    process::Command,
};

use tempfile::TempDir;

use crate::{
    Ended,
    co_changes,
    write,
};

/// It answers from the files beside it and keeps the arguments of the request that it opens.
const GH: &str = r#"#!/bin/sh
case "$1 $2" in
"pr list") cat "$0.open" ;;
"pr create") [ ! -e "$0.refuses" ] || { echo "no place is free" >&2; exit 1; }
  printf '%s\n' "$@" > "$0.opened"; echo https://github.com/acme/co/pull/8 ;;
*) exit 1 ;;
esac
"#;

/// Two requests that are no number's: one of a change, and one from a copy of the repository.
const OTHERS: &str = r#"{"url": "https://github.com/acme/co/pull/6", "headRefName": "a-change", "isCrossRepository": false},
{"url": "https://github.com/acme/co/pull/5", "headRefName": "version-9.9.9", "isCrossRepository": true}"#;
/// The request of a number.
const OPEN: &str = r#"{"url": "https://github.com/acme/co/pull/7", "headRefName": "version-0.3.1", "isCrossRepository": false}"#;

const OPENED: &str = "https://github.com/acme/co/pull/8\n";

struct Repository {
    folder: TempDir,
}

impl Repository {
    /// `main` at 0.3.0, which is published, with no note.
    fn new() -> Self {
        let folder = TempDir::new().expect("a folder");
        let own = Self { folder };
        write(own.folder.path(), "bin/gh", GH);
        let runs = fs::Permissions::from_mode(0o755);
        fs::set_permissions(own.gh(""), runs).expect("it runs");
        own.requests("");
        own.git_at(
            own.folder.path(),
            &[
                "init",
                "--quiet",
                "--bare",
                "--initial-branch=main",
                "origin.git",
            ],
        );
        own.git_at(
            own.folder.path(),
            &["clone", "--quiet", "origin.git", "clone"],
        );
        own.write(
            "CHANGELOG.md",
            "# Changes\n\n## 0.3.0\n\n**Changed**\n\n- One.\n",
        );
        own.holds("0.3.0");
        own.write(
            "Cargo.lock",
            "[[package]]\nname = \"a\"\nversion = \"0.3.0\"\n\n\
             [[package]]\nname = \"co-cli\"\nversion = \"0.3.0\"\n",
        );
        own.state();
        own.git(&["tag", "0.3.0"]);
        own.git(&["push", "--quiet", "origin", "0.3.0"]);
        own
    }

    fn clone(&self) -> PathBuf {
        self.folder.path().join("clone")
    }

    /// The stand-in, or the file beside it that ends with `name`.
    fn gh(&self, name: &str) -> PathBuf {
        self.folder.path().join(format!("bin/gh{name}"))
    }

    /// `command` with the stand-in first on its path, and with no settings of git but its own.
    fn alone<'a>(&self, command: &'a mut Command) -> &'a mut Command {
        let path = env::var("PATH").expect("a path");
        let bin = self.folder.path().join("bin");
        command
            .env("PATH", format!("{}:{path}", bin.display()))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1");
        for who in ["AUTHOR", "COMMITTER"] {
            command.env(format!("GIT_{who}_NAME"), "t@t");
            command.env(format!("GIT_{who}_EMAIL"), "t@t");
        }
        command
    }

    fn git_at(&self, at: &Path, words: &[&str]) -> String {
        let mut git = Command::new("git");
        let done = self.alone(git.args(words).current_dir(at)).output();
        let done = done.expect("git starts");
        assert!(done.status.success(), "{words:?}: {done:?}");
        String::from_utf8(done.stdout)
            .expect("text")
            .trim()
            .to_owned()
    }

    fn git(&self, words: &[&str]) -> String {
        self.git_at(&self.clone(), words)
    }

    /// What git says in the origin.
    fn origin(&self, words: &[&str]) -> String {
        self.git_at(&self.folder.path().join("origin.git"), words)
    }

    fn write(&self, file: &str, text: &str) {
        write(&self.clone(), file, text);
    }

    /// The manifest holds `version`.
    fn holds(&self, version: &str) {
        let text = format!("[package]\nname = \"co-cli\"\nversion = \"{version}\"\n");
        self.write("crates/co-cli/Cargo.toml", &text);
    }

    /// Pushes the files as a state of main and answers its commit.
    fn state(&self) -> String {
        self.git(&["add", "."]);
        self.git(&["commit", "--quiet", "-m", "a state"]);
        self.git(&["push", "--quiet", "origin", "HEAD:main"]);
        self.git(&["rev-parse", "HEAD"])
    }

    /// The open requests that GitHub tells.
    fn requests(&self, open: &str) {
        fs::write(self.gh(".open"), format!("[{open}]")).expect("the requests");
    }

    /// Has origin say that `commit` serves.
    fn serves(&self, commit: &str) {
        let to = format!("{commit}:refs/served/main");
        self.git(&["push", "--quiet", "--force", "origin", &to]);
    }

    /// A state of main with `note`, which served, and open requests that are no number's.
    fn noted(&self, note: &str) -> String {
        self.requests(OTHERS);
        self.write(&format!("changes/{note}"), "- Two.\n");
        let commit = self.state();
        self.serves(&commit);
        commit
    }

    fn ended(&self, words: &[&str]) -> Ended {
        let mut command = co_changes(&self.clone(), words);
        self.alone(&mut command).output().expect("it starts").into()
    }

    fn opened(&self) -> String {
        fs::read_to_string(self.gh(".opened")).expect("a request was opened")
    }

    /// No number was cut, and no request opened.
    #[track_caller]
    fn untouched(&self) {
        assert_eq!(self.origin(&["branch", "--list", "version-*"]), "");
        assert!(!self.gh(".opened").exists());
    }

    /// None is due, and it says `why`.
    #[track_caller]
    fn not_due(&self, why: &str) {
        let ended = self.ended(&["number"]);
        assert_eq!((ended.code, ended.out.as_str()), (Some(0), ""));
        assert!(ended.err.contains(why), "{}", ended.err);
        self.untouched();
    }
}

/// Breaks: grow the last number for a note that asks something; move the number of another package too.
#[test]
fn a_note_brings_the_next_number() {
    for (note, next) in [("a.changed.md", "0.3.1"), ("a.do.md", "0.4.0")] {
        let own = Repository::new();
        own.noted(note);

        assert_eq!(own.ended(&["number"]), Ended::well(OPENED));

        let branch = format!("version-{next}");
        let changed = own.origin(&["diff", "--name-only", &format!("main...{branch}")]);
        let note = format!("changes/{note}");
        let files = [
            "CHANGELOG.md",
            "Cargo.lock",
            &note,
            "crates/co-cli/Cargo.toml",
        ];
        assert_eq!(changed.lines().collect::<Vec<_>>(), files);
        let log = own.origin(&["show", &format!("{branch}:CHANGELOG.md")]);
        assert!(log.contains(&format!("## {next}\n")), "{log}");
        assert!(log.contains("- Two."), "{log}");
        let lock = own.origin(&["show", &format!("{branch}:Cargo.lock")]);
        assert!(lock.contains("name = \"a\"\nversion = \"0.3.0\""), "{lock}");
        let moved = format!("name = \"co-cli\"\nversion = \"{next}\"");
        assert!(lock.contains(&moved), "{lock}");
        let message = own.origin(&["log", "-1", "--format=%B", &branch]);
        assert!(
            message.starts_with(&format!("chore: version {next}\n")),
            "{message}"
        );
        assert!(message.contains("Signed-off-by: "), "{message}");
        assert!(own.opened().lines().any(|word| word == "--draft"));
        assert_eq!(own.git(&["worktree", "list"]).lines().count(), 1);
    }
}

/// Break: leave a note that came or changed after the state that served, whose change the release holds too.
#[test]
fn a_number_tells_every_note_of_the_tip() {
    let own = Repository::new();
    own.write("changes/edited.changed.md", "- An early text.\n");
    let served = own.noted("a.changed.md");
    own.write("changes/edited.changed.md", "- A later text.\n");
    own.write("changes/new.do.md", "- A step to take.\n");
    let main = own.state();

    assert_eq!(own.ended(&["number"]), Ended::well(OPENED));

    assert_eq!(own.origin(&["rev-parse", "version-0.4.0^"]), main);
    let log = own.origin(&["show", "version-0.4.0:CHANGELOG.md"]);
    for told in ["- Two.", "- A later text.", "- A step to take."] {
        assert!(log.contains(told), "{log}");
    }
    assert!(!log.contains("early"), "{log}");
    let left = own.origin(&["ls-tree", "--name-only", "version-0.4.0", "changes/"]);
    assert_eq!(left, "");
    let (served, main, opened) = (&served[..8], &main[..8], own.opened());
    for told in [
        format!("`main` at {served} served"),
        format!("from `main` at {main}"),
        format!("tells it up to {main}"),
        format!("git diff --name-status {main} origin/main -- 'changes/*.md'"),
    ] {
        assert!(opened.contains(&told), "{opened}");
    }
}

/// Breaks: cut what it names; print why no number is due where a caller reads the number.
#[test]
fn a_look_alone_opens_nothing() {
    let own = Repository::new();
    let served = own.noted("a.changed.md");
    let due = format!("co 0.3.1 is due, from main at {}\n", &served[..8]);
    assert_eq!(own.ended(&["number", "due"]), Ended::well(&due));
    own.untouched();

    own.requests(OPEN);
    let open = Ended::told(0, "https://github.com/acme/co/pull/7 is open");
    assert_eq!(own.ended(&["number", "due"]), open);
}

/// Break: cut the number again, and its push is refused, for the branch is there with another commit.
#[test]
fn a_request_that_was_refused_is_opened_by_the_next_call() {
    let own = Repository::new();
    let served = own.noted("a.changed.md");
    fs::write(own.gh(".refuses"), "").expect("GitHub refuses");
    let refused = Ended::told(1, "`gh pr create` failed: no place is free");
    assert_eq!(own.ended(&["number"]), refused);
    let left = own.origin(&["rev-parse", "version-0.3.1"]);
    own.noted("b.changed.md");
    fs::remove_file(own.gh(".refuses")).expect("GitHub takes it");

    assert_eq!(own.ended(&["number"]), Ended::well(OPENED));

    assert_eq!(own.origin(&["rev-parse", "version-0.3.1"]), left);
    let told = format!("`main` at {} served", &served[..8]);
    assert!(own.opened().contains(&told));
}

/// Break: open a request whose text names a state that nobody knows to have served.
#[test]
fn a_branch_that_names_no_state_is_not_opened() {
    let own = Repository::new();
    own.noted("a.changed.md");
    own.git(&["push", "--quiet", "origin", "HEAD:refs/heads/version-0.3.1"]);

    let why = "the branch version-0.3.1 names no state: delete it and call this again";
    assert_eq!(own.ended(&["number"]), Ended::told(1, why));
    assert!(!own.gh(".opened").exists());
}

#[test]
fn nothing_is_cut_without_a_state_that_served() {
    Repository::new().not_due("no state of main has served");
}

#[test]
fn nothing_is_cut_without_a_note() {
    let own = Repository::new();
    own.serves("HEAD");
    own.not_due("has no note");
    // It names no section, so the cut would refuse it.
    own.noted("a.fixed.md");
    own.not_due("has no note");
    own.git(&["rm", "--quiet", "changes/a.fixed.md"]);

    own.noted("a.changed.md");
    own.git(&["rm", "--quiet", "changes/a.changed.md"]);
    own.state();
    own.not_due("main has no note left");
}

#[test]
fn nothing_is_cut_beside_an_open_number() {
    let own = Repository::new();
    // The note makes the next number another one than the open request has.
    own.noted("a.do.md");
    own.requests(&format!("{OTHERS},{OPEN}"));
    own.not_due("https://github.com/acme/co/pull/7 is open");
}

#[test]
fn nothing_is_cut_while_a_number_is_on_its_way() {
    let own = Repository::new();
    own.noted("a.changed.md");
    own.holds("0.3.1");
    own.state();
    own.not_due("0.3.1 is on its way");
}

/// Break: take the word of whoever moved the ref for a commit that never came to main.
#[test]
fn a_state_beside_main_cuts_nothing() {
    let own = Repository::new();
    own.noted("a.changed.md");
    own.git(&["switch", "--quiet", "--create", "beside"]);
    own.write("changes/b.do.md", "- Three.\n");
    own.git(&["add", "."]);
    own.git(&["commit", "--quiet", "-m", "beside"]);
    own.serves("HEAD");

    let ended = own.ended(&["number"]);
    assert_eq!((ended.code, ended.out.as_str()), (Some(1), ""));
    assert!(
        ended
            .err
            .starts_with("`git merge-base --is-ancestor` failed"),
        "{}",
        ended.err
    );
    own.untouched();
}

#[test]
fn a_number_that_is_not_published_yet_waits() {
    let own = Repository::new();
    own.noted("a.changed.md");
    own.git(&["push", "--quiet", "--delete", "origin", "0.3.0"]);
    own.git(&["tag", "--delete", "0.3.0"]);
    own.not_due("0.3.0 is not published yet");
}
