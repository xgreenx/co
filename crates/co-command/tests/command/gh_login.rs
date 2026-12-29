//! The login the gh shim runs a call on: the App's token for the repository of a write, its reading token for a read it
//! sees whole, and the owner's login for every other read, a merge or a shell alias, with a fake gh and the App as a
//! double.

use std::{
    cell::RefCell,
    collections::BTreeMap,
    env,
    ffi::{
        OsStr,
        OsString,
    },
    fs::{
        self,
        Permissions,
    },
    os::unix::fs::PermissionsExt as _,
    path::{
        Path,
        PathBuf,
    },
};

use tempfile::TempDir;

use co_command::{
    ghapp::{
        Age,
        AppError,
        Mint,
        Scope,
    },
    shim::{
        MOST_NESTED,
        NESTED,
        Shim,
        ShimError,
    },
};
use co_core::{
    Acts,
    ActsError,
    Env,
    company::OWNER,
};
use co_fixtures::{
    Program,
    github::Repo as _,
};
use co_github::Quota;

const URL: &str = "https://github.com/ada/company/pull/9";

/// The App as a double: a token named after each repository it is asked for, each ask kept in order.
#[derive(Default)]
struct App {
    asked: RefCell<Vec<String>>,
    /// What each of them may do.
    scopes: RefCell<Vec<Scope>>,
}

impl Mint for App {
    fn token(&self, repo: &str, scope: Scope) -> Result<String, AppError> {
        self.asked.borrow_mut().push(repo.to_owned());
        self.scopes.borrow_mut().push(scope);
        Ok(format!("app-token-for-{repo}"))
    }

    fn reading(&self, account: &str, age: Age) -> Result<String, AppError> {
        Ok(match age {
            Age::Kept => format!("reads-{account}"),
            Age::New => format!("reads-{account}-for-an-hour"),
        })
    }

    fn forget(&self, _: &str, _: &str) -> Result<(), AppError> {
        Ok(())
    }
}

/// The App with no installation on any account.
struct NoInstallation;

impl Mint for NoInstallation {
    fn token(&self, repo: &str, _: Scope) -> Result<String, AppError> {
        Err(AppError::NotInstalled {
            owner: repo.split('/').next().unwrap_or(repo).to_owned(),
            installed: Vec::new(),
        })
    }

    fn reading(&self, account: &str, _: Age) -> Result<String, AppError> {
        self.token(account, Scope::Everything)
    }

    fn forget(&self, _: &str, _: &str) -> Result<(), AppError> {
        Ok(())
    }
}

/// The App with an installation on this account alone.
struct OnlyOn(&'static str);

impl Mint for OnlyOn {
    fn token(&self, repo: &str, scope: Scope) -> Result<String, AppError> {
        NoInstallation.token(repo, scope)
    }

    fn reading(&self, account: &str, age: Age) -> Result<String, AppError> {
        if account == self.0 {
            return App::default().reading(account, age);
        }
        Err(AppError::NotInstalled {
            owner: account.to_owned(),
            installed: vec![self.0.to_owned()],
        })
    }

    fn forget(&self, _: &str, _: &str) -> Result<(), AppError> {
        Ok(())
    }
}

/// A folder with a fake gh: the aliases `pc: pr comment`, `v: pr view`, `p: pr`, `w: pr --web` and the shell alias `sh`, and `gh repo view`
/// answering the folder's repository, or failing where it has none.
struct GhFolder {
    dir: TempDir,
    gh: PathBuf,
    /// What stands on the shim's standard input.
    input: String,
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
        gh.stand_in(&script).expect("the fake gh");
        GhFolder {
            dir,
            gh,
            input: String::new(),
        }
    }

    /// The environment the real gh gets for `gh args`, the member's own GH_TOKEN and GH_REPO in `given`.
    fn env(
        &self,
        args: &[&str],
        given: &[(&str, &str)],
        app: &impl Mint,
    ) -> Result<Env, ShimError> {
        self.env_by(&Acts::read(Path::new("no folder"), true), args, given, app)
    }

    /// [`GhFolder::env`] where `acts` name who does each act.
    fn env_by(
        &self,
        acts: &Result<Acts, ActsError>,
        args: &[&str],
        given: &[(&str, &str)],
        app: &impl Mint,
    ) -> Result<Env, ShimError> {
        self.with_shim(acts, args, given, |shim, args| {
            let gh = shim.gh(args, None, &mut self.input.as_bytes(), app)?;
            let given = gh
                .get_envs()
                .filter_map(|(name, value)| Some((name.to_owned(), value?.to_owned())));
            Ok(Env(given.collect()))
        })
    }

    /// What `asks` gives of the shim over this folder and `args`.
    fn with_shim<T>(
        &self,
        acts: &Result<Acts, ActsError>,
        args: &[&str],
        given: &[(&str, &str)],
        asks: impl FnOnce(&Shim<'_>, &[String]) -> T,
    ) -> T {
        let cwd = self.dir.path().display().to_string();
        let real = self.gh.display().to_string();
        let env = Env(given
            .iter()
            .map(|(name, value)| (OsString::from(name), OsString::from(value)))
            .collect::<BTreeMap<_, _>>());
        let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
        let shim = Shim {
            real: &real,
            env: &env,
            cwd: &cwd,
            public: None,
            acts,
        };
        asks(&shim, &args)
    }

    /// What `gh args` asks of GitHub, as it is counted.
    fn asked(&self, args: &[&str]) -> Option<(Quota, String)> {
        let acts = Acts::read(Path::new("no folder"), true);
        let asked = self.with_shim(&acts, args, &[], |shim, args| shim.asked(args))?;
        Some((asked.quota, asked.route.to_string()))
    }
}

/// Breaks: count a call at another limit, by a flag, or by an alias in place of what it runs; tell a value that it sends; or
/// count a shell alias, whose own calls count.
#[test]
fn a_call_is_counted_by_its_route_and_its_limit() {
    let folder = GhFolder::new(None);
    let heads = "query=query Heads($n: Int!) { viewer { login } }";
    let calls: [(&[&str], Quota, &str); 7] = [
        (
            &["api", "graphql", "-f", heads, "-F", "n=1"],
            Quota::GraphQl,
            "graphql Heads",
        ),
        (
            &["api", "-F", "n=1", &format!("-f{heads}"), "graphql"],
            Quota::GraphQl,
            "graphql Heads",
        ),
        (
            &["api", "--jq", ".title", "repos/ada/company/pulls/9?a=b"],
            Quota::Rest,
            "pulls/N",
        ),
        (
            &[
                "api",
                "repos/ada/company/issues/9/comments",
                "-f",
                "body=hush",
            ],
            Quota::Rest,
            "POST issues/N/comments",
        ),
        (&["v", "9"], Quota::GraphQl, "pr view"),
        (
            &["pr", "comment", "9", "-b", "hush"],
            Quota::GraphQl,
            "pr comment",
        ),
        (&["search", "prs", "hush"], Quota::Search, "search prs"),
    ];
    for (args, quota, route) in calls {
        let asked = folder.asked(args);
        assert_eq!(asked, Some((quota, route.to_owned())), "{args:?}");
    }
    assert_eq!(folder.asked(&["sh"]), None);
}

/// A gh call that writes, the member's own variables, and the repository whose App token it runs with.
struct Write<'a> {
    args: &'a [&'a str],
    given: &'a [(&'a str, &'a str)],
    repo: &'a str,
}

impl<'a> Write<'a> {
    fn new(
        args: &'a [&'a str],
        given: &'a [(&'a str, &'a str)],
        repo: &'a str,
    ) -> Write<'a> {
        Write { args, given, repo }
    }
}

/// The token that gh is started with.
trait GhToken {
    /// The token gh runs with, if any.
    fn gh_token(&self) -> Option<&OsStr>;
}

impl GhToken for Env {
    fn gh_token(&self) -> Option<&OsStr> {
        self.0.get(OsStr::new("GH_TOKEN")).map(OsString::as_os_str)
    }
}

/// A call that writes on issues and pull requests alone gets a token that writes no code. Break: name `ready` among
/// them, or pass over the branch that a close deletes.
#[test]
fn a_call_s_token_may_do_what_the_call_does() {
    let folder = GhFolder::new(Some("o/r"));
    let talk: [&[&str]; 9] = [
        &["pr", "create", "--draft", "--title", "t", "--body", "b"],
        &["pr", "edit", "9", "--body", "b"],
        &["pr", "comment", "9", "--body", "b"],
        &["pc", "9", "--body", "b"],
        &["pr", "review", "9", "--approve"],
        &["pr", "close", "9", "-c", "done"],
        &["pr", "reopen", "9"],
        &["issue", "create", "--title", "t", "--body", "b"],
        &["label", "create", "bug"],
    ];
    let everything: [&[&str]; 8] = [
        &["pr", "ready", "9"],
        &["pr", "update-branch", "9"],
        &["pr", "close", "9", "--delete-branch"],
        &["pr", "close", "9", "-d"],
        &["issue", "develop", "9"],
        &["workflow", "run", "ci.yml"],
        &["release", "create", "v1"],
        &["api", "repos/o/r/issues", "-f", "title=t"],
    ];
    for (scope, calls) in [
        (Scope::Talk, &talk[..]),
        (Scope::Everything, &everything[..]),
    ] {
        for args in calls {
            let app = App::default();
            folder
                .env(args, &[], &app)
                .unwrap_or_else(|e| panic!("{args:?}: {e}"));
            assert_eq!(app.scopes.borrow().as_slice(), [scope], "{args:?}");
        }
    }
}

#[test]
fn reads_merges_and_shell_aliases_run_on_the_owners_login() {
    let folder = GhFolder::new(Some("Owner/Folder"));
    let app = App::default();
    let calls: [&[&str]; 9] = [
        &["pr", "view", "9"],
        &["v", "9"],
        &["api", "repos/o/r/pulls/9"],
        &["pr", "merge", URL, "--rebase"],
        &["-R", "o/r", "pr", "merge", "9"],
        &["pr", "merge", "9", "-R", "github.com/o/r"],
        &[
            "api",
            "-X",
            "PUT",
            "repos/o/r/pulls/9/merge",
            "-f",
            "merge_method=rebase",
        ],
        &["sh"],
        &["--version"],
    ];
    for args in calls {
        let env = folder
            .env(args, &[("GH_TOKEN", "mine")], &app)
            .expect("an environment");
        assert_eq!(
            env.gh_token(),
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
        &[
            "api",
            "/repos/ada/company/commits?per_page=5",
            "--jq",
            ".[].sha",
        ],
        &["api", "repos/ada/company/compare/main...b"],
        &["api", "repos/ada/company/contents/README.md?ref=main"],
        &["api", "repos/ada/company/git/ref/heads/main"],
        &["api", "--paginate", "repos/ada/company/pulls/9/files"],
        &["api", "repos/ada/company/actions/runs/7/jobs"],
        &["api", "repos/ada/company/actions/jobs/7/logs"],
    ];
    for args in calls {
        let env = folder
            .env(args, &[("GH_TOKEN", "mine")], &app)
            .expect("an environment");
        assert_eq!(env.gh_token(), Some(OsStr::new("reads-ada")), "{args:?}");
        let env = folder
            .env(args, &[], &NoInstallation)
            .expect("an environment");
        assert_eq!(
            env.gh_token(),
            None,
            "{args:?} where the App is not installed"
        );
    }
    assert_eq!(
        app.asked.borrow().as_slice(),
        [] as [String; 0],
        "no token that writes"
    );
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
        let env = folder
            .env(args, &[], &App::default())
            .expect("an environment");
        assert_eq!(env.gh_token(), None, "{args:?}");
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
        let env = folder
            .env(args, &given, &App::default())
            .expect("an environment");
        assert_eq!(env.gh_token(), Some(OsStr::new(reads)), "{args:?}");
    }
}

/// A watch asks with one token until its run ends. Break: give it the kept one, and a run that takes longer than what is
/// left of that ends the watch as a failed run does.
#[test]
fn a_watch_starts_with_a_new_token() {
    let folder = GhFolder::new(None);
    let args = ["run", "watch", "7", "--exit-status", "-R", "ada/company"];
    let env = folder
        .env(&args, &[], &App::default())
        .expect("an environment");
    assert_eq!(env.gh_token(), Some(OsStr::new("reads-ada-for-an-hour")));
}

#[test]
fn every_other_call_runs_with_the_apps_token_for_the_repository_it_names_else_the_folders()
 {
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
            &[
                "api",
                "-X",
                "POST",
                "repos/o/r2/issues/9/comments",
                "-f",
                "body=x",
            ],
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
        let env = folder
            .env(call.args, call.given, &app)
            .expect("an environment");
        let expected = format!("app-token-for-{}", call.repo);
        assert_eq!(
            env.gh_token(),
            Some(OsStr::new(&expected)),
            "{:?}",
            call.args
        );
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
            &[(
                "remote.origin.url",
                "https://github.com.example.org/ada/company",
            )],
            None,
        ),
        (
            &[("remote.origin.url", "/srv/github.com/ada/company")],
            None,
        ),
        (&[], None),
    ];
    for (config, expected) in cases {
        let folder = GhFolder::new(Some("Owner/Asked"));
        folder.dir.path().run(&["init", "-q"]);
        for (key, value) in config {
            folder.dir.path().run(&["config", key, value]);
        }
        let env = |args| {
            folder
                .env(args, &[], &App::default())
                .expect("an environment")
        };
        assert_eq!(
            env(&["run", "list"]).gh_token(),
            expected.map(OsStr::new),
            "{config:?}"
        );
        assert_eq!(
            env(&comment).gh_token(),
            Some(OsStr::new("app-token-for-owner/asked"))
        );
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
        .filter(|args| {
            matches!(folder.env(args, &[], &app), Err(ShimError::Credential(_)))
        })
        .map(|args| args.join(" "))
        .collect();
    assert_eq!(refused, forms.map(|args| args.join(" ")));
    let why = |args: &[&str]| {
        folder
            .env(args, &[], &app)
            .map(|_| ())
            .map_err(|e| e.to_string())
    };
    let reason = format!(
        "prints, writes or drops {OWNER}'s GitHub credential, so the shim refuses it; `gh auth status` runs"
    );
    assert_eq!(
        why(&["auth", "token"]),
        Err(format!("gh auth token {reason}"))
    );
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
        assert_eq!(env.gh_token(), None, "{args:?} runs on the owner's login");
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
        .filter(|args| {
            matches!(folder.env(args, &[], &app), Err(ShimError::Credential(_)))
        })
        .map(|args| args.join(" "))
        .collect();
    assert_eq!(refused, forms.map(|args| args.join(" ")));
    let why = folder
        .env(
            &["config", "get", "-h", "github.com", "oauth_token"],
            &[],
            &app,
        )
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
        assert_eq!(env.gh_token(), None, "{args:?} runs on the owner's login");
    }
}

/// A gh wrapper the shim takes for the real gh, which calls gh back, runs the shim inside itself without end. Each gh
/// the shim runs sees one more nesting; a shell alias still runs under it, and at [`MOST_NESTED`] the shim stops.
#[test]
fn the_shim_counts_its_nesting_and_stops_at_its_bound() {
    let folder = GhFolder::new(Some("Owner/Folder"));
    let app = App::default();
    let nested = |env: &Env| env.0.get(OsStr::new(NESTED)).cloned();
    let first = folder
        .env(&["pr", "view", "9"], &[], &app)
        .expect("a first call runs");
    assert_eq!(nested(&first), Some(OsString::from("1")));
    let below = (MOST_NESTED - 1).to_string();
    for args in [&["pr", "comment", "9"][..], &["sh"][..]] {
        let env = folder
            .env(args, &[(NESTED, below.as_str())], &app)
            .expect("a call under the bound runs");
        assert_eq!(
            nested(&env),
            Some(OsString::from(MOST_NESTED.to_string())),
            "{args:?}"
        );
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
        (
            &["auth", "--hostname", "github.com", "status"],
            "--hostname",
        ),
        (&["auth", "-u", "me", "status"], "-u"),
        (&["--user", "me", "auth", "status"], "--user"),
        (
            &["config", "--host", "github.com", "get", "git_protocol"],
            "--host",
        ),
        (&["config", "-h", "github.com", "list"], "-h"),
        (
            &[
                "pr", "--body", "view", "comment", "5", "--body", "x", "-R", "o/r",
            ],
            "--body",
        ),
        (
            &[
                "issue", "--title", "list", "create", "--title", "x", "-R", "o/r",
            ],
            "--title",
        ),
        (&["pr", "--body=x", "comment", "5"], "--body"),
        (
            &["pr", "--title", "view", "create", "--body", "x"],
            "--title",
        ),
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
    assert!(
        why.to_string().starts_with("put the flags after the verb"),
        "{why}"
    );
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

/// acts.toml as `text` writes it, for a company that has an App or none.
fn acts(text: &str, app: bool) -> Result<Acts, ActsError> {
    let folder = tempfile::tempdir().expect("a folder");
    fs::write(folder.path().join("acts.toml"), text).expect("written");
    Acts::read(folder.path(), app)
}

/// Break: leave a kind out of `DOES`, or give one the login of another.
#[test]
fn a_write_runs_on_the_login_the_company_names_for_its_act() {
    let folder = GhFolder::new(Some("Owner/Folder"));
    let engine = "[act]\nmerge = { '*' = 'owner', 'acme/engine' = 'app' }\napply = { '*' = 'app', 'acme/engine' = 'owner' }\n\
                  release = { '*' = 'app', 'acme/engine' = 'owner' }\ncomment = { '*' = 'app', 'acme/engine' = 'owner' }\n";
    let acts = acts(engine, true);
    let engine_app = Some("app-token-for-acme/engine");
    let calls: [(&[&str], Option<&str>); 16] = [
        (&["pr", "merge", "9", "-R", "acme/engine"], engine_app),
        (
            &["pr", "merge", "9", "-R", "https://github.com/Acme/Engine"],
            engine_app,
        ),
        (
            &["api", "-X", "PUT", "repos/acme/engine/pulls/9/merge"],
            engine_app,
        ),
        (
            &[
                "api",
                "--method=put",
                "https://api.github.com/repos/Acme/Engine/pulls/9/merge",
            ],
            engine_app,
        ),
        (&["workflow", "run", "x.yml", "-R", "acme/engine"], None),
        (&["run", "rerun", "7", "-R", "acme/engine"], None),
        (&["release", "create", "v1", "-R", "acme/engine"], None),
        (&["release", "edit", "v1", "-R", "acme/engine"], None),
        (
            &[
                "pr",
                "comment",
                "https://github.com/acme/engine/pull/9",
                "-b",
                "x",
            ],
            None,
        ),
        (
            &["issue", "comment", "9", "-R", "acme/engine", "-b", "x"],
            None,
        ),
        (&["pc", "9", "-R", "acme/engine", "-b", "x"], None),
        (
            &["pr", "review", "9", "-R", "acme/engine", "--approve"],
            engine_app,
        ),
        (
            &["pr", "create", "-R", "acme/engine", "-t", "x", "-b", "x"],
            engine_app,
        ),
        (&["run", "cancel", "7", "-R", "acme/engine"], engine_app),
        (
            &["pr", "comment", "9", "-R", "acme/site", "-b", "x"],
            Some("app-token-for-acme/site"),
        ),
        (&["pr", "merge", "9", "-R", "acme/site"], None),
    ];
    for (args, expected) in calls {
        let env = folder
            .env_by(&acts, args, &[], &App::default())
            .expect("an environment");
        assert_eq!(env.gh_token(), expected.map(OsStr::new), "{args:?}");
    }
}

/// Only the whole route with its method merges. Break: look for `/merge` in the route, or leave its method unread.
#[test]
fn a_gh_api_call_that_merges_nothing_keeps_the_apps_token() {
    let folder = GhFolder::new(Some("Owner/Folder"));
    let calls: [&[&str]; 6] = [
        &["api", "-X", "POST", "repos/o/r/pulls/9/merge"],
        &["api", "-X", "PUT", "repos/o/r/pulls/9/merge/x"],
        &["api", "-X", "PUT", "repos/o/r/pulls/9/update-branch"],
        &["api", "-X", "PUT", "repos/o/r/contents/pulls/9/merge"],
        &["api", "repos/o/r/merges", "-f", "base=main", "-f", "head=b"],
        &[
            "api",
            "-X",
            "PUT",
            "repos/o/r/topics",
            "-f",
            "x=repos/o/r/pulls/9/merge",
        ],
    ];
    for args in calls {
        let env = folder
            .env(args, &[], &App::default())
            .expect("an environment");
        assert_eq!(
            env.gh_token(),
            Some(OsStr::new("app-token-for-o/r")),
            "{args:?}"
        );
    }
}

/// The owner's login reaches every repository. Break: ask the table for one of those a call may name alone.
#[test]
fn a_call_that_may_name_another_repository_runs_as_the_app() {
    let folder = GhFolder::new(Some("acme/site"));
    let acts = acts(
        "[act]\ncomment = { '*' = 'app', 'acme/engine' = 'owner' }\nmerge = { '*' = 'app', 'acme/engine' = 'owner' }\n",
        true,
    );
    let site = "https://github.com/acme/site/pull/9";
    let engine = Some("acme/engine");
    let calls: [(&[&str], Option<&str>); 11] = [
        (
            &["pr", "merge", "https://github.com:443/acme/site/pull/9"],
            engine,
        ),
        (
            &[
                "pr",
                "comment",
                "HTTPS://x@github.com/acme/site/pull/9",
                "-b",
                "x",
            ],
            engine,
        ),
        (
            &[
                "pr",
                "merge",
                "https://github.com/acme/s%69te/pull/9",
                "-R",
                "acme/engine",
            ],
            None,
        ),
        (
            &["pr", "comment", site, "-R", "acme/engine", "-b", "x"],
            None,
        ),
        (&["pr", "comment", site, "-b", "x"], engine),
        (
            &[
                "pr",
                "comment",
                "http://www.github.com/acme/site/pull/9",
                "-b",
                "x",
            ],
            engine,
        ),
        (&["pr", "comment", "9", "--body", "-Racme/engine"], None),
        (
            &[
                "pr",
                "comment",
                "9",
                "-R",
                "acme/engine",
                "-wR",
                "acme/site",
                "-b",
                "x",
            ],
            None,
        ),
        (&["pr", "merge", "9", "--body", "-Racme/engine"], None),
        (
            &["api", "-X", "PUT", "repos/acme/site/pulls/9/merge"],
            engine,
        ),
        (&["pr", "comment", "9", "-b", "x"], None),
    ];
    for (args, gh_repo) in calls {
        let given: Vec<_> = gh_repo.map(|repo| ("GH_REPO", repo)).into_iter().collect();
        let env = folder
            .env_by(&acts, args, &given, &App::default())
            .expect("an environment");
        assert!(
            env.gh_token().is_some(),
            "{args:?} runs on the owner's login"
        );
    }
}

/// Break: run a merge a program does on an account.
#[test]
fn a_merge_a_program_does_is_refused() {
    let folder = GhFolder::new(Some("acme/infra"));
    let acts = acts(
        "[act]\nmerge = { '*' = 'owner', 'acme/infra' = 'program:land' }\n",
        true,
    );
    let calls: [&[&str]; 3] = [
        &["pr", "merge", "9"],
        &[
            "pr",
            "merge",
            "https://github.com/acme/infra/pull/9",
            "-R",
            "acme/site",
        ],
        &["api", "-X", "PUT", "repos/acme/infra/pulls/9/merge"],
    ];
    for args in calls {
        let refused = folder.env_by(&acts, args, &[], &App::default());
        let why = refused.expect_err("refused").to_string();
        assert_eq!(
            why,
            "in acme/infra a program of the company's merges: `co pr merge` starts it",
            "{args:?}"
        );
    }
}

/// Breaks, each in turn: refuse a merge in every repository; look at the repository the call writes to alone, not at one
/// that it may name; leave out a merge by `gh api`, or by GraphQL from a file.
#[test]
fn a_merge_by_hand_is_refused_where_co_alone_merges() {
    let folder = GhFolder::new(Some("acme/engine"));
    let acts = acts("[act]\nonly_co_merges = ['acme/site']\n", true);
    let engine = "https://github.com/acme/engine/pull/9";
    let refused: [&[&str]; 14] = [
        &["pr", "merge", "9", "-R", "acme/site", "--squash"],
        &["pr", "merge", "https://github.com/Acme/Site/pull/9"],
        &[
            "pr",
            "merge",
            "https://github.com/acme/site/pull/9",
            "--auto",
        ],
        &[
            "pr",
            "merge",
            "https://github.com:443/acme/site/pull/9",
            "--admin",
        ],
        &["pr", "merge", "9", "--body", "-Racme/site"],
        &[
            "pr",
            "merge",
            "9",
            "-R",
            "acme/site",
            "--body",
            "--disable-auto",
        ],
        &["api", "-X", "PUT", "repos/acme/site/pulls/9/merge"],
        &[
            "api",
            "--method=put",
            "https://api.github.com/repos/Acme/Site/pulls/9/merge",
        ],
        &["api", "-X", "PUT", "repos/{owner}/{repo}/pulls/9/merge"],
        &[
            "api",
            "-X",
            "PUT",
            "repos/:owner/:repo/pulls/9/merge",
            "-f",
            "sha=x",
        ],
        &["api", "-X", "PUT", "repositories/7/pulls/9/merge"],
        &[
            "api",
            "repos/acme/site/merges",
            "-f",
            "base=main",
            "-f",
            "head=side",
        ],
        &[
            "api",
            "repos/{owner}/{repo}/merges",
            "-f",
            "base=main",
            "-f",
            "head=side",
        ],
        &["api", "repositories/7/merges", "--input", "body.json"],
    ];
    for args in refused {
        let why = folder
            .env_by(&acts, args, &[], &App::default())
            .expect_err("refused");
        assert!(
            matches!(&why, ShimError::OnlyCo(only) if only.as_str() == "acme/site"),
            "{args:?}: {why}"
        );
        assert!(
            why.to_string().contains("`co pr merge <link> --at <head>`"),
            "{why}"
        );
    }
    let site = GhFolder::new(Some("acme/site"));
    for (folder, args, given) in [
        (&site, &["pr", "merge"][..], &[][..]),
        (&folder, &["pr", "merge", "9"], &[("GH_REPO", "acme/site")]),
    ] {
        let env = folder.env_by(&acts, args, given, &App::default());
        assert!(
            matches!(env, Err(ShimError::OnlyCo(_))),
            "{args:?}: {env:?}"
        );
    }
    let go_on: [&[&str]; 9] = [
        &["pr", "merge", engine, "--squash"],
        &["pr", "merge", "9"],
        &["pr", "merge", "9", "-R", "acme/site", "--disable-auto"],
        &["api", "-X", "PUT", "repos/acme/engine/pulls/9/merge"],
        &["api", "repos/acme/site/pulls/9/merge"],
        &[
            "api",
            "repos/acme/engine/merges",
            "-f",
            "base=main",
            "-f",
            "head=side",
        ],
        &["api", "-X", "PUT", "repos/acme/site/pulls/9/update-branch"],
        &["pr", "comment", "9", "-R", "acme/site", "-b", "x"],
        &["pr", "view", "9", "-R", "acme/site"],
    ];
    for args in go_on {
        let env = folder.env_by(&acts, args, &[], &App::default());
        assert!(env.is_ok(), "{args:?}: {:?}", env.err());
    }
}

/// GitHub reads the escapes of each step of a route, and an escaped slash as a part of its step. Breaks: read the escapes
/// before the steps; or leave them as they are.
#[test]
fn an_escaped_slash_stays_in_its_step_of_the_route() {
    let folder = GhFolder::new(Some("acme/engine"));
    let acts = acts("[act]\nonly_co_merges = ['acme/site']\n", true);
    for route in [
        "repos/acme/site/pulls/9%2Fx/merge",
        "repos/acme/site/pulls/9%2F..%2F..%2F..%2Fengine%2Fx/merge",
        "repos/acme/site/pulls/9.json/merge",
        "repos/acme/%73ite/pulls/9/m%65rge?of=x",
        "HTTPS://api.github.com/repos/acme/site/pulls/9/merge/",
    ] {
        let env =
            folder.env_by(&acts, &["api", "-X", "PUT", route], &[], &App::default());
        assert!(matches!(env, Err(ShimError::OnlyCo(_))), "{route}: {env:?}");
    }
}

/// GraphQL names a pull request by an id that tells no repository: the App's token opens the folder's alone, the owner's
/// login each. Breaks, each in turn: look at the words alone, not at a file or the standard input; read a body's bytes
/// without its escapes, or the route as it is written; or refuse every call of GraphQL.
#[test]
fn a_merge_by_graphql_is_refused_where_its_login_reaches_a_repository_of_co_alone() {
    let text = "[act]\nonly_co_merges = ['acme/site']\n";
    let sends = |merge: &str| {
        format!(
            "mutation {{ {merge}(input: {{pullRequestId: \"PR_9\"}}) {{ clientMutationId }} }}"
        )
    };
    for (folder, app, goes) in [
        ("acme/site", true, false),
        ("acme/engine", true, true),
        ("acme/engine", false, false),
    ] {
        let (mut folder, acts) = (GhFolder::new(Some(folder)), acts(text, app));
        for merge in [
            "mergePullRequest",
            "enablePullRequestAutoMerge",
            "enqueuePullRequest",
            "mergeBranch",
        ] {
            let query = sends(merge);
            fs::write(folder.dir.path().join("query"), &query).expect("a file");
            let field = format!("query={query}");
            let letter = format!("\\u{:04x}", merge.as_bytes()[0]);
            let body = format!(
                "{{\"query\": \"mutation {{ {letter}{}(input: {{}}) }}\"}}",
                &merge[1..]
            );
            fs::write(folder.dir.path().join("body"), &body).expect("a file");
            folder.input = body;
            let calls: [&[&str]; 7] = [
                &["api", "graphql", "-f", &field],
                &["api", "https://api.github.com/graphql", "-f", &field],
                &["api", "graphql", "-F", "query=@query"],
                &["api", "graphql", "--input", "body"],
                &["api", "graphql", "--input", "-"],
                &["api", "graphql?of=x", "-f", &field],
                &["api", "/%67raphQL/#x", "-f", &field],
            ];
            for args in calls {
                let env = folder.env_by(&acts, args, &[], &App::default());
                match goes {
                    true => assert!(env.is_ok(), "{args:?}: {:?}", env.err()),
                    false => assert!(
                        matches!(env, Err(ShimError::OnlyCo(_))),
                        "{args:?}: {env:?}"
                    ),
                }
            }
        }
        let field = format!("query={}", sends("addComment"));
        let other = folder.env_by(
            &acts,
            &["api", "graphql", "-f", &field],
            &[],
            &App::default(),
        );
        assert!(other.is_ok(), "{:?}", other.err());
    }
}

/// Break: let a write fall back to an account where the table can't be read, or let it stop a read.
#[test]
fn a_table_that_does_not_read_stops_each_write_and_no_read() {
    let folder = GhFolder::new(Some("Owner/Folder"));
    let acts = acts("[act]\nmerge = 'nobody'\n", true);
    let env = |args: &[&str]| folder.env_by(&acts, args, &[], &App::default());
    for args in [
        &["pr", "merge", "9"][..],
        &["pr", "create", "-t", "x", "-b", "x"],
    ] {
        assert!(matches!(env(args), Err(ShimError::Acts(_))), "{args:?}");
    }
    assert!(env(&["pr", "view", "9"]).is_ok());
}

/// Break: ask for the App's token where the company has none.
#[test]
fn without_an_app_every_write_runs_on_the_login_gh_holds() {
    let folder = GhFolder::new(Some("Owner/Folder"));
    let (none, app) = (acts("", false), App::default());
    let calls: [&[&str]; 4] = [
        &["pr", "create", "-t", "x", "-b", "x"],
        &["pr", "comment", "9", "-b", "x"],
        &["pr", "merge", "9"],
        &["pr", "review", "9", "--approve"],
    ];
    for args in calls {
        let env = folder
            .env_by(&none, args, &[], &app)
            .expect("an environment");
        assert_eq!(env.gh_token(), None, "{args:?}");
    }
    assert_eq!(app.asked.borrow().as_slice(), [] as [String; 0]);
}

/// gh ends at a `hosts.yml` that it cannot open, whatever token it has. Break: leave it the owner's folder of settings,
/// or ask it for the folder's repository on a login that is closed.
#[test]
fn a_closed_login_stops_no_write_of_the_app() {
    let folder = GhFolder::new(None);
    let home = tempfile::tempdir().expect("a home");
    let (login, given) = (
        home.path().join(".config/gh/hosts.yml"),
        home.path().display().to_string(),
    );
    fs::create_dir_all(home.path().join(".config/gh")).expect("a folder");
    fs::write(&login, "github.com:\n").expect("a login");
    folder.dir.path().init("main");
    let remote = ["remote", "add", "origin", "https://github.com/o/r.git"];
    folder.dir.path().run(&remote);
    let path = env::var("PATH").expect("a PATH");
    let given = [("HOME", given.as_str()), ("PATH", path.as_str())];
    let args = ["pr", "comment", "9", "--body", "b"];
    let settings = |env: &Env| env.0.get(OsStr::new("GH_CONFIG_DIR")).cloned();

    let why = folder
        .env(&args, &given, &App::default())
        .expect_err("gh names no repository");
    assert!(why.to_string().contains("no git remotes found"), "{why}");
    let named = [&args[..], &["-R", "o/r"]].concat();
    let open = folder
        .env(&named, &given, &App::default())
        .expect("an environment");
    assert_eq!(settings(&open), None);

    fs::set_permissions(&login, Permissions::from_mode(0o000)).expect("it closes");
    let closed = folder
        .env(&args, &given, &App::default())
        .expect("an environment");
    assert_eq!(settings(&closed), Some("/var/empty".into()));
    assert_eq!(closed.gh_token(), Some(OsStr::new("app-token-for-o/r")));
}

/// Breaks: leave a read that the daemon doesn't run without any login, or give it the App's while the owner's is open;
/// or give none for an account the App is not installed on, whose public repositories its token reads.
#[test]
fn a_closed_login_leaves_a_read_the_app_s() {
    let folder = GhFolder::new(Some("o/r"));
    let home = tempfile::tempdir().expect("a home");
    let login = home.path().join(".config/gh/hosts.yml");
    fs::create_dir_all(home.path().join(".config/gh")).expect("a folder");
    fs::write(&login, "github.com:\n").expect("a login");
    let name = home.path().display().to_string();
    let calls: [(&[&str], &str); 4] = [
        (&["release", "download", "v1", "-R", "o/r"], "reads-o"),
        (&["repo", "clone", "o/r", "folder"], "reads-o"),
        (&["search", "prs", "--owner", "ada", "oven"], "reads-ada"),
        (&["search", "code", "--owner=ada,o", "oven"], "reads-ada"),
    ];
    let elsewhere: [&[&str]; 5] = [
        &["api", "repos/ada/company/contents/README.md"],
        &["api", "repos/ada/company/commits/main"],
        &["pr", "diff", URL],
        &["run", "list", "-R", "ada/company"],
        &["search", "prs", "--owner", "ada", "oven"],
    ];
    for mode in [0o600, 0o000] {
        fs::set_permissions(&login, Permissions::from_mode(mode)).expect("the mode");
        for (args, reads) in calls {
            let env = folder.env(args, &[("HOME", &name)], &App::default());
            let env = env.unwrap_or_else(|e| panic!("{args:?}: {e}"));
            let given = (mode == 0).then_some(OsStr::new(reads));
            assert_eq!(env.gh_token(), given, "{mode:o} {args:?}");
        }
        for args in elsewhere {
            let env = folder.env(args, &[("HOME", &name)], &OnlyOn("o"));
            let env = env.unwrap_or_else(|e| panic!("{args:?}: {e}"));
            let given = (mode == 0).then_some(OsStr::new("reads-o"));
            assert_eq!(env.gh_token(), given, "{mode:o} {args:?}");
        }
    }
}

/// gh reads the branch's settings before its name. Breaks: hand on the name alone; or a name that gh takes for a number,
/// or that the daemon refuses.
#[test]
fn a_branch_names_its_pull_request_as_gh_has_it() {
    let folder = GhFolder::new(None);
    let at = folder.dir.path();
    at.init("main");
    at.run(&["remote", "add", "origin", "https://github.com/o/r.git"]);
    let path = env::var("PATH").expect("a PATH");
    let env = Env([(OsString::from("PATH"), OsString::from(path))].into());
    let (real, cwd) = (folder.gh.display().to_string(), at.display().to_string());
    let shim = Shim {
        real: &real,
        env: &env,
        cwd: &cwd,
        public: None,
        acts: &Acts::read(Path::new("no folder"), true),
    };
    for (merges, word) in [
        (None, Some("main")),
        (Some("refs/heads/main"), Some("main")),
        (Some("refs/pull/9/head"), Some("9")),
        (Some("refs/heads/another"), None),
    ] {
        if let Some(merges) = merges {
            at.run(&["config", "branch.main.merge", merges]);
        }
        let args = ["pr", "view"].map(str::to_owned);
        let read = shim
            .owners_read(&args)
            .expect("a call")
            .expect("a read of the owner's");
        let last = read.as_ref().ok().and_then(|read| read.args().pop());
        assert_eq!(last.as_deref(), word, "{merges:?}: {read:?}");
    }
    for branch in ["1234", "fix/#12"] {
        at.run(&["checkout", "--quiet", "-b", branch]);
        let args = ["pr", "view"].map(str::to_owned);
        let read = shim
            .owners_read(&args)
            .expect("a call")
            .expect("a read of the owner's");
        assert!(read.is_err(), "{branch}: {read:?}");
    }
}
