//! A gh call that writes in the repository strangers read: its words and files pass the search first, and gh runs only
//! when it finds nothing. Every other repository's calls are not searched.

use std::{
    ffi::OsString,
    fs::{
        self,
        File,
    },
    io,
    path::Path,
    process::Stdio,
};

use co_command::shim::{
    Public,
    Shim,
    ShimError,
};
use co_core::{
    Acts,
    Build,
    Env,
    Home,
};
use co_fixtures::Program;
use tempfile::TempDir;

use crate::gh_text::App;

const PUBLIC: &str = "ada/co";
/// Another repository strangers read.
const PAGE: &str = "ada/co-page";
const LINK: &str = "https://github.com/ada/co/pull/9";

/// A folder of the repository `repo`, with a fake gh that prints its standard input, in the home of a company whose word
/// is `hidden`.
struct Folder {
    dir: TempDir,
}

impl Folder {
    fn new(repo: &str) -> Folder {
        let dir = tempfile::tempdir().expect("a folder");
        let gh = format!(
            "#!/bin/sh\ncase \"$1 $2\" in\n'alias list') printf '%s\\n' 'pc: pr comment' ;;\n'repo view') echo {repo} \
             ;;\n*) cat ;;\nesac\n"
        );
        dir.path().join("gh").stand_in(&gh).expect("the fake gh");
        let folder = Folder { dir };
        fs::create_dir(folder.dir.path().join("build")).expect("the settings' folder");
        folder.write("build/company.words", "hidden\n");
        folder.write(
            "build/approvals.toml",
            "[threads]\nrefuse = ['no_secret']\n[notes]\nrefuse = ['no_secret']\n",
        );
        folder
    }

    /// What gh reads on standard input once the shim runs `gh args` with `input` there.
    fn run(&self, args: &[&str], input: &str) -> Result<String, ShimError> {
        self.run_kept(args, None, input)
    }

    /// The same, where the shim has already read `kept`.
    fn run_kept(
        &self,
        args: &[&str],
        kept: Option<File>,
        input: &str,
    ) -> Result<String, ShimError> {
        self.run_by(true, args, kept, input)
    }

    /// The same, in a company that has an App or none.
    fn run_by(
        &self,
        app: bool,
        args: &[&str],
        kept: Option<File>,
        input: &str,
    ) -> Result<String, ShimError> {
        let real = self.dir.path().join("gh").display().to_string();
        let cwd = self.dir.path().display().to_string();
        let env = Env([(OsString::from("PATH"), OsString::from("/usr/bin:/bin"))].into());
        let public = self.public();
        let shim = Shim {
            real: &real,
            env: &env,
            cwd: &cwd,
            public: Some(&public),
            acts: &Acts::read(Path::new("no folder"), app),
        };
        let words: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let mut gh = shim.gh(&words, kept, &mut input.as_bytes(), &App)?;
        if !args.iter().any(|arg| arg.ends_with('-')) {
            gh.stdin(Stdio::null());
        }
        let done = gh.output().expect("gh ran");
        Ok(String::from_utf8(done.stdout).expect("text"))
    }

    /// What the shim tells the writer of `gh args`.
    fn told(&self, args: &[&str]) -> Vec<String> {
        let real = self.dir.path().join("gh").display().to_string();
        let cwd = self.dir.path().display().to_string();
        let public = self.public();
        let shim = Shim {
            real: &real,
            env: &Env::default(),
            cwd: &cwd,
            public: Some(&public),
            acts: &Acts::read(Path::new("no folder"), true),
        };
        let words: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        shim.advice(&words, &mut io::empty(), |_| None)
            .expect("no input")
            .lines
    }

    fn write(&self, name: &str, text: &str) {
        fs::write(self.dir.path().join(name), text).expect("a file");
    }

    /// The repositories strangers read, searched for its company.
    fn public(&self) -> Public {
        Public::new(
            [PUBLIC, PAGE]
                .map(|repo| repo.parse().expect("a repo"))
                .into(),
            Build::at(self.dir.path().join("build")),
            Home::at(self.dir.path()),
        )
    }
}

/// Every place a call takes a text from. Break: drop one kind of flag from what is searched.
#[test]
fn a_word_the_search_finds_stops_the_call_wherever_it_stands() {
    let folder = Folder::new("ada/other");
    folder.write("note.md", "a hidden word");
    folder.write("tool.txt", "a hidden tool");
    folder.write("plain.txt", "plain");
    folder.write("#tool.txt", "a hidden tool");
    folder.write("-tool.txt", "a hidden tool");
    let calls: [&[&str]; 33] = [
        &[
            "pr", "create", "-R", PUBLIC, "--title", "hidden", "--body", "x",
        ],
        &["pr", "create", "-Rada/co", "--title=hidden"],
        &["pr", "create", "-R", LINK, "-t", "x", "-b", "hidden"],
        &[
            "pr",
            "create",
            "-R",
            PUBLIC,
            "--head",
            "hidden-branch",
            "-t",
            "x",
            "-b",
            "x",
        ],
        &[
            "pr",
            "create",
            "-R",
            PUBLIC,
            "-t",
            "x",
            "--body-file",
            "note.md",
        ],
        &[
            "pr",
            "create",
            "-R",
            PUBLIC,
            "-t",
            "x",
            "--body-file=note.md",
        ],
        &["pr", "create", "-R", PUBLIC, "-t", "x", "-Fnote.md"],
        &["pr", "create", "-R", PUBLIC, "-t", "x", "-dF", "note.md"],
        &["pc", LINK, "-b", "hidden"],
        &["pr", "review", LINK, "--approve", "--body", "hidden"],
        &["pr", "merge", LINK, "--squash", "--subject", "hidden"],
        &[
            "pr",
            "merge",
            "9",
            "-R",
            "github.com/ada/co",
            "--body",
            "hidden",
        ],
        &["pr", "merge", LINK, "-R", "ada/other", "--body", "hidden"],
        &["issue", "create", "-R", PUBLIC, "-t", "x", "-b", "hidden"],
        &[
            "release",
            "create",
            "v1",
            "-R",
            PUBLIC,
            "--notes-file",
            "note.md",
        ],
        &["release", "create", "v1", "tool.txt", "-R", PUBLIC],
        &[
            "release",
            "upload",
            "v1",
            "plain.txt",
            "tool.txt",
            "-R",
            PUBLIC,
        ],
        &["release", "upload", "v1", "tool.txt#A tool", "-R", PUBLIC],
        &["release", "upload", "v1", "plain.txt#hidden", "-R", PUBLIC],
        &["release", "upload", "v1", "t*.txt", "-R", PUBLIC],
        &["release", "upload", "v1", "./[s-u]?ol\\.txt", "-R", PUBLIC],
        &["release", "upload", "v1", "#tool.txt", "-R", PUBLIC],
        &["release", "upload", "v1", "-R", PUBLIC, "--", "-tool.txt"],
        &["release", "create", "hidden", "-R", PUBLIC],
        &[
            "pr",
            "merge",
            "9",
            "-R",
            PUBLIC,
            "--body",
            "hidden",
            "--subject",
            "-R",
            "--squash",
        ],
        &[
            "pr", "comment", "9", "-R", PUBLIC, "--body", "hidden", "--body", "-R", "x",
        ],
        &["pr", "merge", "9", "-dR", PUBLIC, "--body", "hidden"],
        &["pr", "merge", "9", "-dRada/co", "--body", "hidden"],
        &["pr", "merge", "9", "-dR=ada/co", "--body", "hidden"],
        &["api", "repos/ada/co/issues", "-f", "title=hidden"],
        &["api", "repos/ada/co/issues", "-F", "body=@note.md"],
        &["api", "repos/ada/co/issues", "--input", "note.md"],
        &[
            "api",
            "-XPOST",
            "repos/ada/co/git/refs",
            "-fref=refs/heads/hidden",
        ],
    ];
    for args in calls {
        match folder.run(args, "") {
            Err(ShimError::Public { said }) => {
                assert!(said.contains(": hidden"), "{args:?}: {said}")
            }
            other => panic!("{args:?}: {other:?}"),
        }
    }
}

/// GitHub reads the escapes of a JSON body, so the search does; a body it can't read stops the call, and a text that is no
/// JSON goes to the routes that take one. Breaks: search the bytes alone; let a body that does not read pass; or refuse
/// each text that is no JSON.
#[test]
fn a_json_body_is_searched_as_github_reads_it() {
    let folder = Folder::new("ada/co");
    let issue = ["api", "repos/ada/co/issues", "--input", "-"];
    for body in [
        r#"{"title": "\u0068idden"}"#,
        r#"{"labels": [{"\u0068idden": 1}]}"#,
        r#"{"title": "x", "title": "\u0068idden"}"#,
    ] {
        let found = folder.run(&issue, body);
        assert!(
            matches!(found, Err(ShimError::Public { .. })),
            "{body}: {found:?}"
        );
    }
    let graphql = ["api", "graphql", "--input", "-"];
    for (args, body) in [(issue, r#"{"title": "x",}"#), (graphql, "query { viewer }")] {
        let refused = folder.run(&args, body);
        assert!(
            matches!(refused, Err(ShimError::Body(_))),
            "{body}: {refused:?}"
        );
    }
    for body in [
        r#"{"title": "x", "ids": [1, 2.5, null, true]}"#,
        "a plain text",
    ] {
        let goes = folder.run(&issue, body);
        assert!(goes.is_ok(), "{body}: {goes:?}");
    }
}

/// A read by GraphQL shows its words to nobody, whatever its variables name. Breaks: search each GraphQL call; or look for
/// the word that writes in the arguments alone, in a body before its escapes are read, or not in a file.
#[test]
fn a_graphql_call_is_searched_only_where_it_may_write() {
    let folder = Folder::new("ada/co");
    folder.write("read", "query($o: String!) { user(login: $o) { id } }");
    folder.write("write", "mutation { hidden }");
    let input = ["api", "graphql", "--input", "-"];
    let read = "query=query($o: String!) { user(login: $o) { id } }";
    let reads: [(&[&str], &str); 5] = [
        (&["api", "graphql", "-f", read, "-F", "o=hidden"], ""),
        (
            &["api", "graphql", "-F", "query=@read", "-f", "o=hidden"],
            "",
        ),
        (
            &[
                "api",
                "graphql",
                "-f",
                "query={ user(login: \"hidden\") { id } }",
            ],
            "",
        ),
        (
            &[
                "api",
                "https://api.github.com/graphql",
                "-f",
                read,
                "-fo=hidden",
            ],
            "",
        ),
        (
            &input,
            r#"{"query": "query { viewer { id } }", "variables": {"o": "hidden"}}"#,
        ),
    ];
    for (args, body) in reads {
        let goes = folder.run(args, body);
        assert_eq!(goes.ok().as_deref(), Some(body), "{args:?}");
    }
    let writes: [(&[&str], &str); 5] = [
        (
            &[
                "api",
                "graphql",
                "-f",
                "query=mutation($o: ID!) { x }",
                "-F",
                "o=hidden",
            ],
            "",
        ),
        (
            &[
                "api",
                "graphql",
                "-f",
                "query=#\n{ a }\nmutation B { hidden }",
            ],
            "",
        ),
        (&["api", "graphql", "-F", "query=@write"], ""),
        (
            &input,
            r#"{"query": "mutation { x }", "variables": {"o": "hidden"}}"#,
        ),
        (
            &input,
            r#"{"query": "\u006dutation { x }", "variables": {"o": "hidden"}}"#,
        ),
    ];
    for (args, body) in writes {
        let refused = folder.run(args, body);
        assert!(
            matches!(refused, Err(ShimError::Public { .. })),
            "{args:?} {body}: {refused:?}"
        );
    }
}

/// Break: leave the folder's repository unread for a merge, or for a call that names none.
#[test]
fn a_call_that_names_no_repository_is_the_folders() {
    let folder = Folder::new("Ada/Co");
    let calls: [&[&str]; 4] = [
        &["pr", "comment", "9", "-b", "hidden"],
        &["pr", "merge", "9", "--subject", "hidden"],
        &[
            "pr",
            "merge",
            "9",
            "--body",
            "hidden",
            "--subject",
            "-R",
            "--squash",
        ],
        &["api", "graphql", "-f", "query=mutation { hidden }"],
    ];
    for args in calls {
        assert!(
            matches!(folder.run(args, ""), Err(ShimError::Public { .. })),
            "{args:?}"
        );
    }
}

/// The owner's login opens the repository strangers read under any name gh takes for it. Break: search only what is
/// read as its link.
#[test]
fn an_address_nobody_reads_is_searched_on_the_owners_login() {
    let folder = Folder::new("ada/other");
    let flag = folder.run_by(
        false,
        &[
            "pr",
            "merge",
            "9",
            "-Rhttps://github.com:443/ada/co",
            "--subject",
            "hidden",
        ],
        None,
        "",
    );
    assert!(matches!(flag, Err(ShimError::Public { .. })), "{flag:?}");
    for link in [
        "http://www.github.com/ada/co/pull/9",
        "https://github.com:443/ada/co/pull/9",
        "https://x@github.com/ada/co/pull/9",
        "https://github.com/ada/%63o/pull/9",
    ] {
        let merge = folder.run_by(
            false,
            &["pr", "merge", link, "--subject", "hidden"],
            None,
            "",
        );
        assert!(
            matches!(merge, Err(ShimError::Public { .. })),
            "{link}: {merge:?}"
        );
    }
}

/// Break: take a merge's flag without a value for one that a `-R` may be the value of.
#[test]
fn a_merge_that_names_another_repository_is_not_searched() {
    let folder = Folder::new(PUBLIC);
    for flags in [
        &["--squash"][..],
        &["--rebase", "--delete-branch"],
        &["-sd"],
    ] {
        let call = [&["pr", "merge", "9"][..], flags, &["-R", "ada/hidden"]].concat();
        folder.run(&call, "").expect("gh runs");
    }
}

/// Break: search the first repository of the list alone.
#[test]
fn each_public_repository_is_searched() {
    let folder = Folder::new("ada/other");
    for repo in [PUBLIC, PAGE] {
        let link = format!("https://github.com/{repo}/pull/9");
        for args in [
            ["pr", "comment", "9", "-R", repo, "-b", "hidden"].as_slice(),
            &["pr", "comment", &link, "-b", "hidden"],
        ] {
            assert!(
                matches!(folder.run(args, ""), Err(ShimError::Public { .. })),
                "{args:?}"
            );
        }
        assert!(matches!(
            Folder::new(repo).run(&["pr", "comment", "9", "-b", "hidden"], ""),
            Err(ShimError::Public { .. })
        ));
    }
}

/// Break: search the reads or another repository's writes, whose texts are full of our own names.
#[test]
fn reads_and_other_repositories_are_not_searched() {
    let folder = Folder::new("ada/other");
    let calls: [&[&str]; 6] = [
        &["pr", "view", LINK, "--json", "hidden"],
        &["api", "repos/ada/co/pulls?hidden"],
        &["pr", "comment", "9", "-b", "hidden"],
        &["pr", "merge", "9", "--subject", "hidden"],
        &["pr", "comment", "9", "-R", "ada/co-x", "-b", "hidden"],
        &[
            "pr",
            "comment",
            "9",
            "-R",
            "ada/other",
            "-b",
            "hidden, as in https://github.com/ada/co/pull/9",
        ],
    ];
    for args in calls {
        folder.run(args, "").expect("gh runs");
    }
}

/// Break: leave a program's name out of the line, search it, or tell of a file in another repository.
#[test]
fn a_release_s_file_that_is_no_text_is_told_and_sent() {
    let folder = Folder::new("ada/other");
    folder.write("tool", "a hidden\0program");
    let told = |repo: &str| folder.told(&["release", "upload", "v1", "tool", "-R", repo]);
    assert_eq!(
        told(PUBLIC),
        ["strangers read ada/co, and what is no text is not searched: tool"]
    );
    assert_eq!(told("ada/other"), [] as [String; 0]);
    assert_eq!(
        folder.told(&["release", "upload", "v1", "t*", "/dev/null", "-R", PUBLIC]),
        ["strangers read ada/co, and what is no text is not searched: tool, null"]
    );
    folder
        .run(&["release", "upload", "v1", "tool", "-R", PUBLIC], "")
        .expect("gh runs");
    folder.write("hidden", "a\0program");
    let named = folder.run(&["release", "upload", "v1", "hidden", "-R", PUBLIC], "");
    assert!(matches!(named, Err(ShimError::Public { .. })), "{named:?}");
}

/// Break: put a file's name among the words, and a path through a company folder is refused.
#[test]
fn a_files_text_is_searched_and_its_name_is_not() {
    let folder = Folder::new(PUBLIC);
    folder.write("hidden.md", "plain");
    folder
        .run(&["pr", "comment", "9", "--body-file", "hidden.md"], "")
        .expect("gh runs");
    folder
        .run(&["api", "repos/ada/co/issues", "-F", "body=@hidden.md"], "")
        .expect("gh runs");
    let field = folder.run(
        &["api", "repos/ada/co/issues", "-F", "hidden=@hidden.md"],
        "",
    );
    assert!(matches!(field, Err(ShimError::Public { .. })), "{field:?}");
}

/// Break: read standard input for the search and give gh the rest of it.
#[test]
fn gh_reads_the_standard_input_the_search_read() {
    let folder = Folder::new(PUBLIC);
    let calls: [&[&str]; 3] = [
        &["pr", "comment", "9", "--body-file", "-"],
        &["api", "repos/ada/co/issues", "--input", "-"],
        &["api", "repos/ada/co/issues", "-F", "body=@-"],
    ];
    for args in calls {
        assert_eq!(
            folder.run(args, "a plain text").expect("gh runs"),
            "a plain text",
            "{args:?}"
        );
        assert!(
            matches!(folder.run(args, "hidden"), Err(ShimError::Public { .. })),
            "{args:?}"
        );
    }
    folder.write("kept", "a kept text");
    let kept = || File::open(folder.dir.path().join("kept")).expect("the kept input");
    let args = ["pr", "comment", "9", "--body-file", "-"];
    assert_eq!(
        folder.run_kept(&args, Some(kept()), "").expect("gh runs"),
        "a kept text"
    );
    folder.write("kept", "a hidden text");
    let found = folder.run_kept(&args, Some(kept()), "");
    assert!(matches!(found, Err(ShimError::Public { .. })), "{found:?}");
}

/// Break: run gh where the search does not run, or where a file or an extension cannot be searched.
#[test]
fn what_cannot_be_searched_is_not_sent() {
    let folder = Folder::new(PUBLIC);
    for file in ["absent.md", "/dev/null", "."] {
        let sent = folder.run(&["pr", "comment", "9", "-F", file], "");
        assert!(
            matches!(&sent, Err(ShimError::Unsearched(name)) if name == file),
            "{sent:?}"
        );
    }
    let sent = folder.run(&["some-extension", "x"], "");
    assert!(
        matches!(&sent, Err(ShimError::Extension(name)) if name == "some-extension"),
        "{sent:?}"
    );
    fs::remove_file(folder.dir.path().join("build/company.words"))
        .expect("the words gone");
    let sent = folder.run(&["pr", "comment", "9", "-b", "plain"], "");
    assert!(matches!(&sent, Err(ShimError::Search(_))), "{sent:?}");
}
