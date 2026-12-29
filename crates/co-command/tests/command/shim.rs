//! What the gh shim reads of a final argv and environment: `build/tests/test_shim.py`'s `Judge`, at the answer this
//! crate gives.

use std::{
    ffi::OsString,
    fs,
    io::{
        self,
        Read as _,
    },
    path::{
        Path,
        PathBuf,
    },
};

use tempfile::TempDir;

use co_command::shim::{
    Approving,
    Expanded,
    GhAlias,
    GhCall,
    OpeningKind,
    Shim,
    ShimEnv,
    ShimError,
};
use co_core::{
    Acts,
    Env,
};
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

/// A folder with a fake gh whose aliases are `mm: pr merge`, `m: mm`, a shell alias `sh`, `v: pr view`, `self: self`,
/// `first: pr $1`, and `pr view` as `pr zz`, `pr lock` and `repo autolink zz`.
struct Judge {
    dir: TempDir,
    gh: PathBuf,
}

impl Judge {
    fn new() -> Judge {
        let dir = tempfile::tempdir().expect("a folder");
        let gh = dir.path().join("gh");
        let aliases = r"mm: pr merge\nm: mm\nsh: '!gh pr merge 9'\nv: pr view\nself: self\npr zz: pr view\npr lock: pr view\nrepo autolink zz: pr view\nok: pr review -a\nfirst: pr \$1\nopen: pr ready\n";
        gh.stand_in(&format!(
            "#!/bin/sh\n[ -z \"$GH_CONFIG_DIR$XDG_CONFIG_HOME\" ] || exit 0\n[ \"$1 $2\" = 'alias list' ] && printf \"{aliases}\"\n"
        ))
        .expect("the fake gh");
        Judge { dir, gh }
    }

    fn cwd(&self) -> String {
        self.dir.path().display().to_string()
    }
}

/// As gh 2.87 fills an alias: in its text, before the text is split. Break: split the text first, or let a `$1` with no
/// argument stand.
#[test]
fn an_alias_fills_as_gh_fills_it() {
    let alias = |text: &str, args: &[&str]| GhAlias(text.to_owned()).expand(&words(args));
    for (text, args, expected) in [
        (
            "pr merge",
            &["9", "--rebase"][..],
            &["pr", "merge", "9", "--rebase"][..],
        ),
        ("pr $2 $1", &["9", "view", "-w"], &["pr", "view", "9", "-w"]),
        ("pr $1", &["view --web", "9"], &["pr", "view", "--web", "9"]),
        ("pr 'a b'", &["c d"], &["pr", "a b", "c d"]),
        ("pr $1 $1", &["a"], &["pr", "a", "a"]),
        ("pr view $1 # -R o/r", &["9"], &["pr", "view", "9"]),
    ] {
        assert_eq!(
            alias(text, args).expect("expanded"),
            words(expected),
            "{text}"
        );
    }
    for (text, args) in [("x $3", &["a"][..]), ("x $0", &["a"]), ("x $1", &[])] {
        assert!(
            matches!(alias(text, args), Err(ShimError::NoArgument(_))),
            "{text}"
        );
    }
}

/// Judge.test_reads_are_a_list_and_everything_else_writes
#[test]
fn reads_are_a_list_and_everything_else_writes() {
    let reads: [&[&str]; 17] = [
        &["pr", "view", "9"],
        &["pr", "-R", "o/r", "list"],
        &["-R", "o/r", "pr", "list"],
        &["pr", "--repo=o/r", "view", "9"],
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
        assert!(
            GhCall::of(&words(args)).expect("a call").reads(),
            "{args:?}"
        );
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
        assert!(
            !GhCall::of(&words(args)).expect("a call").reads(),
            "{args:?}"
        );
    }
}

/// Judge.test_the_repo_comes_from_the_command_or_the_folder: the repository a write names
#[test]
fn the_repo_comes_from_the_command_or_none() {
    let repo =
        |args: &[&str], env: &Env| GhCall::of(&words(args)).expect("a call").repo(env);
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
    assert_eq!(
        repo(&["issue", "create", "-t", "x"], &gh_repo).as_deref(),
        Some(REPO)
    );
    let route = format!("repos/{REPO}/issues");
    assert_eq!(
        repo(&["api", &route, "-f", "title=x"], &none).as_deref(),
        Some(REPO)
    );
    let full = format!("https://api.github.com/{route}");
    assert_eq!(
        repo(&["api", &full, "-f", "title=x"], &none).as_deref(),
        Some(REPO)
    );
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
        ("GH_ENTERPRISE_TOKEN", "mine"),
        ("GITHUB_ENTERPRISE_TOKEN", "mine"),
        ("GH_CONFIG_DIR", "/c"),
        ("XDG_CONFIG_HOME", "/c"),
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
    assert_eq!(
        given.for_gh(None),
        owner,
        "the owner's login: no token at all"
    );
}

/// Breaks: take a flag's value for `--draft` or `--help`; take a draft for a ready one, or a dry run for an opening; read a
/// flag that is given twice by its first value; take a value of `--undo` for none; leave out what a revert opens; or read no
/// alias.
#[test]
fn a_call_opens_a_pull_request_to_its_reviewers() {
    let judge = Judge::new();
    let env = Env::of(&[]);
    let (gh, cwd) = (judge.gh.display().to_string(), judge.cwd());
    let shim = Shim {
        real: &gh,
        env: &env,
        cwd: &cwd,
        public: None,
        acts: &Acts::read(Path::new("no folder"), true),
    };
    let kind = |line: &str| {
        let args: Vec<&str> = line.split(' ').chain(["-R", "Acme/shop"]).collect();
        let (opening, _) = shim
            .opening(&words(&args), None, &mut io::empty())
            .expect("a call");
        opening.map(|opening| {
            assert_eq!(opening.repo.as_deref(), Some("acme/shop"), "{line}");
            opening.kind
        })
    };
    for line in [
        "pr create --title x",
        "pr new -t x -b y",
        "pr create --title --draft",
        "pr create -t -d",
        "pr create -tbad -b d",
        "pr create --draft=false",
        "pr create --draft --draft=false",
    ] {
        assert_eq!(kind(line), Some(OpeningKind::Created), "{line}");
    }
    let link = "https://github.com/acme/shop/pull/9";
    for (line, named) in [
        ("pr ready".to_owned(), None),
        ("pr ready 9".to_owned(), Some("9")),
        (format!("pr ready {link}"), Some(link)),
        ("pr ready 9 --undo=0".to_owned(), Some("9")),
        ("pr ready 9 --undo --undo=false".to_owned(), Some("9")),
        ("open 9".to_owned(), Some("9")),
    ] {
        let named = named.map(str::to_owned);
        assert_eq!(kind(&line), Some(OpeningKind::Ready(named)), "{line}");
    }
    for line in [
        "pr reopen 9",
        "pr reopen -c text 9",
        "pr reopen --comment text 9",
        "pr reopen 9 -c text",
        "pr reopen 9 -c --help",
    ] {
        let reopened = OpeningKind::Reopened("9".to_owned());
        assert_eq!(kind(line), Some(reopened), "{line}");
    }
    for line in [
        "pr create --draft --title x",
        "pr create -d",
        "pr create -fd -t x",
        "pr create --draft=true",
        "pr create --draft --title --help",
        "pr create --draft --dry-run --dry-run=false",
    ] {
        assert_eq!(kind(line), Some(OpeningKind::Drafted), "{line}");
    }
    for (line, named) in [
        ("pr ready 9 --undo", Some("9")),
        ("pr ready --undo=true 9", Some("9")),
        ("pr ready --undo", None),
        ("pr ready 9 --undo=1", Some("9")),
        ("pr ready 9 --undo=t", Some("9")),
        ("pr ready 9 --undo=TRUE", Some("9")),
    ] {
        let back = OpeningKind::BackToDraft(named.map(str::to_owned));
        assert_eq!(kind(line), Some(back), "{line}");
    }
    for (line, draft) in [
        ("pr revert 9 --draft", true),
        ("pr revert -d 9", true),
        ("pr revert 9 -t x --draft=1", true),
        ("pr revert 9", false),
        ("pr revert 9 --title --draft", false),
    ] {
        let reverted = OpeningKind::Reverted { draft };
        assert_eq!(kind(line), Some(reverted), "{line}");
    }
    for line in [
        "pr create --dry-run",
        "pr create --dry-run --draft",
        "pr create -w",
        "pr create --help",
        "pr revert 9 --help",
        "pr edit 9 --title x",
        "issue create --title x",
    ] {
        assert_eq!(kind(line), None, "{line}");
    }
}

/// `gh api` opens one too, whichever way its words come, and gh still gets what stood on standard input. Breaks: read the
/// arguments of a GraphQL call alone; take a read of the pull requests for an opening, or an edit that leaves one closed; let
/// one go that opens a closed one again; or keep the input.
#[test]
fn an_api_call_opens_a_pull_request_too() {
    let judge = Judge::new();
    let env = Env::of(&[]);
    let (gh, cwd) = (judge.gh.display().to_string(), judge.cwd());
    let shim = Shim {
        real: &gh,
        env: &env,
        cwd: &cwd,
        public: None,
        acts: &Acts::read(Path::new("no folder"), true),
    };
    let opens = |args: &[&str], stdin: &str| {
        let (opening, input) = shim
            .opening(&words(args), None, &mut stdin.as_bytes())
            .expect("a call");
        let mut kept = String::new();
        if let Some(mut input) = input {
            input.read_to_string(&mut kept).expect("the kept input");
            assert_eq!(kept, stdin, "{args:?}");
        }
        opening.map(|opening| (opening.repo, opening.kind))
    };
    let api = |repo: Option<&str>| Some((repo.map(str::to_owned), OpeningKind::Api));
    let ready = "query=mutation { markPullRequestReadyForReview(input: {pullRequestId: 1}) { clientMutationId } }";
    assert_eq!(opens(&["api", "graphql", "-f", ready], ""), api(None));
    let body = r#"{"query": "mutation { mark\u0050ullRequestReadyForReview(input: {}) { clientMutationId } }"}"#;
    assert_eq!(opens(&["api", "graphql", "--input", "-"], body), api(None));
    assert_eq!(opens(&["api", "graphql?of=x", "-f", ready], ""), api(None));
    let post = ["api", "repos/Acme/shop/pulls", "-f", "title=x"];
    assert_eq!(opens(&post, ""), api(Some("acme/shop")));
    let post = [
        "api",
        "HTTPS://api.github.com/repos/acme/sho%70/%70ulls/?of=x",
        "-f",
        "title=x",
    ];
    assert_eq!(opens(&post, ""), api(Some("acme/shop")));
    let again = "query=mutation { reopenPullRequest(input: {pullRequestId: 1}) { clientMutationId } }";
    assert_eq!(opens(&["api", "graphql", "-f", again], ""), api(None));
    let revert = "query=mutation { revertPullRequest(input: {pullRequestId: 1, draft: true}) { clientMutationId } }";
    assert_eq!(opens(&["api", "graphql", "-f", revert], ""), api(None));
    let edit = ["api", "-X", "PATCH", "repos/Acme/shop/pulls/9"];
    let field = [&edit[..], &["-f", "state=open"]].concat();
    assert_eq!(opens(&field, ""), api(Some("acme/shop")));
    let body = [&edit[..], &["--input", "-"]].concat();
    let state = r#"{"title": "x", "st\u0061te": "open"}"#;
    assert_eq!(opens(&body, state), api(Some("acme/shop")));
    for edited in [r#"{"title": "state=open"}"#, r#"{"state": "closed"}"#] {
        assert_eq!(opens(&body, edited), None, "{edited}");
    }
    for other in [
        &["api", "graphql", "-f", "query={ viewer { login } }"][..],
        &[
            "api",
            "-X",
            "PATCH",
            "repos/acme/shop/pulls/9",
            "-f",
            "title=x",
        ],
        &["api", "repos/acme/shop/pulls"],
        &["api", "repos/acme/shop/pulls/9/comments", "-f", "body=x"],
    ] {
        assert_eq!(opens(other, ""), None, "{other:?}");
    }
}

/// Judge.test_gh_aliases_are_expanded_and_extensions_refused: a gh command, alias or extension as gh expands it, with
/// the settings the call runs with.
#[test]
fn gh_expands_its_own_commands_aliases_and_extensions() {
    let judge = Judge::new();
    let given = Env::of(&[("GH_CONFIG_DIR", "/c"), ("XDG_CONFIG_HOME", "/c")]);
    let (gh, cwd) = (judge.gh.display().to_string(), judge.cwd());
    let shim = Shim {
        real: &gh,
        env: &given,
        cwd: &cwd,
        public: None,
        acts: &Acts::read(Path::new("no folder"), true),
    };
    let expand = |args: &[&str]| shim.expand_gh(&words(args)).expect("expanded");
    assert_eq!(
        expand(&["pr", "view"]),
        Expanded::Args(words(&["pr", "view"]))
    );
    assert_eq!(expand(&["--help"]), Expanded::Args(words(&["--help"])));
    assert_eq!(
        expand(&["mm", "9"]),
        Expanded::Args(words(&["pr", "merge", "9"]))
    );
    assert_eq!(
        expand(&["m", "9"]),
        Expanded::Args(words(&["pr", "merge", "9"]))
    );
    for (args, expected) in [
        (&["pr", "zz", "9"][..], &["pr", "view", "9"][..]),
        (
            &["-R", "o/r", "pr", "zz", "9"],
            &["pr", "view", "-R", "o/r", "9"],
        ),
        (&["repo", "autolink", "zz"], &["pr", "view"]),
        (&["pr", "lock", "9"], &["pr", "lock", "9"]),
        (&["pr", "yy", "9"], &["pr", "yy", "9"]),
        (&["first", "view", "9"], &["pr", "view", "9"]),
    ] {
        assert_eq!(expand(args), Expanded::Args(words(expected)), "{args:?}");
    }
    assert_eq!(expand(&["self"]), Expanded::Extension("self".to_owned()));
    assert_eq!(expand(&["sh"]), Expanded::Shell);
    assert_eq!(
        expand(&["copilot-x", "run"]),
        Expanded::Extension("copilot-x".to_owned())
    );
}

/// Each form of an approval is read, with the pull request that gh would approve. Breaks: read the flags as words alone, so
/// that `-ab` or a text named `-R` hides one; take a `-R` that is a text for the repository; take a link that the word does
/// not begin with; leave out a form of `gh api`; or take a comment for an approval.
#[test]
fn a_call_that_approves_tells_which_pull_request() {
    let judge = Judge::new();
    let (gh, cwd) = (judge.gh.display().to_string(), judge.cwd());
    let acts = Acts::read(Path::new("no folder"), true);
    let env = Env::of(&[("GH_REPO", "acme/folder")]);
    fs::write(Path::new(&cwd).join("event"), "APPROVE\n").expect("a file");
    let shim = Shim {
        real: &gh,
        env: &env,
        cwd: &cwd,
        public: None,
        acts: &acts,
    };
    let approves = |args: &[&str], stdin: &str| {
        let (approving, input) = shim
            .approving(&words(args), None, &mut stdin.as_bytes())
            .expect("a call");
        if let Some(mut input) = input {
            let mut kept = String::new();
            input.read_to_string(&mut kept).expect("the kept input");
            assert_eq!(kept, stdin, "{args:?}");
        }
        approving
    };
    let of = |link: &str| Some(Approving::Of(link.parse().expect("a link")));
    let shop = of("https://github.com/acme/shop/pull/9");
    let folder = of("https://github.com/acme/folder/pull/9");
    let line = |line: &str| approves(&line.split(' ').collect::<Vec<_>>(), "");
    for given in [
        "pr review 9 --approve -R Acme/shop",
        "pr review -a 9 -RAcme/shop",
        "pr review -ab text #9 --repo=acme/shop",
        "-R acme/shop pr review 9 --approve=true",
        "pr review https://github.com/acme/shop/pull/9 -a -R acme/other",
        "pr review https://github.com/acme/shop/pull/9/files -a",
        "pr review https://github.com/Acme/shop/pull/9 -a",
        "ok 9 -R acme/shop",
        "api repos/Acme/shop/pulls/9/reviews -f event=APPROVE",
        "api repos/acme/shop/pulls/9/reviews -f body=x -F event=@event",
        "api repos/acme/shop/pulls/9/reviews/4/events -f event=approve",
        "api -X POST repos/acme/shop/pulls/9/reviews?event=APPROVE&body=x",
        "api -X POST https://api.github.com/repos/acme/shop/pulls/9/reviews?event=%41PPROVE",
    ] {
        assert_eq!(line(given), shop, "{given}");
    }
    for given in [
        "pr review 9 -a",
        "pr review 9 -a -b -Racme/shop",
        "pr review 9 -b -R -a",
    ] {
        assert_eq!(line(given), folder, "{given}");
    }
    let body = ["api", "repos/acme/shop/pulls/9/reviews", "--input", "-"];
    for text in [
        r#"{"event": "\u0041PPROVE"}"#,
        r#"{"event": "COMMENT", "event": "APPROVE"}"#,
    ] {
        assert_eq!(approves(&body, text), shop, "{text}");
    }
    let mutation = "query=mutation { addPullRequestReview(input: {pullRequestId: 1, event: APPROVE}) { clientMutationId } }";
    let by_variable = "query=mutation($e: PullRequestReviewEvent!) { submitPullRequestReview(input: {event: $e}) { clientMutationId } }";
    for given in [
        &["pr", "review", "--approve"][..],
        &[
            "pr",
            "review",
            "http://github.com/acme/other/pull/8/https://github.com/acme/shop/pull/9",
            "-a",
        ],
        &["pr", "review", "a-branch", "-a"],
        &[
            "api",
            "repositories/7/pulls/9/reviews",
            "-f",
            "event=APPROVE",
        ],
        &[
            "api",
            "repos/{owner}/{repo}/pulls/9/reviews",
            "-f",
            "event=APPROVE",
        ],
        &["api", "graphql", "-f", mutation],
        &["api", "graphql", "-f", by_variable, "-f", "e=APPROVE"],
    ] {
        assert_eq!(approves(given, ""), Some(Approving::Untold), "{given:?}");
    }
    for given in [
        "pr review 9 --comment --body --approve",
        "pr review 9 -cb -a",
        "pr review 9 --request-changes -b x",
        "pr review 9 --approve=false -c -b x",
        "pr review 9 -c -b x -- -a",
        "pr comment 9 --body APPROVE",
        "api repos/acme/shop/pulls/9/reviews",
        "api repos/acme/shop/pulls/9/reviews -f event=COMMENT -f body=approved",
        "api repos/acme/shop/issues/9/comments -f body=APPROVE",
    ] {
        assert_eq!(line(given), None, "{given}");
    }
}
