//! What the gh shim tells the writer of a PR, an issue or a release: a number that is no link, an `@name` that is
//! nobody on the repository. It changes nothing gh reads.

use std::{
    ffi::OsString,
    fs::{
        self,
        File,
    },
    io::{
        self,
        Read,
        Seek,
    },
    os::fd::AsRawFd,
    path::Path,
    process::Command,
    thread,
};

use co_command::{
    ghapp::{
        Age,
        AppError,
        Mint,
        Scope,
    },
    reads::Shown,
    shim::{
        Advice,
        GhCall,
        Place,
        Prose,
        Shim,
        Source,
        Written,
    },
};
use co_core::{
    Acts,
    Env,
};
use co_fixtures::Program;
use tempfile::TempDir;

/// The App as a double, which gives every repository a token.
pub(crate) struct App;

impl Mint for App {
    fn token(&self, repo: &str, _: Scope) -> Result<String, AppError> {
        Ok(format!("app-token-for-{repo}"))
    }

    fn reading(&self, account: &str, _: Age) -> Result<String, AppError> {
        Ok(format!("reads-{account}"))
    }

    fn forget(&self, _: &str, _: &str) -> Result<(), AppError> {
        Ok(())
    }
}

/// A folder with a fake gh, whose folder's repository is `o/here`. It has the alias `pc: pr comment`, `bo` works on
/// every repository, `down` is asked while GitHub fails, no other login works on any, and a write prints its standard
/// input. Each question on a login is kept in `asked`.
struct Folder {
    dir: TempDir,
}

impl Folder {
    const GH: &str = r#"#!/bin/sh
case "$*" in
'alias list') echo 'pc: pr comment' ;;
'repo view '*) echo o/here ;;
'api --silent '*) echo "$3" >> asked
  case "$3" in
  */bo) ;;
  */down) echo 'gh: Server Error (HTTP 502)' >&2; exit 1 ;;
  *) echo 'gh: Not Found (HTTP 404)' >&2; exit 1 ;;
  esac ;;
*) cat ;;
esac
"#;

    fn new() -> Folder {
        let dir = tempfile::tempdir().expect("a folder");
        let gh = dir.path().join("gh");
        gh.stand_in(Folder::GH).expect("the fake gh");
        Folder { dir }
    }

    /// What `then` makes of the shim in this folder.
    fn shim<T>(&self, then: impl FnOnce(Shim<'_>) -> T) -> T {
        let real = self.dir.path().join("gh").display().to_string();
        let cwd = self.dir.path().display().to_string();
        let env = Env([(OsString::from("PATH"), OsString::from("/usr/bin:/bin"))].into());
        then(Shim {
            real: &real,
            env: &env,
            cwd: &cwd,
            public: None,
            acts: &Acts::read(Path::new("no folder"), true),
        })
    }

    /// What the shim says of `gh args` with `input` on standard input.
    fn advice(&self, args: &[&str], input: &str) -> Advice {
        self.shim(|shim| shim.advice(&args.owned(), &mut input.as_bytes(), |_| None))
            .expect("the input kept")
    }

    /// The logins the shim asked GitHub about, as the route it asked.
    fn asked(&self) -> Vec<String> {
        let asked = fs::read_to_string(self.dir.path().join("asked")).unwrap_or_default();
        asked.lines().map(str::to_owned).collect()
    }
}

/// A command's words as the shim takes them.
trait Words {
    fn owned(&self) -> Vec<String>;
}

impl Words for [&str] {
    fn owned(&self) -> Vec<String> {
        self.iter().map(|word| (*word).to_owned()).collect()
    }
}

/// Every gh command that writes a text, by each way its flags give it. Break: drop a row of the table, a flag of a
/// row, or the reading of `-bx`.
#[test]
fn a_call_s_text_is_read_from_the_flags_its_command_takes() {
    let argument = |place, text: &str| Some((place, Source::Argument(text.to_owned())));
    let file = |place, name: &str| Some((place, Source::File(name.to_owned())));
    for (args, expected) in [
        (
            &["pr", "create", "--title", "t", "--body", "x"][..],
            argument(Place::PullRequest, "x"),
        ),
        (
            &["pr", "new", "--body=x=y"][..],
            argument(Place::PullRequest, "x=y"),
        ),
        (
            &["pr", "edit", "9", "--body-file", "b.md"][..],
            file(Place::PullRequest, "b.md"),
        ),
        (
            &["pr", "comment", "9", "-b", "x"][..],
            argument(Place::Comment, "x"),
        ),
        (
            &["-R", "o/r", "pr", "comment", "9", "-bx"][..],
            argument(Place::Comment, "x"),
        ),
        (
            &["pr", "comment", "9", "-b=x"][..],
            argument(Place::Comment, "x"),
        ),
        (
            &["pr", "comment", "9", "-F", "-"][..],
            Some((Place::Comment, Source::Input)),
        ),
        (
            &["pr", "review", "9", "-c", "--body-file=b.md"][..],
            file(Place::Review, "b.md"),
        ),
        (
            &["pr", "close", "9", "-c", "x"][..],
            argument(Place::Comment, "x"),
        ),
        (
            &["pr", "reopen", "9", "--comment", "x"][..],
            argument(Place::Comment, "x"),
        ),
        (
            &["issue", "create", "-Fb.md"][..],
            file(Place::Issue, "b.md"),
        ),
        (
            &["issue", "edit", "9", "--body", "x"][..],
            argument(Place::Issue, "x"),
        ),
        (
            &["issue", "comment", "9", "--body", "x"][..],
            argument(Place::Comment, "x"),
        ),
        (
            &["issue", "close", "9", "--comment=x"][..],
            argument(Place::Comment, "x"),
        ),
        (
            &["release", "create", "v1", "--notes", "x"][..],
            argument(Place::Release, "x"),
        ),
        (
            &["release", "edit", "v1", "--notes-file", "n.md"][..],
            file(Place::Release, "n.md"),
        ),
        (
            &["pr", "comment", "9", "--body", "x", "--body", "y"][..],
            argument(Place::Comment, "y"),
        ),
        (&["pr", "comment", "9"][..], None),
        (&["pr", "comment", "9", "--body"][..], None),
        (
            &["pr", "create", "--base", "main", "--body-files", "x"][..],
            None,
        ),
        (&["pr", "merge", "9", "--body", "x"][..], None),
        (&["pr", "view", "9", "-c"][..], None),
        (&["repo", "edit", "--description", "x"][..], None),
        (&["pr"][..], None),
    ] {
        let expected = expected.map(|(place, source)| Written { place, source });
        assert_eq!(
            GhCall::of(&args.owned()).expect("a call").written(),
            expected,
            "{args:?}"
        );
    }
}

/// Break: let a name, a path or a digit run into the number, or drop the code spans' or the links' removal.
#[test]
fn a_number_stands_bare_only_outside_code_links_and_other_words() {
    for (text, bare) in [
        (
            "Replaced by #552, after PR 87 and PRs 9 and 10.",
            &["#552", "PR 87", "PRs 9"][..],
        ),
        ("#1 #2 (#3)\n#1", &["#1", "#2", "#3"]),
        ("PR #40: see\nPR 41", &["PR #40", "PR 41"]),
        (
            "`#1`, ``a ` #2``\n```sh\ngh pr view #3 `x`\n```\n#4",
            &["#4"],
        ),
        ("a ` alone, #5", &["#5"]),
        (
            "https://github.com/o/r/pull/6#issuecomment-7 [#8](https://github.com/o/r/pull/8) <!-- #9 -->",
            &[],
        ),
        ("o/r#10, C#11, &#39; /#12 x-#13 #14a APR 15 # 16 PR16", &[]),
        ("[a list] (#17)", &["#17"]),
    ] {
        assert_eq!(Prose::from(text).numbers(), bare, "{text}");
    }
}

/// Break: let `@` stand after a word, or a `/` after the name.
#[test]
fn a_login_is_a_name_after_an_at_that_no_word_runs_into() {
    for (text, logins) in [
        ("@bo: ask @a-b, (@c1)\n@bo", &["bo", "a-b", "c1"][..]),
        ("@bo @down.", &["bo", "down"]),
        (
            "a@b.c, @types/node, x/@y, actions/checkout@v5, @@z, @-a, @b_c, `@human`",
            &[],
        ),
        ("npm i @scope/name https://x.com/@me", &[]),
    ] {
        assert_eq!(Prose::from(text).logins(), logins, "{text}");
    }
}

/// A comment, an issue, a review and a release name each number by its link; a PR's own body may leave it bare.
/// Break: warn on a PR body too, or on none.
#[test]
fn a_bare_number_is_named_everywhere_but_in_a_pr_body() {
    let folder = Folder::new();
    for (args, place) in [
        (
            ["pr", "comment", "9", "--body", "after #5 and PR 6"],
            "comment",
        ),
        (
            ["pr", "review", "9", "--body", "after #5 and PR 6"],
            "review",
        ),
        (
            ["issue", "edit", "9", "--body", "after #5 and PR 6"],
            "issue",
        ),
        (
            ["release", "create", "v1", "--notes", "after #5 and PR 6"],
            "release notes",
        ),
        (
            ["pc", "9", "--body", "after #5 and PR 6", "--edit-last"],
            "comment",
        ),
    ] {
        let line = format!(
            "write each number in the {place} as its full link, https://github.com/<owner>/<repo>/pull/<n>: #5, PR 6"
        );
        assert_eq!(folder.advice(&args, "").lines, [line], "{args:?}");
    }
    let body = folder.advice(&["pr", "create", "--body", "after #5 and PR 6"], "");
    assert_eq!(body.lines, Vec::<String>::new());
    assert_eq!(
        folder.asked(),
        Vec::<String>::new(),
        "a text that names nobody asks GitHub nothing"
    );
}

/// GitHub answers for the repository the call names, else the folder's, a PR's body included; a login it does not
/// answer about is named as that. Break: ask about the folder's repository always, read any failure as a stranger, or say
/// nothing of it.
#[test]
fn a_login_that_is_nobody_on_the_repository_is_named() {
    let folder = Folder::new();
    let line = |repo: &str, place: &str| {
        format!(
            "nobody on {repo} has the login the {place} names, and GitHub notifies whoever owns it; put a role, a \
             placeholder or a package in backticks: @reviewer, @human"
        )
    };
    let text = "@bo, @reviewer and @down: @human";
    let named =
        folder.advice(&["pr", "comment", "9", "-R", "O/There", "--body", text], "");
    let untold = |repo: &str, place: &str| {
        format!(
            "whether somebody on {repo} has the login the {place} names was not looked up: @down"
        )
    };
    assert_eq!(
        named.lines,
        [line("o/there", "comment"), untold("o/there", "comment")]
    );
    let asked = ["bo", "reviewer", "down", "human"]
        .map(|login| format!("repos/o/there/assignees/{login}"));
    assert_eq!(folder.asked(), asked);
    let here = folder.advice(&["pr", "create", "--body", text], "");
    assert_eq!(
        here.lines,
        [line("o/here", "PR body"), untold("o/here", "PR body")]
    );
    assert_eq!(
        folder
            .advice(&["pr", "comment", "9", "--body", "@bo @down"], "")
            .lines,
        [untold("o/here", "comment")]
    );
}

/// Break: ask the shim's own gh first, or take the daemon's words for a stranger's where it gives none.
#[test]
fn the_daemon_tells_of_a_login_before_the_shims_own_gh() {
    let folder = Folder::new();
    let args = ["pr", "comment", "9", "--body", "@bo @eve"]
        .as_slice()
        .owned();
    let daemon = |args: &[String]| {
        let [api, silent, route] = args else {
            panic!("{args:?}");
        };
        assert_eq!((api.as_str(), silent.as_str()), ("api", "--silent"));
        let gone = route.ends_with("/eve");
        Some(Shown {
            out: String::new(),
            err: if gone { "gh: Not Found (HTTP 404)" } else { "" }.to_owned(),
            code: u8::from(gone),
        })
    };
    let said = folder.shim(|shim| shim.advice(&args, &mut io::empty(), daemon));
    let lines = said.expect("the input kept").lines;
    assert!(
        lines.len() == 1 && lines[0].ends_with("in backticks: @eve"),
        "{lines:?}"
    );
    assert_eq!(folder.asked(), Vec::<String>::new());
}

/// The shim reads a body file and leaves it, and says nothing of one it cannot read. Break: fail on a missing file.
#[test]
fn a_body_file_is_read_in_the_call_s_folder() {
    let folder = Folder::new();
    fs::write(folder.dir.path().join("b.md"), b"after #5 \xff").expect("a body");
    let said = folder.advice(&["pr", "comment", "9", "--body-file", "b.md"], "");
    assert_eq!(said.lines.len(), 1);
    assert!(said.input.is_none(), "gh reads the file itself");
    let missing = folder.advice(&["pr", "comment", "9", "--body-file", "none.md"], "");
    assert_eq!(missing.lines, Vec::<String>::new());
}

/// A pipe can be read once, and gh is to read it. Break: read a file of any kind.
#[test]
fn a_body_that_comes_through_a_pipe_is_left_to_gh() {
    let folder = Folder::new();
    let pipe = folder.dir.path().join("pipe");
    let made = Command::new("mkfifo")
        .arg(&pipe)
        .status()
        .expect("mkfifo ran");
    assert!(made.success());
    let writer = thread::spawn({
        let pipe = pipe.clone();
        move || fs::write(pipe, "after #5")
    });
    let said = folder.advice(&["pr", "comment", "9", "--body-file", "pipe"], "");
    assert_eq!(said.lines, Vec::<String>::new());
    assert_eq!(fs::read(&pipe).expect("the pipe"), b"after #5");
    writer
        .join()
        .expect("the writer")
        .expect("the pipe written");
}

/// gh reads an open file named in `/dev/fd` from its start. macOS shares the descriptor's place with whoever opens that
/// name, so the shim leaves the file alone; Linux opens the file anew, and the shim reads it. Break, on macOS: read a
/// file in `/dev`.
#[test]
fn a_body_file_named_as_a_descriptor_is_whole_for_gh() {
    let folder = Folder::new();
    // macOS resolves `/dev/fd/<n>` to the file's own name in `/dev/fd`, so a file named as its descriptor is found
    // there.
    let body = folder.dir.path().join("body");
    fs::write(&body, "after #5").expect("a file");
    let mut heredoc = File::open(&body).expect("the file");
    let descriptor = heredoc.as_raw_fd().to_string();
    fs::rename(&body, folder.dir.path().join(&descriptor)).expect("its name");
    let name = format!("/dev/fd/{descriptor}");
    let said = folder.advice(&["pr", "comment", "9", "--body-file", &name], "");
    assert_eq!(
        said.lines.is_empty(),
        cfg!(target_os = "macos"),
        "{:?}",
        said.lines
    );
    assert_eq!(heredoc.stream_position().expect("where gh reads on"), 0);
}

/// gh reads every byte the shim read of standard input. Break: leave the kept file at its end, or keep the text
/// instead of the bytes.
#[test]
fn gh_reads_the_standard_input_the_shim_read() {
    let folder = Folder::new();
    let args = ["pr", "comment", "9", "--body-file", "-"].owned();
    let given = b"after #5 \xff\n";
    let out = folder.shim(|shim| {
        let Advice { lines, input, .. } = shim
            .advice(&args, &mut given.as_slice(), |_| None)
            .expect("the input kept");
        assert_eq!(lines.len(), 1);
        shim.gh(&args, input, &mut io::empty(), &App)
            .expect("gh")
            .output()
            .expect("gh ran")
    });
    assert_eq!(out.stdout, given);
}

/// Standard input that fails halfway.
struct Cut;

impl Read for Cut {
    fn read(&mut self, _: &mut [u8]) -> io::Result<usize> {
        Err(io::Error::other("cut"))
    }
}

/// A call whose text is elsewhere leaves standard input to gh; one that takes it from there fails with it, as gh would
/// write a cut text. Break: read standard input for every call, or run gh on what was read.
#[test]
fn standard_input_is_read_only_for_a_text_that_comes_from_it() {
    let folder = Folder::new();
    let advice = |args: &[&str]| {
        folder.shim(|shim| shim.advice(&args.owned(), &mut Cut, |_| None))
    };
    for args in [
        &["pr", "comment", "9", "--body", "x"][..],
        &["pr", "view", "9"][..],
        &["api", "repos/o/r/issues", "--input", "-"][..],
    ] {
        assert!(
            advice(args).expect("nothing read").input.is_none(),
            "{args:?}"
        );
    }
    assert!(advice(&["pr", "comment", "9", "--body-file", "-"]).is_err());
}
