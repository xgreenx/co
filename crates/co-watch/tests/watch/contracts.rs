//! The guards that a change adds to its contracts, read from the indexes of its two sides for a clone that holds it.

use co_fixtures::github::APP_LOGIN;
use std::{
    fs,
    path::{
        Path,
        PathBuf,
    },
};

use co_callers::{
    Index,
    Shelf,
};
use co_core::{
    Build,
    Command,
    CommandRunner,
    Done,
    RunError,
    Sha,
    System,
};
use co_fixtures::{
    github::OWNER_LOGIN,
    store::{
        git,
        repository,
    },
    tasks::REPO,
};
use co_lints::LintRules;
use co_watch::lints::{
    Contracts,
    Given,
    LintAsk,
    NoClone,
    Whose,
};
use tempfile::TempDir;

/// A contract whose second line is its guard.
const END: &str = "one\ntwo\nthree\n";

/// A clone of [`REPO`], and the shelf with the indexes of its commits.
struct Case {
    /// What holds the clone and the shelf, and is no clone itself.
    folder: TempDir,
    clone: PathBuf,
    shelf: Shelf,
}

impl Case {
    fn open() -> Case {
        let folder = tempfile::tempdir().expect("a folder");
        let clone = folder.path().join("clone");
        repository(&clone);
        let url = format!("https://github.com/{REPO}.git");
        git(&clone, &["config", "remote.origin.url", &url]);
        // The address that the commits here carry.
        git(&clone, &["config", "user.email", "t@t"]);
        let repo = REPO.parse().expect("a repository");
        Case {
            shelf: Shelf::of(&folder.path().join("state"), &repo),
            folder,
            clone,
        }
    }

    /// Puts the default branch, as last fetched, at `main`.
    fn fetched(&self, main: &Sha) {
        let branch = "refs/remotes/origin/main";
        git(&self.clone, &["update-ref", branch, main.as_str()]);
        let head = "refs/remotes/origin/HEAD";
        git(&self.clone, &["symbolic-ref", head, branch]);
    }

    /// `text` committed as `file`, by `author` where it is somebody else: the commit.
    fn commit(&self, file: &str, text: &str, author: Option<&str>) -> Sha {
        fs::write(self.clone.join(file), text).expect("a file");
        git(&self.clone, &["add", file]);
        let author = author.map(|mail| format!("--author=Somebody <{mail}>"));
        let mut words = vec!["commit", "-q", "-m", file];
        words.extend(author.as_deref());
        git(&self.clone, &words);
        self.head()
    }

    fn head(&self) -> Sha {
        let head = git(&self.clone, &["rev-parse", "HEAD"]);
        head.trim().parse().expect("a commit")
    }

    /// Keeps an index of `commit` with `lints` beside those of Rust.
    fn keep(&self, commit: &Sha, lints: &str) {
        let index = format!(
            r#"{{"commit":"{commit}","items":[],
                "lints":{{"finds":[],"stored":[],"copies":[],"uncalled":[]{lints}}}}}"#
        );
        let index = Index::read(index.as_bytes()).expect("an index");
        self.shelf.keep(&index, None).expect("kept");
    }

    /// Keeps an index of `commit` in which the compiler read `End.sol` and found the guard `words` on its second line.
    fn guarded(&self, commit: &Sha, words: &str) {
        self.keep(
            commit,
            &format!(
                r#","contracts":{{"read":["End.sol"],"places":[]}},"guards":[{{"folder":"","file":"End.sol",
                    "line":2,"within":"End.end","words":"{words}","decides":"","off":{{"Statement":4}},
                    "word":"Random"}}]"#
            ),
        );
    }

    /// What `folder` is given of the change from `base` to `head`, by the settings `rules`.
    fn given(
        &self,
        folder: &Path,
        base: &Sha,
        head: &Sha,
        rules: &str,
    ) -> Result<Option<Given>, NoClone> {
        self.given_by(&System::default(), folder, (base, head), rules)
    }

    /// The same, by what `runner` answers for git.
    fn given_by(
        &self,
        runner: &dyn CommandRunner,
        folder: &Path,
        (base, head): (&Sha, &Sha),
        rules: &str,
    ) -> Result<Option<Given>, NoClone> {
        let build = tempfile::tempdir().expect("a folder");
        fs::write(build.path().join("lints.toml"), rules).expect("the settings");
        let rules = LintRules::of(&Build::at(build.path())).expect("they read");
        let contracts = Contracts {
            whose: Whose::ByClone,
            folder,
            shelf: &self.shelf,
            runner,
        };
        let change = LintAsk {
            repo: REPO.parse().expect("a repository"),
            base: base.clone(),
            head: head.clone(),
            pr: None,
        };
        contracts.given(&change, &rules)
    }

    /// Why the clone is given no guard of the change from `base` to `head`; none where it is given one.
    fn unread(&self, base: &Sha, head: &Sha) -> Option<String> {
        let given = self.given(&self.clone, base, head, "");
        let given = given.expect("a clone that holds it");
        let Given {
            unread, switched, ..
        } = given.expect("it touches a contract");
        assert_eq!(switched.is_empty(), unread.is_some());
        unread
    }
}

/// Breaks: read the base as it is now, not where the change left it; ask about a guard that stood there; read a change that
/// touches no contract; say that a build is on its way where one was, or the other way round; say nothing in a folder without the commits, or say it of a change without contracts; or read where
/// the settings ask nothing.
#[test]
fn the_guards_of_a_change_are_read_in_a_clone_that_holds_it() {
    let case = Case::open();
    case.commit("foundry.toml", "\n", None);
    let start = case.commit("End.sol", "one\n", None);
    case.fetched(&start);
    let head = case.commit("End.sol", END, None);
    let later = case.commit("notes.md", "a note\n", None);
    git(
        &case.clone,
        &["checkout", "-q", "-b", "base", start.as_str()],
    );
    let base = case.commit("End.sol", "another\n", None);
    let below = &case.clone.join("below");
    fs::create_dir(below).expect("a folder");
    let home = case.folder.path();
    for commit in [&base, &head] {
        case.guarded(commit, "revert()");
    }

    // Older versions made an index without the contracts.
    for (lints, why) in [
        (
            None,
            "no test ran without them yet: the change waits for its build, which takes a minute or two; run `co pr link` \
             again after it",
        ),
        (
            Some(""),
            "the compiler did not read the contracts on both sides of the change",
        ),
    ] {
        if let Some(lints) = lints {
            case.keep(&start, lints);
        }
        assert_eq!(case.unread(&base, &head), Some(why.to_string()));
    }
    case.keep(&start, r#","contracts":{"read":["End.sol"],"places":[]}"#);
    let given = case.given(below, &base, &head, "");
    let given = given.expect("a clone that holds it").expect("it is read");
    let clone = case.clone.canonicalize().expect("its folder");
    assert_eq!((given.clone, given.unread), (clone, None));
    let [project] = &given.switched[..] else {
        panic!("one project: {:?}", given.switched)
    };
    let finds = project.finds("a-lint", |_| true);
    let [found] = &finds[..] else {
        panic!("one guard: {finds:?}")
    };
    assert_eq!((found.file.as_str(), found.line), ("End.sol", 2));
    assert_eq!(found.key, "End.end: revert()");
    assert!(project.files["End.sol"].contains("(1)) two"));

    let nothing = |base: &Sha, head: &Sha, rules: &str| {
        let given = case.given(below, base, head, rules);
        given.expect("a clone that holds it").is_none()
    };
    assert!(nothing(&head, &later, ""));
    assert!(nothing(&base, &head, "asked = false\n"));
    let outside = case.given(home, &base, &head, "asked = false\n");
    assert!(outside.expect("nothing is asked").is_none());

    // Git quotes such a name where it ends none with a zero byte.
    let odd = case.commit("Schl\u{fc}ssel \"1\".sol", END, None);
    let given = case.given(below, &base, &odd, "");
    assert!(given.expect("a clone that holds it").is_some());

    let elsewhere: Sha = "1".repeat(40).parse().expect("a commit");
    for (folder, base) in [(home, &base), (below.as_path(), &elsewhere)] {
        assert!(matches!(case.given(folder, base, &head, ""), Err(NoClone)));
    }
}

/// Breaks: give the guards of a change that holds somebody else's commit, or goes into one, so that its tests run; pass over
/// one that the default branch holds; or give them in a clone that can't tell what that branch holds.
#[test]
fn no_guard_is_given_of_what_others_wrote_before_the_default_branch_holds_it() {
    let case = Case::open();
    let main = case.commit("foundry.toml", "\n", None);
    case.fetched(&main);
    case.keep(&main, r#","contracts":{"read":[],"places":[]}"#);
    let says = |why: Option<String>, words: &str| {
        let why = why.expect("it is not read");
        assert!(why.contains("no test runs without them"), "{why}");
        assert!(why.contains(words), "{why}");
    };

    let by_github = |login: &str| format!("1+{login}@users.noreply.github.com");
    for (mail, is_ours) in [
        (by_github("grace"), false),
        ("grace@example.com".to_owned(), false),
        ("t@t".to_owned(), true),
        (by_github(OWNER_LOGIN), true),
        (by_github(APP_LOGIN), true),
    ] {
        git(&case.clone, &["checkout", "-q", "--detach", main.as_str()]);
        let theirs = case.commit("End.sol", END, Some(&mail));
        let after = case.commit("End.sol", "one\ntwo\nfour\n", None);
        case.guarded(&theirs, "revert()");
        case.guarded(&after, "revert(4)");
        // In the change itself, then in what it goes into alone.
        for (base, head) in [(&main, &theirs), (&theirs, &after)] {
            let why = case.unread(base, head);
            assert_eq!(why.is_none(), is_ours, "{mail}: {why:?}");
            if !is_ours {
                says(why, "a commit of somebody outside the company");
            }
        }
        case.fetched(&theirs);
        assert_eq!(case.unread(&theirs, &after), None, "{mail}");
        case.fetched(&main);
    }

    let ours = case.head();
    assert_eq!(case.unread(&main, &ours), None);
    git(
        &case.clone,
        &["symbolic-ref", "-d", "refs/remotes/origin/HEAD"],
    );
    says(case.unread(&main, &ours), "git remote set-head origin");
    let other = "https://github.com/grace/menu.git";
    git(&case.clone, &["config", "remote.origin.url", other]);
    says(case.unread(&main, &ours), "is not the request's repository");
}

/// git, ended by a signal wherever it is asked where two commits part.
struct Ended;

impl CommandRunner for Ended {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        let done = System::default().run(command)?;
        match command.argv().iter().any(|word| word == "merge-base") {
            true => Ok(Done {
                code: None,
                signal: Some(9),
                stdout: Vec::new(),
                ..done
            }),
            false => Ok(done),
        }
    }
}

/// git, whose calls with this word tell more than their reader holds.
struct Endless(&'static str);

impl CommandRunner for Endless {
    fn run(&self, command: &Command) -> Result<Done, RunError> {
        match command.argv().iter().any(|word| word == self.0) {
            true => Err(RunError::TooMuch {
                what: "the contracts",
                most: 1,
            }),
            false => System::default().run(command),
        }
    }
}

/// Breaks: look again and again at commits that hold too much, whichever call tells it; or drop a change for a git that only
/// failed, or for an index that may still come.
#[test]
fn a_change_that_holds_too_much_is_over_and_one_whose_git_failed_waits() {
    let case = Case::open();
    case.commit("foundry.toml", "\n", None);
    let main = case.commit("End.sol", "one\nthree\n", None);
    let head = case.commit("End.sol", END, None);
    case.fetched(&main);
    case.guarded(&main, "old()");
    case.guarded(&head, "revert()");
    let later = case.commit("End.sol", "one\ntwo\nthree\nfour\n", None);
    let waits_at = |runner: &dyn CommandRunner, head: &Sha| {
        let given = case.given_by(runner, &case.clone, (&main, head), "");
        let given = given.expect("the clone holds it").expect("what failed");
        (given.unread.is_some(), given.waits)
    };
    let waits = |runner: &dyn CommandRunner| waits_at(runner, &head);
    for call in ["diff", "ls-tree"] {
        assert_eq!(waits(&Endless(call)), (true, false), "{call}");
    }
    assert_eq!(waits(&Ended), (true, true));
    let unbuilt = waits_at(&System::default(), &later);
    assert_eq!(unbuilt, (true, true), "nobody read it yet");
}

/// Breaks: read a git that fails as a clone that lacks the change's commits.
#[test]
fn a_git_that_fails_is_no_clone_without_the_commits() {
    let case = Case::open();
    let main = case.commit("foundry.toml", "\n", None);
    let head = case.commit("End.sol", END, None);
    let given = case.given_by(&Ended, &case.clone, (&main, &head), "");
    let given = given.expect("the clone holds it").expect("what failed");
    let why = given.unread.expect("a reason");
    assert!(why.contains("git exited"), "{why}");
}
