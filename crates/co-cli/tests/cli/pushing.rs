//! A reviewed push between two local repositories: the commit is fetched from the author's clone, shown from where
//! the branch stands, and pushed as a fast-forward, then read back.

use std::{
    fs,
    io::{
        BufRead as _,
        BufReader,
        Write as _,
    },
    net::TcpListener,
    path::{
        Path,
        PathBuf,
    },
    thread,
};

use clap::Parser;

use co_cli::{
    Company,
    cmd::company::{
        Landing,
        PushArgs,
        Pushing,
    },
};
use co_core::{
    Build,
    Env,
    Sha,
    Subject,
    SystemClock,
};
use co_fixtures::{
    github::{
        FakeGitHub,
        REPO,
        TRUNK,
    },
    store::git,
};
use co_github::FetchLogin;
use co_review::push::Shown;
use tempfile::TempDir;

/// A repository that stands for GitHub, with `main` of one commit, and the author's clone of it.
struct Pair {
    root: TempDir,
}

impl Pair {
    fn new() -> Pair {
        let pair = Pair {
            root: TempDir::new().expect("a folder"),
        };
        git(
            pair.root.path(),
            &["init", "-q", "--bare", "-b", "main", "remote"],
        );
        git(pair.root.path(), &["clone", "-q", "remote", "clone"]);
        pair.commit("README", "a\n");
        git(&pair.clone(), &["push", "-q", "origin", "HEAD:main"]);
        pair
    }

    fn remote(&self) -> PathBuf {
        self.root.path().join("remote")
    }

    fn clone(&self) -> PathBuf {
        self.root.path().join("clone")
    }

    /// Writes `text` to `path` in the clone and commits it; the commit.
    fn commit(&self, path: &str, text: &str) -> Sha {
        let file = self.clone().join(path);
        fs::create_dir_all(file.parent().expect("a folder")).expect("its folder");
        fs::write(&file, text).expect("the file");
        git(&self.clone(), &["add", "-A"]);
        git(&self.clone(), &["commit", "-q", "-m", path]);
        self.at(&self.clone(), "HEAD")
    }

    /// The commit `rev` names in `repo`.
    fn at(&self, repo: &Path, rev: &str) -> Sha {
        git(repo, &["rev-parse", rev])
            .trim()
            .parse()
            .expect("a commit")
    }

    /// The commit `branch` of the stand-in for GitHub holds; none without it.
    fn tip(&self, branch: &str) -> Option<String> {
        let told = git(
            &self.remote(),
            &["ls-remote", ".", &format!("refs/heads/{branch}")],
        );
        told.split_whitespace().next().map(str::to_owned)
    }

    /// The stand-in's repository with `sha` of the clone's `fix` fetched, and what it shows.
    fn show(&self, sha: &Sha) -> Result<(Pushing, Option<Shown>), String> {
        let pushing =
            Pushing::new(self.remote().display().to_string(), &FetchLogin::Nobody)
                .map_err(|e| e.to_string())?;
        let landing = Landing {
            from: &self.clone(),
            branch: "fix",
            trunk: "main",
            sha,
        };
        let shown = pushing.show(&landing).map_err(|e| e.to_string())?;
        Ok((pushing, shown))
    }
}

/// Break: show from main's tip, or leave out the read-back.
#[test]
fn a_new_branch_is_shown_from_where_it_leaves_main_then_pushed_and_read_back() {
    let pair = Pair::new();
    git(&pair.clone(), &["switch", "-q", "-c", "fix"]);
    let sha = pair.commit(".github/workflows/ci.yml", "# checks\n");
    let (pushing, shown) = pair.show(&sha).expect("shown");
    let shown = shown.expect("a change");
    assert_eq!(shown.base, pair.at(&pair.remote(), "main"));
    assert!(shown.diff.contains("+# checks"), "{}", shown.diff);
    assert_eq!(pair.tip("fix"), None);
    pushing.push("fix", &sha).expect("pushed");
    assert_eq!(pair.tip("fix"), Some(sha.to_string()));
    assert_eq!(pair.show(&sha).expect("read").1, None);
}

/// Break: leave the ids to git, which shortens them by the number of objects at hand: the digest of one change differs.
#[test]
fn a_shown_change_names_its_files_by_their_whole_ids() {
    let pair = Pair::new();
    git(&pair.clone(), &["switch", "-q", "-c", "fix"]);
    let workflow = ".github/workflows/ci.yml";
    let ids = ["on: push\n", "on: pull_request\n"].map(|text| {
        let sha = pair.commit(workflow, text);
        pair.at(&pair.clone(), &format!("{sha}:{workflow}"))
    });
    let sha = pair.at(&pair.clone(), "HEAD");
    let shown = pair.show(&sha).expect("shown").1.expect("a change");
    let [first, last] = ids;
    let none = "0".repeat(40);
    assert!(
        shown.diff.contains(&format!("index {none}..{last}")),
        "{}",
        shown.diff
    );
    assert!(
        shown.between.contains(&format!("index {first}..{last}")),
        "{}",
        shown.between
    );
}

/// Break: ask only the commits that the branch holds where it leaves main, and it is refused once main moved.
#[test]
fn a_new_branch_is_shown_from_where_it_left_main_once_main_moved() {
    let pair = Pair::new();
    let left = pair.at(&pair.remote(), "main");
    git(&pair.clone(), &["switch", "-q", "-c", "fix"]);
    let sha = pair.commit("a", "1\n");
    git(&pair.clone(), &["switch", "-q", "main"]);
    pair.commit("b", "2\n");
    git(&pair.clone(), &["push", "-q", "origin", "main"]);
    let (_, shown) = pair.show(&sha).expect("shown");
    let shown = shown.expect("a change");
    assert_eq!((shown.base, shown.names), (left, vec!["a".to_owned()]));
}

/// Break: take main's tip for the start where the two share no commit.
#[test]
fn a_branch_that_shares_no_commit_with_main_is_refused() {
    let pair = Pair::new();
    git(&pair.clone(), &["switch", "-q", "--orphan", "fix"]);
    let sha = pair.commit("a", "1\n");
    let refused = pair.show(&sha).map(|_| ()).expect_err("no start");
    assert!(refused.contains("shares no commit with main"), "{refused}");
}

/// Break: push with `+`, or leave out the check of the branch's commit.
#[test]
fn a_push_lands_only_as_a_fast_forward() {
    let pair = Pair::new();
    git(&pair.clone(), &["switch", "-q", "-c", "fix"]);
    pair.commit("a", "1\n");
    git(&pair.clone(), &["push", "-q", "origin", "fix"]);
    git(&pair.clone(), &["reset", "-q", "--hard", "main"]);
    let sha = pair.commit("b", "2\n");
    let refused = pair.show(&sha).map(|_| ()).expect_err("no fast-forward");
    assert!(
        refused.contains("lands only as a fast-forward"),
        "{refused}"
    );
}

/// Break: let git follow renames.
#[test]
fn a_file_moved_under_github_shows_each_of_its_lines_and_both_names() {
    let pair = Pair::new();
    pair.commit("ci.yml", "on: push\n");
    git(&pair.clone(), &["push", "-q", "origin", "HEAD:main"]);
    git(&pair.clone(), &["switch", "-q", "-c", "fix"]);
    fs::create_dir_all(pair.clone().join(".github/workflows")).expect("the folder");
    git(&pair.clone(), &["mv", "ci.yml", ".github/workflows/ci.yml"]);
    git(&pair.clone(), &["commit", "-q", "-m", "move"]);
    let sha = pair.at(&pair.clone(), "HEAD");
    let shown = pair.show(&sha).expect("shown").1.expect("a change");
    assert!(shown.diff.contains("+on: push"), "{}", shown.diff);
    assert_eq!(shown.files(), [".github/workflows/ci.yml", "ci.yml"]);
}

/// Break: hand the clone's name to git as it is given.
#[test]
fn a_clone_is_named_by_its_folder() {
    let pair = Pair::new();
    let sha = pair.at(&pair.clone(), "HEAD");
    let pushing = Pushing::new(pair.remote().display().to_string(), &FetchLogin::Nobody)
        .expect("a repository");
    let landing = Landing {
        from: Path::new("--upload-pack=touch x"),
        branch: "fix",
        trunk: "main",
        sha: &sha,
    };
    let refused = pushing
        .show(&landing)
        .map(|_| ())
        .expect_err("no folder")
        .to_string();
    assert!(refused.ends_with("is no folder."), "{refused}");
}

/// Break: take the files from the diff's text, where git quotes a name with a letter outside ASCII or a quote and a
/// space ends a name.
#[test]
fn each_file_keeps_its_name_as_git_holds_it() {
    for name in ["é.yml", "a\"b.yml", "a b.yml"] {
        let pair = Pair::new();
        git(&pair.clone(), &["switch", "-q", "-c", "fix"]);
        let path = format!(".github/workflows/{name}");
        let sha = pair.commit(&path, "on: push\n");
        let shown = pair.show(&sha).expect("shown").1.expect("a change");
        assert_eq!(shown.files(), [path.as_str()]);
    }
}

/// Each commit's own change of a workflow that several commits touch is shown: the diff of the two ends holds its last
/// version alone. Break: show the two ends alone, or leave the commits out.
#[test]
fn each_commit_s_change_of_a_workflow_several_touch_is_shown() {
    let pair = Pair::new();
    let path = ".github/workflows/ci.yml";
    pair.commit(path, "on: push\njobs:\n");
    git(&pair.clone(), &["push", "-q", "origin", "HEAD:main"]);
    git(&pair.clone(), &["switch", "-q", "-c", "fix"]);
    pair.commit(path, "on: push\njobs:\n  evil: {}\n");
    pair.commit(path, "on: push\n# note\njobs:\n");
    let sha = pair.commit("a", "1\n");
    let shown = pair.show(&sha).expect("shown").1.expect("a change");
    assert!(!shown.diff.contains("evil"), "{}", shown.diff);
    assert!(shown.between.contains("+  evil: {}"), "{}", shown.between);
    assert!(shown.between.contains("-  evil: {}"), "{}", shown.between);
    assert!(
        !shown.between.contains("diff --git a/a "),
        "{}",
        shown.between
    );
    assert_eq!(shown.commits.len(), 3, "{:?}", shown.commits);
}

/// A workflow that a commit in between adds and a later one takes away is in no line of the diff: each commit's own
/// change of it is shown. Break: take the files from the two ends alone.
#[test]
fn a_workflow_that_a_commit_in_between_adds_and_takes_away_is_shown() {
    let pair = Pair::new();
    git(&pair.clone(), &["switch", "-q", "-c", "fix"]);
    pair.commit(".github/workflows/ci.yml", "run: evil\n");
    git(&pair.clone(), &["rm", "-q", ".github/workflows/ci.yml"]);
    git(&pair.clone(), &["commit", "-q", "-m", "away"]);
    let sha = pair.commit("a", "1\n");
    let shown = pair.show(&sha).expect("shown").1.expect("a change");
    assert_eq!(shown.files(), [".github/workflows/ci.yml", "a"]);
    assert!(shown.between.contains("+run: evil"), "{}", shown.between);
}

/// A merge that takes a workflow back to the version its side held is in no commit's list. Break: names from the log
/// alone.
#[test]
fn a_workflow_that_a_merge_takes_back_to_an_older_version_is_named() {
    let pair = Pair::new();
    let wider = pair.commit(".github/workflows/ci.yml", "permissions: write-all\n");
    git(&pair.clone(), &["push", "-q", "origin", "HEAD:main"]);
    git(&pair.clone(), &["switch", "-q", "-c", "fix"]);
    pair.commit("x", "1\n");
    git(&pair.clone(), &["switch", "-q", "main"]);
    pair.commit(".github/workflows/ci.yml", "permissions: read-all\n");
    git(&pair.clone(), &["push", "-q", "origin", "HEAD:main"]);
    git(&pair.clone(), &["switch", "-q", "fix"]);
    git(&pair.clone(), &["merge", "-q", "--no-commit", "main"]);
    git(
        &pair.clone(),
        &[
            "checkout",
            &wider.to_string(),
            "--",
            ".github/workflows/ci.yml",
        ],
    );
    git(&pair.clone(), &["commit", "-q", "-m", "merge"]);
    let sha = pair.at(&pair.clone(), "HEAD");
    let shown = pair.show(&sha).expect("shown").1.expect("a change");
    assert_eq!(shown.files(), [".github/workflows/ci.yml", "x"]);
}

/// Before anything is fetched, a push is refused on a copy of the store, on the default branch, on a guarded one and on the store's own,
/// which GitHub does not guard. Break: leave out one of the four.
#[test]
fn a_push_is_refused_on_a_copy_the_default_branch_or_a_guarded_one() {
    let folder = TempDir::new().expect("a folder");
    let mut github = FakeGitHub::new();
    github.guarded.insert("release".to_owned());
    let trunk = |copy: bool, branch: &str| {
        let vars =
            copy.then(|| ("CO_STORE".into(), folder.path().as_os_str().to_owned()));
        let env = Env(vars.into_iter().collect());
        let place = Company::new(&env, Build::at(folder.path()), SystemClock);
        let Ok(Subject::Push(push)) = format!("push:{REPO}@{branch}").parse::<Subject>()
        else {
            panic!("no push onto {branch}")
        };
        PushArgs::trunk(&place, &push, &github).map_err(|e| e.to_string())
    };
    assert_eq!(trunk(false, "fix"), Ok(TRUNK.to_owned()));
    let copied = trunk(true, "fix").expect_err("a copy");
    assert!(copied.contains("never a CO_STORE folder"), "{copied}");
    for branch in [TRUNK, "release"] {
        let refused = trunk(false, branch).expect_err("no push there");
        assert!(
            refused.contains("never lands on the default branch or a guarded one"),
            "{refused}"
        );
    }
    let stores = trunk(false, "tasks").expect_err("the store's branch");
    assert!(stores.contains("`co` alone writes there"), "{stores}");
}

/// The options of `co pr push`, as they are typed.
#[derive(Debug, Parser)]
struct Typed {
    #[command(flatten)]
    push: PushArgs,
}

/// Whoever only looks at a change signs in as the App, and who pushes it by gh's own login. Breaks: ask gh for both, and a
/// member's look at a private repository ends at a login that is closed to it; or push as the App.
#[test]
fn a_look_signs_in_as_the_app_and_a_push_by_gh() {
    let signs_in = |build: &Build, seen: &[&str]| {
        let push = format!("push:{REPO}@fix");
        let sha = "1".repeat(40);
        let typed = ["push", &push, "--sha", &sha, "--from", "."];
        let typed = Typed::try_parse_from(typed.iter().chain(seen)).expect("a push");
        match typed.push.signs_in(build) {
            FetchLogin::Helper(helper) => helper,
            FetchLogin::Nobody => panic!("nobody signs in"),
        }
    };
    let build = Build::compiled();
    let look = signs_in(&build, &[]);
    assert!(look.ends_with("/bin/gh-app\" git-credential"), "{look}");
    let gh = "!gh auth git-credential";
    assert_eq!(signs_in(&build, &["--seen", "0123"]), gh);
    let folder = TempDir::new().expect("a folder");
    assert_eq!(
        signs_in(&Build::at(folder.path()), &[]),
        gh,
        "without an App"
    );
}

/// git asks the one who signs in, and names the repository. Breaks: leave the helper out of the repository's settings; or
/// leave out `useHttpPath`, without which the App's helper is told no repository and gives nothing.
#[test]
fn a_private_repository_is_read_with_the_login_that_was_given() {
    let pair = Pair::new();
    let sha = pair.at(&pair.clone(), "HEAD");
    let server = TcpListener::bind("127.0.0.1:0").expect("a port");
    let port = server.local_addr().expect("its address").port();
    thread::spawn(move || {
        for stream in server.incoming() {
            let mut stream = stream.expect("a connection");
            let lines = BufReader::new(&stream).lines();
            let ended =
                |line: &Result<String, _>| line.as_ref().is_ok_and(String::is_empty);
            lines.take_while(|line| !ended(line)).for_each(drop);
            let closed = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"x\"\r\n\
                          Content-Length: 0\r\nConnection: close\r\n\r\n";
            stream.write_all(closed.as_bytes()).expect("an answer");
        }
    });
    let asked = pair.root.path().join("asked");
    let helper = format!("!f() {{ cat >> '{}'; }}; f", asked.display());
    let address = format!("http://127.0.0.1:{port}/ada/company.git");
    let pushing =
        Pushing::new(address, &FetchLogin::Helper(helper)).expect("a repository");
    let landing = Landing {
        from: &pair.clone(),
        branch: "main",
        trunk: "main",
        sha: &sha,
    };
    assert!(pushing.show(&landing).is_err(), "nobody was let in");
    let asked = fs::read_to_string(asked).expect("the helper was asked");
    assert!(asked.contains("path=ada/company.git\n"), "{asked}");
}
