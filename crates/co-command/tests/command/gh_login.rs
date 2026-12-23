//! The login the gh shim runs a call on: the App's token for the repository of a write, its reading token for a read it
//! sees whole, and the owner's login for every other read, a merge or a shell alias, with a fake gh and the App as a
//! double.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::PathBuf;
use std::process::Command;

use tempfile::TempDir;

use co_command::ghapp::{Age, AppError, Mint};
use co_command::shim::{MOST_NESTED, NESTED, Shim, ShimError};
use co_core::Env;
use co_core::company::OWNER;
use co_fixtures::Program;

const URL: &str = "https://github.com/ada/company/pull/9";

/// The App as a double: a token named after each repository it is asked for, each ask kept in order.
#[derive(Default)]
struct App {
    asked: RefCell<Vec<String>>,
}

impl Mint for App {
    fn token(&self, repo: &str) -> Result<String, AppError> {
        self.asked.borrow_mut().push(repo.to_owned());
        Ok(format!("app-token-for-{repo}"))
    }

    fn reading(&self, account: &str, age: Age) -> Result<String, AppError> {
        Ok(match age {
            Age::Kept => format!("reads-{account}"),
            Age::New => format!("reads-{account}-for-an-hour"),
        })
    }
}

/// The App with no installation on any account.
struct NoInstallation;

impl Mint for NoInstallation {
    fn token(&self, repo: &str) -> Result<String, AppError> {
        Err(AppError::NotInstalled {
            owner: repo.split('/').next().unwrap_or(repo).to_owned(),
            installed: Vec::new(),
        })
    }

    fn reading(&self, account: &str, _: Age) -> Result<String, AppError> {
        self.token(account)
    }
}

/// A folder with a fake gh: the aliases `pc: pr comment`, `v: pr view`, `p: pr`, `w: pr --web` and the shell alias `sh`, and `gh repo view`
/// answering the folder's repository, or failing where it has none.
struct GhFolder {
    dir: TempDir,
    gh: PathBuf,
}

impl GhFolder {
    fn new(repo: Option<&str>) -> GhFolder {
        let dir = tempfile::tempdir().expect("a folder");
        let gh = dir.path().join("gh");
        let view = match repo {
            Some(repo) => format!("echo {repo}"),
            None => "echo 'no git remotes found' >&2; exit 1".to_owned(),
        };
        let script = format!(
            "#!/bin/sh\ncase \"$1 $2\" in\n'alias list') printf '%s\\n' 'pc: pr comment' 'v: pr view' 'p: pr' 'w: pr --web' \
             \"sh: '!gh pr merge 9'\" ;;\n'repo view') {view} ;;\nesac\n"
        );
        gh.script(&script).expect("the fake gh");
        GhFolder { dir, gh }
    }

    /// Runs git in the folder.
    fn git(&self, args: &[&str]) {
        let ran = Command::new("git").args(args).current_dir(self.dir.path()).status();
        assert!(ran.expect("git runs").success(), "git {args:?}");
    }

    /// The environment the real gh gets for `gh args`, the member's own GH_TOKEN and GH_REPO in `given`.
    fn env(&self, args: &[&str], given: &[(&str, &str)], app: &impl Mint) -> Result<Env, ShimError> {
        let cwd = self.dir.path().display().to_string();
        let real = self.gh.display().to_string();
        let env = Env(given
            .iter()
            .map(|(name, value)| (OsString::from(name), OsString::from(value)))
            .collect::<BTreeMap<_, _>>());
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        Shim {
            real: &real,
            env: &env,
            cwd: &cwd,
            public: None,
        }
        .gh_env(&args, app)
    }
}

/// A gh call that writes, the member's own variables, and the repository whose App token it runs with.
struct Write<'a> {
    args: &'a [&'a str],
    given: &'a [(&'a str, &'a str)],
    repo: &'a str,
}

impl<'a> Write<'a> {
    fn new(args: &'a [&'a str], given: &'a [(&'a str, &'a str)], repo: &'a str) -> Write<'a> {
        Write { args, given, repo }
    }
}

/// The token gh runs with, if any.
fn token(env: &Env) -> Option<&OsStr> {
    env.0.get(OsStr::new("GH_TOKEN")).map(OsString::as_os_str)
}

#[test]
fn reads_merges_and_shell_aliases_run_on_the_owners_login() {
    let folder = GhFolder::new(Some("Owner/Folder"));
    let app = App::default();
    let calls: [&[&str]; 7] = [
        &["pr", "view", "9"],
        &["v", "9"],
        &["api", "repos/o/r/pulls/9"],
        &["pr", "merge", URL, "--rebase"],
        &["-R", "o/r", "pr", "merge", "9"],
        &["sh"],
        &["--version"],
    ];
    for args in calls {
        let env = folder.env(args, &[("GH_TOKEN", "mine")], &app).expect("an environment");
        assert_eq!(
            token(&env),
            None,
            "{args:?} runs on the owner's login, without the member's token"
        );
    }
    assert_eq!(
        app.asked.borrow().as_slice(),
        [] as [String; 0],
        "no App token was minted"
    );
}

/// Break: leave a command or a route out of what the App reads.
#[test]
fn a_read_the_app_sees_whole_runs_with_its_reading_token() {
    let folder = GhFolder::new(None);
    let app = App::default();
    let calls: [&[&str]; 12] = [
        &["run", "list", "-R", "Ada/Company"],
        &["run", "view", "7", "--log", "-R", "ada/company"],
        &["workflow", "list", "-R", "ada/company"],
        &["pr", "diff", URL],
        &["api", "repos/ada/company/commits/main"],
        &["api", "/repos/ada/company/commits?per_page=5", "--jq", ".[].sha"],
        &["api", "repos/ada/company/compare/main...b"],
        &["api", "repos/ada/company/contents/README.md?ref=main"],
        &["api", "repos/ada/company/git/ref/heads/main"],
        &["api", "--paginate", "repos/ada/company/pulls/9/files"],
        &["api", "repos/ada/company/actions/runs/7/jobs"],
        &["api", "repos/ada/company/actions/jobs/7/logs"],
    ];
    for args in calls {
        let env = folder.env(args, &[("GH_TOKEN", "mine")], &app).expect("an environment");
        assert_eq!(token(&env), Some(OsStr::new("reads-ada")), "{args:?}");
        let env = folder.env(args, &[], &NoInstallation).expect("an environment");
        assert_eq!(token(&env), None, "{args:?} where the App is not installed");
    }
    assert_eq!(app.asked.borrow().as_slice(), [] as [String; 0], "no token that writes");
}

/// The App would answer each of these with less than the owner's login, and say nothing of it. Break: let the App read
/// any route of a repository.
#[test]
fn a_read_the_app_sees_a_part_of_runs_on_the_owners_login() {
    let folder = GhFolder::new(None);
    let calls: [&[&str]; 13] = [
        &["pr", "view", URL, "--json", "statusCheckRollup"],
        &["pr", "checks", URL],
        &["pr", "list", "-R", "ada/company"],
        &["issue", "view", "9", "-R", "ada/company"],
        &["release", "list", "-R", "ada/company"],
        &["secret", "list", "-R", "ada/company"],
        &["search", "prs", "--owner", "ada"],
        &["api", "repos/ada/company"],
        &["api", "repos/ada/company/pulls/9"],
        &["api", "repos/ada/company/issues/9/comments"],
        &["api", "repos/ada/company/commits/main/status"],
        &["api", "repos/ada/company/commits/main/check-runs"],
        &["api", "repos/ada/company/actions/secrets"],
    ];
    for args in calls {
        let env = folder.env(args, &[], &App::default()).expect("an environment");
        assert_eq!(token(&env), None, "{args:?}");
    }
}

/// gh fills only what a call leaves open with `GH_REPO`. Break: take the account from `GH_REPO` first, and a private
/// repository is not found with another account's token.
#[test]
fn a_read_that_names_its_repository_takes_no_other_account() {
    let folder = GhFolder::new(None);
    let calls: [(&[&str], &str); 3] = [
        (&["api", "repos/ada/company/commits/main"], "reads-ada"),
        (&["pr", "diff", URL], "reads-ada"),
        (&["run", "list"], "reads-bea"),
    ];
    for (args, reads) in calls {
        let given = [("GH_REPO", "bea/site")];
        let env = folder.env(args, &given, &App::default()).expect("an environment");
        assert_eq!(token(&env), Some(OsStr::new(reads)), "{args:?}");
    }
}

/// A watch asks with one token until its run ends. Break: give it the kept one, and a run that takes longer than what is
/// left of that ends the watch as a failed run does.
#[test]
fn a_watch_starts_with_a_new_token() {
    let folder = GhFolder::new(None);
    let args = ["run", "watch", "7", "--exit-status", "-R", "ada/company"];
    let env = folder.env(&args, &[], &App::default()).expect("an environment");
    assert_eq!(token(&env), Some(OsStr::new("reads-ada-for-an-hour")));
}

#[test]
fn every_other_call_runs_with_the_apps_token_for_the_repository_it_names_else_the_folders() {
    let folder = GhFolder::new(Some("Owner/Folder"));
    let app = App::default();
    let calls = [
        Write::new(
            &["pr", "comment", "9", "-R", "Owner/Named", "-b", "x"],
            &[],
            "owner/named",
        ),
        Write::new(&["pr", "comment", URL, "-b", "x"], &[], "ada/company"),
        Write::new(
            &["api", "-X", "POST", "repos/o/r2/issues/9/comments", "-f", "body=x"],
            &[],
            "o/r2",
        ),
        Write::new(
            &["issue", "create", "-t", "x", "-b", "y"],
            &[("GH_REPO", "o/r3")],
            "o/r3",
        ),
        Write::new(&["pc", "9", "-b", "x"], &[], "owner/folder"),
        Write::new(
            &["pr", "review", "9", "--approve"],
            &[("GH_TOKEN", "mine")],
            "owner/folder",
        ),
    ];
    for call in calls {
        let env = folder.env(call.args, call.given, &app).expect("an environment");
        let expected = format!("app-token-for-{}", call.repo);
        assert_eq!(token(&env), Some(OsStr::new(&expected)), "{:?}", call.args);
    }
    let asked = [
        "owner/named",
        "ada/company",
        "o/r2",
        "o/r3",
        "owner/folder",
        "owner/folder",
    ];
    assert_eq!(app.asked.borrow().as_slice(), asked);
}

/// Keys of git's config, each with its value.
type Config = &'static [(&'static str, &'static str)];

/// Break: ask gh for the folder's repository at a read, a call on the very login the App spares; or take a write's from
/// the remotes, which keep the old name of a renamed repository.
#[test]
fn a_folders_remotes_name_the_account_of_a_read_and_gh_the_repository_of_a_write() {
    let comment = ["pr", "comment", "9", "-b", "x"];
    let cases: [(Config, Option<&str>); 9] = [
        (
            &[("remote.origin.url", "https://github.com/Ada/Company.git")],
            Some("reads-ada"),
        ),
        (
            &[("remote.origin.url", "git@github.com:ada/company.git")],
            Some("reads-ada"),
        ),
        (
            &[("remote.origin.url", "ssh://git@github.com/ada/company")],
            Some("reads-ada"),
        ),
        (
            &[
                ("remote.origin.url", "https://github.com/ada/company"),
                ("remote.origin.gh-resolved", "base"),
                ("remote.second.url", "https://github.com/ada/company.git"),
            ],
            Some("reads-ada"),
        ),
        (
            &[
                ("remote.origin.url", "https://github.com/ada/company"),
                ("remote.upstream.url", "https://github.com/grace/company"),
            ],
            None,
        ),
        (
            &[
                ("remote.origin.url", "https://github.com/ada/company"),
                ("remote.origin.gh-resolved", "grace/company"),
            ],
            None,
        ),
        (
            &[("remote.origin.url", "https://github.com.example.org/ada/company")],
            None,
        ),
        (&[("remote.origin.url", "/srv/github.com/ada/company")], None),
        (&[], None),
    ];
    for (config, expected) in cases {
        let folder = GhFolder::new(Some("Owner/Asked"));
        folder.git(&["init", "-q"]);
        for (key, value) in config {
            folder.git(&["config", key, value]);
        }
        let env = |args| folder.env(args, &[], &App::default()).expect("an environment");
        assert_eq!(token(&env(&["run", "list"])), expected.map(OsStr::new), "{config:?}");
        assert_eq!(token(&env(&comment)), Some(OsStr::new("app-token-for-owner/asked")));
    }
}

#[test]
fn a_folder_whose_remotes_name_one_repository_is_not_asked_of_gh() {
    let comment = ["pr", "comment", "9", "-b", "x"];
    let asked_of_gh = "app-token-for-owner/asked";
    let cases: [(&[(&str, &str)], &str); 9] = [
        (
            &[("remote.origin.url", "https://github.com/Ada/Company.git")],
            "app-token-for-ada/company",
        ),
        (
            &[("remote.origin.url", "git@github.com:ada/company.git")],
            "app-token-for-ada/company",
        ),
        (
            &[("remote.origin.url", "ssh://git@github.com/ada/company")],
            "app-token-for-ada/company",
        ),
        (
            &[
                ("remote.origin.url", "https://github.com/ada/company"),
                ("remote.origin.gh-resolved", "base"),
                ("remote.second.url", "https://github.com/ada/company.git"),
            ],
            "app-token-for-ada/company",
        ),
        (
            &[
                ("remote.origin.url", "https://github.com/ada/company"),
                ("remote.upstream.url", "https://github.com/grace/company"),
            ],
            asked_of_gh,
        ),
        (
            &[
                ("remote.origin.url", "https://github.com/ada/company"),
                ("remote.origin.gh-resolved", "grace/company"),
            ],
            asked_of_gh,
        ),
        (
            &[("remote.origin.url", "https://github.com.example.org/ada/company")],
            asked_of_gh,
        ),
        (&[("remote.origin.url", "/srv/github.com/ada/company")], asked_of_gh),
        (&[], asked_of_gh),
    ];
    for (config, expected) in cases {
        let folder = GhFolder::new(Some("Owner/Asked"));
        folder.git(&["init", "-q"]);
        for (key, value) in config {
            folder.git(&["config", key, value]);
        }
        let env = folder.env(&comment, &[], &App::default()).expect("an environment");
        assert_eq!(token(&env), Some(OsStr::new(expected)), "{config:?}");
    }
}

#[test]
fn a_write_in_a_folder_gh_names_no_repository_for_gets_no_token() {
    let folder = GhFolder::new(None);
    let app = App::default();
    let refused = folder.env(&["issue", "create", "-t", "x", "-b", "y"], &[], &app);
    assert!(matches!(refused, Err(ShimError::Run(_))), "{refused:?}");
    assert_eq!(app.asked.borrow().as_slice(), [] as [String; 0]);
}

#[test]
fn a_repository_the_app_cannot_write_fails_the_call() {
    let folder = GhFolder::new(Some("Owner/Folder"));
    let refused = folder.env(
        &["pr", "comment", "9", "-R", "else/where", "-b", "x"],
        &[],
        &NoInstallation,
    );
    assert!(matches!(refused, Err(ShimError::App(_))), "{refused:?}");
}

#[test]
fn gh_auth_runs_only_as_status_without_a_token_flag() {
    let folder = GhFolder::new(Some("Owner/Folder"));
    let app = App::default();
    let forms: [&[&str]; 14] = [
        &["auth", "token"],
        &["auth", "token", "-h", "github.com"],
        &["auth", "status", "-t"],
        &["auth", "status", "--show-token"],
        &["auth", "status", "--show-token=true"],
        &["auth", "status", "-at"],
        &["auth", "status", "-h", "github.com", "-t"],
        &["auth", "status", "-h", "-R", "-t"],
        &["auth", "login", "--with-token"],
        &["auth", "refresh", "-s", "repo"],
        &["auth", "setup-git"],
        &["auth", "logout"],
        &["auth", "switch"],
        &["auth"],
    ];
    let refused: Vec<String> = forms
        .iter()
        .filter(|args| matches!(folder.env(args, &[], &app), Err(ShimError::Credential(_))))
        .map(|args| args.join(" "))
        .collect();
    assert_eq!(refused, forms.map(|args| args.join(" ")));
    let why = |args: &[&str]| folder.env(args, &[], &app).map(|_| ()).map_err(|e| e.to_string());
    let reason =
        format!("prints, writes or drops {OWNER}'s GitHub credential, so the shim refuses it; `gh auth status` runs");
    assert_eq!(why(&["auth", "token"]), Err(format!("gh auth token {reason}")));
    assert_eq!(
        why(&["auth", "status", "-at"]),
        Err(format!("gh auth status with a token flag {reason}"))
    );
    let statuses: [&[&str]; 5] = [
        &["auth", "status"],
        &["auth", "status", "-a"],
        &["auth", "status", "-h", "github.com"],
        &["auth", "status", "-hgithub.com"],
        &["auth", "status", "--hostname", "github.com"],
    ];
    for args in statuses {
        let env = folder
            .env(args, &[("GH_TOKEN", "mine")], &app)
            .expect("gh auth status runs");
        assert_eq!(token(&env), None, "{args:?} runs on the owner's login");
    }
    assert_eq!(
        app.asked.borrow().as_slice(),
        [] as [String; 0],
        "no App token was minted"
    );
}

#[test]
fn gh_config_runs_only_list_and_get_of_the_keys_gh_documents() {
    let folder = GhFolder::new(Some("Owner/Folder"));
    let app = App::default();
    let forms: [&[&str]; 16] = [
        &["config", "get", "oauth_token"],
        &["config", "get", "-R", "oauth_token", "git_protocol"],
        &["config", "get", "--", "oauth_token"],
        &["config", "get"],
        &["config", "get", "-h", "github.com", "oauth_token"],
        &["config", "get", "oauth_token", "-h", "github.com"],
        &["config", "get", "--host", "github.com", "oauth_token"],
        &["config", "get", "--host=github.com", "oauth_token"],
        &["config", "get", "-hgithub.com", "oauth_token"],
        &["config", "get", "-h", "github.com", "user"],
        &["config", "get", "-h", "github.com", "users"],
        &["config", "set", "-h", "github.com", "oauth_token", "x"],
        &["config", "set", "oauth_token", "x"],
        &["config", "set", "http_unix_socket", "x"],
        &["config", "set", "-h", "github.com", "http_unix_socket", "x"],
        &["config", "set", "editor", "vim"],
    ];
    let refused: Vec<String> = forms
        .iter()
        .filter(|args| matches!(folder.env(args, &[], &app), Err(ShimError::Credential(_))))
        .map(|args| args.join(" "))
        .collect();
    assert_eq!(refused, forms.map(|args| args.join(" ")));
    let why = folder
        .env(&["config", "get", "-h", "github.com", "oauth_token"], &[], &app)
        .map(|_| ())
        .map_err(|e| e.to_string());
    assert_eq!(
        why,
        Err(format!(
            "gh config get oauth_token prints, writes or drops {OWNER}'s GitHub credential, so the shim refuses it; \
             `gh config list`, or `gh config get` of a key `gh config --help` names, runs"
        ))
    );
    let reads: [&[&str]; 4] = [
        &["config", "get", "git_protocol"],
        &["config", "get", "-h", "github.com", "git_protocol"],
        &["config", "list"],
        &["config", "list", "-h", "github.com"],
    ];
    for args in reads {
        let env = folder
            .env(args, &[("GH_TOKEN", "mine")], &app)
            .expect("a documented key's read runs");
        assert_eq!(token(&env), None, "{args:?} runs on the owner's login");
    }
}

/// A gh wrapper the shim takes for the real gh, which calls gh back, runs the shim inside itself without end. Each gh
/// the shim runs sees one more nesting; a shell alias still runs under it, and at [`MOST_NESTED`] the shim stops.
#[test]
fn the_shim_counts_its_nesting_and_stops_at_its_bound() {
    let folder = GhFolder::new(Some("Owner/Folder"));
    let app = App::default();
    let nested = |env: &Env| env.0.get(OsStr::new(NESTED)).cloned();
    let first = folder.env(&["pr", "view", "9"], &[], &app).expect("a first call runs");
    assert_eq!(nested(&first), Some(OsString::from("1")));
    let below = (MOST_NESTED - 1).to_string();
    for args in [&["pr", "comment", "9"][..], &["sh"][..]] {
        let env = folder
            .env(args, &[(NESTED, below.as_str())], &app)
            .expect("a call under the bound runs");
        assert_eq!(nested(&env), Some(OsString::from(MOST_NESTED.to_string())), "{args:?}");
    }
    let at = MOST_NESTED.to_string();
    for args in [&["pr", "view", "9"][..], &["sh"][..]] {
        let refused = folder.env(args, &[(NESTED, at.as_str())], &app);
        assert!(
            matches!(&refused, Err(ShimError::Nested { nested, .. }) if *nested == MOST_NESTED),
            "{args:?}: {refused:?}"
        );
    }
    let refused = folder
        .env(&["pr", "view"], &[(NESTED, at.as_str())], &app)
        .expect_err("refused");
    assert!(refused.to_string().contains("calls gh back"), "{refused}");
}

/// gh's flags stand after the verb, in a call and in what an alias expands to; `-R`, `--repo` and `--help` may stand
/// before it. Break: let `GhCall::word` skip any flag.
#[test]
fn a_flag_before_the_verb_is_refused() {
    let folder = GhFolder::new(Some("Owner/Folder"));
    let app = App::default();
    let calls: [(&[&str], &str); 18] = [
        (&["auth", "--hostname", "github.com", "status"], "--hostname"),
        (&["auth", "-u", "me", "status"], "-u"),
        (&["--user", "me", "auth", "status"], "--user"),
        (&["config", "--host", "github.com", "get", "git_protocol"], "--host"),
        (&["config", "-h", "github.com", "list"], "-h"),
        (
            &["pr", "--body", "view", "comment", "5", "--body", "x", "-R", "o/r"],
            "--body",
        ),
        (
            &["issue", "--title", "list", "create", "--title", "x", "-R", "o/r"],
            "--title",
        ),
        (&["pr", "--body=x", "comment", "5"], "--body"),
        (&["pr", "--title", "view", "create", "--body", "x"], "--title"),
        (&["pr", "--body", "merge", "comment", "5"], "--body"),
        (&["-X", "pr", "api", "repos/o/r"], "-X"),
        (&["pr", "--version", "view", "comment", "5"], "--version"),
        (&["-R", "o/r", "pr", "-b", "view", "comment", "5"], "-b"),
        (&["--", "pr", "comment", "5"], "--"),
        (&["", "pr", "comment", "5"], ""),
        (&["pr", "", "comment", "5"], ""),
        (&["p", "--body", "view", "comment", "5"], "--body"),
        (&["w", "view", "comment", "5"], "--web"),
    ];
    for (args, early) in calls {
        let refused = folder.env(args, &[], &app);
        assert!(
            matches!(&refused, Err(ShimError::EarlyFlag(flag)) if flag == early),
            "{args:?}: {refused:?}"
        );
    }
    let why = folder
        .env(&["pr", "--body", "view", "comment", "5"], &[], &app)
        .expect_err("refused");
    assert!(why.to_string().starts_with("put the flags after the verb"), "{why}");
    assert_eq!(
        app.asked.borrow().as_slice(),
        [] as [String; 0],
        "no App token was minted"
    );
    let runs: [&[&str]; 10] = [
        &["-R", "o/r", "pr", "list"],
        &["-Ro/r", "pr", "list"],
        &["pr", "-R", "o/r", "list"],
        &["pr", "--repo=o/r", "merge", "5"],
        &["pr", "--repo", "o/r", "comment", "5", "--body", "x"],
        &["p", "-R", "o/r", "list"],
        &["--version"],
        &["pr", "--help"],
        &["api", "-X", "GET", "repos/o/r"],
        &["api", "--method", "GET", "repos/o/r"],
    ];
    for args in runs {
        assert!(folder.env(args, &[], &app).is_ok(), "{args:?} runs");
    }
}
