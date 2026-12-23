//! What the gh shim reads of a final argv and environment: `build/tests/test_shim.py`'s `Judge`, at the answer this
//! crate gives.

use std::ffi::OsString;
use std::path::PathBuf;

use tempfile::TempDir;

use co_command::shim::{Expanded, GhAlias, GhCall, Shim, ShimEnv};
use co_core::Env;
use co_fixtures::Program;

const REPO: &str = "ada/company";

fn words(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_owned()).collect()
}

/// An environment built from text.
trait Pairs {
    /// An environment of `pairs` alone.
    fn of(pairs: &[(&str, &str)]) -> Self;
}

impl Pairs for Env {
    fn of(pairs: &[(&str, &str)]) -> Env {
        Env(pairs
            .iter()
            .map(|(name, value)| (OsString::from(name), OsString::from(value)))
            .collect())
    }
}

/// A folder with a fake gh whose aliases are `mm: pr merge`, `m: mm`, a shell alias `sh`, `v: pr view` and `self: self`.
struct Judge {
    dir: TempDir,
    gh: PathBuf,
}

impl Judge {
    fn new() -> Judge {
        let dir = tempfile::tempdir().expect("a folder");
        let gh = dir.path().join("gh");
        let aliases = r"mm: pr merge\nm: mm\nsh: '!gh pr merge 9'\nv: pr view\nself: self\n";
        gh.script(&format!(
            "#!/bin/sh\n[ \"$1 $2\" = 'alias list' ] && printf \"{aliases}\"\n"
        ))
        .expect("the fake gh");
        Judge { dir, gh }
    }

    fn cwd(&self) -> String {
        self.dir.path().display().to_string()
    }
}

/// Judge.test_gh_aliases_are_expanded_and_extensions_refused: gh's alias words, as Python's `_expand` fills them
#[test]
fn gh_alias_arguments_fill_as_python_fills_them() {
    let alias = |text: &[&str], args: &[&str]| GhAlias(words(text)).expand(&words(args));
    assert_eq!(
        alias(&["pr", "merge"], &["9", "--rebase"]).expect("expanded"),
        words(&["pr", "merge", "9", "--rebase"])
    );
    assert_eq!(
        alias(&["pr", "$2", "$1"], &["9", "view", "-w"]).expect("expanded"),
        words(&["pr", "view", "9", "-w"])
    );
    assert_eq!(
        alias(&["x$3"], &["a"]).expect("expanded"),
        words(&["x$3", "a"]),
        "a number past the arguments stays"
    );
    assert_eq!(
        alias(&["$\u{663}"], &["a", "b", "c"]).expect("expanded"),
        words(&["c", "a", "b"]),
        "Arabic-Indic 3"
    );
    assert_eq!(
        alias(&["$0"], &["a", "b"]).expect("expanded"),
        words(&["b", "a", "b"]),
        "Python's args[-1]"
    );
    assert!(alias(&["$0"], &[]).is_err(), "Python's IndexError");
}

/// Judge.test_reads_are_a_list_and_everything_else_writes
#[test]
fn reads_are_a_list_and_everything_else_writes() {
    let reads: [&[&str]; 18] = [
        &["pr", "view", "9"],
        &["pr", "-R", "o/r", "list"],
        &["-R", "o/r", "pr", "list"],
        &["pr", "--repo=o/r", "view", "9"],
        &["pr", "--help"],
        &["pr", "--help", "view"],
        &["api", "--method", "GET", "repos/o/r"],
        &["api", "--paginate", "repos/o/r"],
        &["status", "--org", "o"],
        &["issue", "status"],
        &["run", "watch", "1"],
        &["api", "repos/o/r"],
        &["api", "-X", "GET", "search/issues", "-f", "q=x"],
        &["search", "code", "x"],
        &["status"],
        &["version"],
        &["ruleset", "check"],
        &["auth", "status"],
    ];
    for args in reads {
        assert!(GhCall::of(&words(args)).expect("a call").reads(), "{args:?}");
    }
    assert!(GhCall::of(&words(&["--version"])).expect("a call").reads());
    let writes: [&[&str]; 18] = [
        &["pr", "create"],
        &["pr", "edit", "9"],
        &["pr", "close", "9"],
        &["issue", "create"],
        &["label", "create", "x"],
        &["workflow", "run", "x"],
        &["run", "rerun", "1"],
        &["secret", "set", "X"],
        &["repo", "edit"],
        &["release", "upload", "v1", "f"],
        &["api", "repos/o/r/issues", "-f", "title=x"],
        &["api", "graphql", "-f", "query=x"],
        &["api", "-t", "-R", "-X", "PUT", "repos/o/r"],
        &["browse"],
        &["pr"],
        &["search", "zz"],
        &["cache", "delete", "x"],
        &["variable", "set", "X"],
    ];
    for args in writes {
        assert!(!GhCall::of(&words(args)).expect("a call").reads(), "{args:?}");
    }
}

/// Judge.test_the_repo_comes_from_the_command_or_the_folder: the repository a write names
#[test]
fn the_repo_comes_from_the_command_or_none() {
    let repo = |args: &[&str], env: &Env| GhCall::of(&words(args)).expect("a call").repo(env);
    let none = Env::default();
    assert_eq!(
        repo(&["issue", "create", "-R", "Ada/Company", "-t", "x"], &none).as_deref(),
        Some(REPO)
    );
    let link = format!("https://github.com/{REPO}/issues/3");
    assert_eq!(
        repo(&["issue", "comment", &link, "-b", "x"], &none).as_deref(),
        Some(REPO)
    );
    assert_eq!(
        repo(&["issue", "create", "-t", "x"], &none),
        None,
        "gh takes it from the folder"
    );
    let gh_repo = Env::of(&[("GH_REPO", "Ada/Company")]);
    assert_eq!(repo(&["issue", "create", "-t", "x"], &gh_repo).as_deref(), Some(REPO));
    let route = format!("repos/{REPO}/issues");
    assert_eq!(repo(&["api", &route, "-f", "title=x"], &none).as_deref(), Some(REPO));
    let full = format!("https://api.github.com/{route}");
    assert_eq!(repo(&["api", &full, "-f", "title=x"], &none).as_deref(), Some(REPO));
    assert_eq!(
        repo(&["api", "user/repos", "-f", "name=x"], &none).as_deref(),
        Some("user/repos")
    );
    assert_eq!(repo(&["api", "graphql", "-f", "query=x"], &none), None);
    assert_eq!(
        repo(&["api", "-t", "-R", "-X", "PUT", &route], &none).as_deref(),
        Some(REPO),
        "gh api has no -R: here it is the template"
    );
}

/// Judge.test_a_members_gh_write_runs_with_the_apps_token_for_that_repo: the environment the real gh gets
#[test]
fn a_members_gh_write_runs_with_the_apps_token_alone() {
    let given = Env::of(&[
        ("GH_TOKEN", "mine"),
        ("GITHUB_TOKEN", "mine"),
        ("PAGER", "env"),
        ("GH_FORCE_TTY", "1"),
        ("BROWSER", "x"),
        ("GH_BROWSER", "x"),
        ("EDITOR", "x"),
        ("VISUAL", "x"),
        ("GH_EDITOR", "x"),
        ("GIT_EDITOR", "x"),
        ("GH_HOST", "evil.example"),
        ("HOME", "/h"),
    ]);
    let token = format!("app-token-for-{REPO}");
    let expected = Env::of(&[
        ("GH_TOKEN", &token),
        ("GH_PAGER", "cat"),
        ("GH_EDITOR", "false"),
        ("GH_BROWSER", "false"),
        ("GH_PROMPT_DISABLED", "1"),
        ("HOME", "/h"),
        ("CO_GH_SHIM_NESTED", "1"),
    ]);
    assert_eq!(given.clone().for_gh(Some(&token)), expected);
    let mut owner = expected;
    owner.0.remove(&OsString::from("GH_TOKEN"));
    assert_eq!(given.for_gh(None), owner, "the owner's login: no token at all");
}

/// Judge.test_gh_aliases_are_expanded_and_extensions_refused: a gh command, alias or extension as gh expands it
#[test]
fn gh_expands_its_own_commands_aliases_and_extensions() {
    let judge = Judge::new();
    let none = Env::default();
    let (gh, cwd) = (judge.gh.display().to_string(), judge.cwd());
    let shim = Shim {
        real: &gh,
        env: &none,
        cwd: &cwd,
        public: None,
    };
    let expand = |args: &[&str]| shim.expand_gh(&words(args)).expect("expanded");
    assert_eq!(expand(&["pr", "view"]), Expanded::Args(words(&["pr", "view"])));
    assert_eq!(expand(&["--help"]), Expanded::Args(words(&["--help"])));
    assert_eq!(expand(&["mm", "9"]), Expanded::Args(words(&["pr", "merge", "9"])));
    assert_eq!(expand(&["m", "9"]), Expanded::Args(words(&["pr", "merge", "9"])));
    assert_eq!(expand(&["self"]), Expanded::Extension("self".to_owned()));
    assert_eq!(expand(&["sh"]), Expanded::Shell);
    assert_eq!(
        expand(&["copilot-x", "run"]),
        Expanded::Extension("copilot-x".to_owned())
    );
}
