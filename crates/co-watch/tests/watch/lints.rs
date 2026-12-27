//! What the lint says of a request's change, and which author hears of it, over a repository whose Rust code lies in a
//! folder of its own.

use std::{
    collections::BTreeSet,
    fs,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicBool,
            Ordering,
        },
    },
    time::Duration,
};

use co_callers::{
    Index,
    Missing,
    Shelf,
};
use co_core::{
    Build,
    Done,
    PrState,
    Repo,
    RunError,
    Sha,
    daemon::Serves as _,
};
use co_fixtures::{
    github::{
        FakeGitHub,
        Repo as _,
        TRUNK,
    },
    tasks::{
        REPO,
        URL,
        commit_id,
    },
};
use co_github::{
    Copies,
    FetchLogin,
    Mirrors,
    PullRequest,
    Source,
};
use co_lints::{
    Answers,
    LintRules,
    Linted,
    Reader,
    Sides,
};
use co_messages::members::KeptStaff;
use co_watch::{
    callersindex::{
        Reviewed,
        UnderReview,
    },
    duty::{
        Duty as _,
        Tell,
    },
    lints::{
        LintAsk,
        Linter,
        Lints,
        LintsTold,
    },
};
use jiff::Timestamp;

use crate::duties::Desk;

/// Reads the files in this process, as a process of a [`Reader`] does in its own.
struct Here;

impl Answers for Here {
    fn answer(&self, files: Vec<u8>) -> Result<Done, RunError> {
        let mut stdout = Vec::new();
        Sides::answer(files.as_slice(), &mut stdout).expect("the files read");
        Ok(Done {
            program: "here".to_owned(),
            code: Some(0),
            signal: None,
            stdout,
            stderr: Vec::new(),
        })
    }
}

/// The requests under review; none while they are not known.
/// Reads the change at once, then runs past its time on the comparison with the repository.
#[derive(Default)]
struct SlowOverTree(AtomicBool);

impl Answers for SlowOverTree {
    fn answer(&self, files: Vec<u8>) -> Result<Done, RunError> {
        if self.0.swap(true, Ordering::SeqCst) {
            return Err(RunError::Timeout {
                program: "slow".to_owned(),
                deadline: Duration::from_secs(30),
            });
        }
        Here.answer(files)
    }
}

#[derive(Default)]
struct Open(Mutex<Option<Vec<UnderReview>>>);

impl Reviewed for Open {
    fn repositories(&self) -> BTreeSet<Repo> {
        [REPO.parse().expect("a repository")].into()
    }

    fn under_review(&self, _: &Repo) -> Option<Vec<UnderReview>> {
        self.0.lock().expect("the requests").clone()
    }
}

/// The staffed task, whose developer wrote PR 9, and the repository of it as GitHub serves it.
struct Case {
    desk: Desk,
    base: Sha,
    open: Arc<Open>,
    told: LintsTold,
    build: Build,
}

/// A function in an index.
struct Indexed {
    name: &'static str,
    first: u32,
    last: u32,
    /// The line on which the first function of the index calls it.
    called_on: Option<u32>,
}

impl Case {
    fn new() -> Case {
        let desk = Desk::planned(&[]);
        let mut case = Case {
            desk,
            base: commit_id("b"),
            open: Arc::default(),
            told: LintsTold::default(),
            build: Build::compiled(),
        };
        fs::create_dir_all(case.origin()).expect("the repository");
        case.origin().init(TRUNK);
        case.write("onchain/program/src/lib.rs", "pub fn old(row: &Row) {}\n");
        case.write("README.md", "one\n");
        case.base = commit_id(&case.origin().commit_all("start"));
        case.indexed(&[]);
        case
    }

    fn root(&self) -> PathBuf {
        self.desk.tasks.root().join("lints")
    }

    fn origin(&self) -> PathBuf {
        self.root().join("origin").join(format!("{REPO}.git"))
    }

    fn write(&self, path: &str, text: &str) {
        let at = self.origin().join(path);
        fs::create_dir_all(at.parent().expect("a parent")).expect("a folder");
        fs::write(at, text).expect("a file");
    }

    /// A commit of `text` in the file at `path`, which is under review from now on.
    fn push(&self, path: &str, text: &str) -> Sha {
        self.write(path, text);
        let head = commit_id(&self.origin().commit_all("a change"));
        *self.open.0.lock().expect("the requests") = Some(vec![UnderReview {
            pr: URL.parse().expect("a pull request"),
            head: head.clone(),
            base: TRUNK.to_owned(),
            ours: true,
        }]);
        head
    }

    fn state(&self) -> PathBuf {
        self.root().join("state")
    }

    /// Keeps an index of the base that holds `items` of `src/main.rs` alone.
    fn indexed(&self, items: &[Indexed]) {
        let items: Vec<String> = items
            .iter()
            .map(|Indexed { name, first, last, called_on }| {
                let caller = called_on
                    .map(|line| format!(r#"{{"by":0,"line":{line},"how":"Named"}}"#));
                let entry = if *name == "main" { r#"["command","shop"]"# } else { "null" };
                format!(
                    r#"{{"name":"{name}","at":{{"file":"src/main.rs","line":{first}}},"first":{first},"last":{last},"is_type":false,"test":false,"entry":{entry},"tested":false,"callers":[{}]}}"#,
                    caller.unwrap_or_default()
                )
            })
            .collect();
        let text = format!(
            r#"{{"commit":"{}","items":[{}],"traits":[],"used":[""],"test_modules":[]}}"#,
            self.base,
            items.join(",")
        );
        let index = Index::read(text.as_bytes()).expect("an index");
        let repo = REPO.parse().expect("a repository");
        Shelf::of(&self.state(), &repo).keep(&index).expect("kept");
    }

    fn linter(&self) -> Linter {
        Linter {
            copies: Arc::new(Copies::of(Mirrors {
                folder: self.root().join("copies"),
                source: Source {
                    address: format!("file://{}/", self.root().join("origin").display()),
                    protocol: "file",
                    login: FetchLogin::Nobody,
                },
            })),
            reader: Reader(Arc::new(Here)),
            state: self.state(),
            build: self.build.clone(),
        }
    }

    fn says(&self, head: &Sha) -> Linted {
        self.said_by(&self.linter(), head)
    }

    fn said_by(&self, linter: &Linter, head: &Sha) -> Linted {
        let ask = LintAsk {
            repo: REPO.parse().expect("a repository"),
            base: self.base.clone(),
            head: head.clone(),
        };
        linter.serve(ask).expect("the lint reads it")
    }

    /// What it refuses by the settings.
    fn refused(&self, linted: &Linted) -> Option<String> {
        let rules = LintRules::of(&self.build).expect("the settings");
        linted.refused(&rules)
    }

    /// One pass, where GitHub tells the request at `head` and where it left its base; the duty starts anew for it.
    fn pass(&mut self, head: &Sha) -> (Vec<Tell>, bool) {
        let mut github = FakeGitHub::default();
        github.add(URL, head.as_str(), &[]);
        github.prs.get_mut(URL).expect("the request").base_sha = Some(self.base.clone());
        let mut duty = Lints {
            github: Arc::new(github),
            linter: self.linter(),
            reviewed: Arc::clone(&self.open) as Arc<dyn Reviewed>,
            staff: Arc::new(KeptStaff::of(Arc::clone(self.desk.store.reading()))),
            unread: false,
        };
        let tells = duty
            .pass(&mut self.told, Timestamp::UNIX_EPOCH)
            .expect("a pass");
        (tells, duty.unread)
    }
}

/// Breaks: look only below a `Cargo.toml` or `src` in the root; or compare with the base's own commit in place of nothing.
#[test]
fn a_change_is_read_wherever_its_rust_lies() {
    let case = Case::new();
    let text = "pub fn old(row: &Row) {}\npub fn next(row: &Row) {}\n";
    let head = case.push("onchain/program/src/lib.rs", text);
    let refused = case.refused(&case.says(&head)).expect("it is refused");
    assert!(
        refused.starts_with("- onchain/program/src/lib.rs:2: fn next belongs on Row: "),
        "{refused}"
    );
    assert_eq!(refused.lines().count(), 1, "{refused}");
}

/// Breaks: read every file as Rust; or refuse for a file that does not read.
#[test]
fn a_change_without_rust_says_nothing_and_a_file_that_does_not_read_refuses_nothing() {
    let case = Case::new();
    let linted = case.says(&case.push("README.md", "fn (\n"));
    assert!(
        linted.finds.is_empty() && linted.unread.is_empty(),
        "{linted:?}"
    );
    let linted = case.says(&case.push("onchain/new.rs", "fn (\n"));
    assert_eq!(case.refused(&linted), None);
    assert!(
        linted
            .unread()
            .is_some_and(|unread| unread.contains("onchain/new.rs does not read")),
        "{linted:?}"
    );
}

/// Breaks: hand the lints the changed files alone; run them where nobody is asked; or leave out that they looked, and an answer to them ends.
#[test]
fn a_change_is_compared_with_the_files_that_it_does_not_touch() {
    let mut case = Case::new();
    let block = |name: &str| {
        let lines = (0..9).map(|n| format!("    total += price(rows[{n}], {n}) * 2;\n"));
        format!("const {name}: u8 = {{\n{}}};\n", lines.collect::<String>())
    };
    case.base = case.push("onchain/there.rs", &block("THERE"));
    let head = case.push("onchain/here.rs", &block("HERE"));
    assert_eq!(case.says(&head).finds, [], "nobody is asked");

    let build = case.root().join("build");
    fs::create_dir_all(&build).expect("a folder");
    fs::write(build.join("lints.toml"), "").expect("the settings");
    let asks = Linter {
        build: Build::at(build),
        ..case.linter()
    };
    let linted = case.said_by(&asks, &head);
    let finds: Vec<String> = linted.finds.iter().map(ToString::to_string).collect();
    let [find] = finds.as_slice() else {
        panic!("one place: {linted:?}")
    };
    assert!(
        find.starts_with("onchain/here.rs:") && find.contains("onchain/there.rs:"),
        "{find}"
    );
    assert!(
        linted
            .read
            .iter()
            .any(|lint| lint.as_str() == "copied-block"),
        "{linted:?}"
    );
}

/// A block that stands in a file whose path has other than ASCII letters, which git quotes in a list of lines. Breaks: read
/// the paths of the repository one a line.
#[test]
fn a_file_whose_path_is_not_ascii_is_compared_with_the_change() {
    let mut case = Case::new();
    let block = |name: &str| {
        let lines = (0..9).map(|n| format!("    total += price(rows[{n}], {n}) * 2;\n"));
        format!("const {name}: u8 = {{\n{}}};\n", lines.collect::<String>())
    };
    case.base = case.push("onchain/café menu.rs", &block("THERE"));
    let head = case.push("onchain/here.rs", &block("HERE"));
    let build = case.root().join("build");
    fs::create_dir_all(&build).expect("a folder");
    fs::write(build.join("lints.toml"), "").expect("the settings");
    let asks = Linter {
        build: Build::at(build),
        ..case.linter()
    };
    let linted = case.said_by(&asks, &head);
    let finds: Vec<String> = linted.finds.iter().map(ToString::to_string).collect();
    let [find] = finds.as_slice() else {
        panic!("one place: {linted:?}")
    };
    assert!(find.contains("onchain/café menu.rs:"), "{find}");
}

/// A comparison with the repository that runs past its time is said, and counts as one that looked, as it would at each
/// ask again. Breaks: leave its lints out of those that looked, so that an approve waits for them.
#[test]
fn a_comparison_past_its_time_is_said_and_holds_no_approve() {
    let mut case = Case::new();
    case.base = case.push("onchain/there.rs", "const THERE: u8 = 1;\n");
    let head = case.push("onchain/here.rs", "const HERE: u8 = 2;\n");
    let build = case.root().join("build");
    fs::create_dir_all(&build).expect("a folder");
    fs::write(build.join("lints.toml"), "").expect("the settings");
    let slow = Linter {
        build: Build::at(build),
        reader: Reader(Arc::new(SlowOverTree::default())),
        ..case.linter()
    };
    let linted = case.said_by(&slow, &head);
    let [unread] = linted.unread.as_slice() else {
        panic!("one line: {linted:?}")
    };
    assert!(
        unread.starts_with("the repository was not compared with the change: ")
            && unread.contains("ran past"),
        "{unread}"
    );
    assert!(
        linted
            .read
            .iter()
            .any(|lint| lint.as_str() == "copied-block"),
        "{linted:?}"
    );
}

/// Breaks: read a file of any length; read a whole repository of any size; or leave out without a word what was not read.
#[test]
fn what_is_too_large_is_not_read_and_said() {
    let mut case = Case::new();
    let build = case.root().join("build");
    fs::create_dir_all(&build).expect("a folder");
    fs::write(build.join("lints.toml"), "").expect("the settings");
    let asks = Linter {
        build: Build::at(build),
        ..case.linter()
    };
    let mebibyte = " ".repeat(1024 * 1024 - 1);
    let long = format!("pub fn next(row: &Row) {{}}\n{mebibyte}");
    let linted = case.said_by(&asks, &case.push("onchain/long.rs", &long));
    assert_eq!(linted.finds, []);
    let said = "onchain/long.rs was not read: it has over 1048576 bytes";
    assert_eq!(linted.unread.first().map(String::as_str), Some(said));

    for number in 0..64 {
        case.write(&format!("onchain/large/{number}.sol"), &mebibyte);
    }
    case.base = case.push("onchain/large/last.sol", &mebibyte);
    let linted = case.said_by(&asks, &case.push("onchain/Late.sol", "error Late();\n"));
    assert_eq!(linted.finds, []);
    let [unread] = linted.unread.as_slice() else {
        panic!("one line: {linted:?}")
    };
    assert!(
        unread.starts_with("the repository was not compared"),
        "{unread}"
    );
    assert!(!linted.read.is_empty(), "no approve waits for it");
}

/// Breaks: look in the files that the change touches alone; say nothing where no index can tell; or look where the
/// settings ask nobody.
#[test]
fn a_change_that_takes_the_last_caller_is_asked_about_what_it_leaves() {
    let mut case = Case::new();
    case.write(
        "src/main.rs",
        "fn main() {\n    size();\n}\n\nfn size() {\n    1;\n}\n",
    );
    case.base = commit_id(&case.origin().commit_all("a program"));
    case.indexed(&[
        Indexed {
            name: "main",
            first: 1,
            last: 3,
            called_on: None,
        },
        Indexed {
            name: "size",
            first: 5,
            last: 7,
            called_on: Some(2),
        },
    ]);
    let head = case.push(
        "src/main.rs",
        "fn main() {\n    2;\n    3;\n}\n\nfn size() {\n    1;\n}\n",
    );
    let linted = case.says(&head);
    assert!(
        linted.finds.is_empty() && !linted.read.contains("no-caller"),
        "{linted:?}"
    );
    let settings = tempfile::tempdir().expect("a folder");
    fs::write(settings.path().join("lints.toml"), "").expect("the settings");
    case.build = Build::at(settings.path());
    let linted = case.says(&head);
    let [found] = linted.finds.as_slice() else {
        panic!("one find: {linted:?}")
    };
    assert_eq!(
        found.to_string(),
        "src/main.rs:6: the change takes the last caller of `size` outside tests"
    );
    assert_eq!(
        (found.lint.as_str(), found.find.key.as_str()),
        ("no-caller", "size")
    );
    assert!(
        linted.read.contains("no-caller") && linted.unread.is_empty(),
        "{linted:?}"
    );
    assert_eq!(case.refused(&linted), None, "it only asks");

    fs::remove_dir_all(case.state()).expect("the indexes go");
    let linted = case.says(&head);
    assert!(linted.finds.is_empty() && !linted.read.contains("no-caller"));
    let unread = linted.unread().expect("a line");
    assert!(unread.contains("no index of who calls whom"), "{unread}");
    let shelf = Shelf::of(&case.state(), &REPO.parse().expect("a repository"));
    let mut missing = Missing {
        commit: None,
        at: Timestamp::UNIX_EPOCH,
        why: "it broke".to_owned(),
        tried: None,
        no_code: false,
    };
    shelf.keep_missing(&missing).expect("kept");
    let unread = case.says(&head).unread().expect("a line");
    assert!(unread.contains("no call paths: it broke"), "{unread}");
    missing.no_code = true;
    shelf.keep_missing(&missing).expect("kept");
    let linted = case.says(&head);
    assert!(
        linted.unread.is_empty() && linted.read.contains("no-caller"),
        "{linted:?}"
    );
}

/// Breaks: leave the old name of a renamed file out.
#[test]
fn a_file_that_is_renamed_adds_nothing() {
    let case = Case::new();
    fs::remove_file(case.origin().join("onchain/program/src/lib.rs"))
        .expect("it was there");
    let head = case.push("onchain/program/src/rows.rs", "pub fn old(row: &Row) {}\n");
    assert_eq!(case.says(&head).finds, []);
}

/// Breaks: tell of a head at each pass; or tell somebody else than the author.
#[test]
fn the_author_hears_once_of_each_head_that_adds_one() {
    let mut case = Case::new();
    assert_eq!(
        case.pass(&commit_id("c")),
        (Vec::new(), false),
        "no request is known yet"
    );
    let head = case.push("onchain/program/src/next.rs", "pub fn next(row: &Row) {}\n");
    let (tells, unread) = case.pass(&head);
    let [tell] = tells.as_slice() else {
        panic!("one message: {tells:?}")
    };
    assert!(!unread && !tell.notice);
    assert_eq!(tell.address, "local_developer");
    assert!(
        tell.text
            .contains("onchain/program/src/next.rs:1: fn next belongs on Row"),
        "{}",
        tell.text
    );
    assert_eq!(case.pass(&head), (Vec::new(), false), "the same head");
    let mended = case.push(
        "onchain/program/src/next.rs",
        "impl Row { pub fn next(&self) {} }\n",
    );
    assert_eq!(
        case.pass(&mended),
        (Vec::new(), false),
        "a head that adds none"
    );
}

/// Break: take a head for read whose commit nobody could fetch.
#[test]
fn a_head_that_can_not_be_read_is_read_later() {
    let mut case = Case::new();
    let head = case.push("onchain/program/src/next.rs", "pub fn next(row: &Row) {}\n");
    let origin = case.origin();
    let aside = case.root().join("aside");
    fs::rename(&origin, &aside).expect("it moves");
    assert_eq!(case.pass(&head), (Vec::new(), true));
    fs::rename(&aside, &origin).expect("it moves back");
    assert_eq!(case.pass(&head).0.len(), 1);
}

/// Break: read each request under review whose branch is the repository's own, whoever opened it.
#[test]
fn a_stranger_s_request_from_the_repository_s_own_branch_is_passed_over() {
    let mut case = Case::new();
    let head = case.push("onchain/program/src/next.rs", "pub fn next(row: &Row) {}\n");
    let mut open = case.open.0.lock().expect("the requests");
    open.iter_mut()
        .flatten()
        .for_each(|request| request.ours = false);
    drop(open);
    assert_eq!(case.pass(&head), (Vec::new(), false));
    assert_eq!(case.told, LintsTold::default(), "it was not read");
}

/// Break: read a stranger's request too.
#[test]
fn a_stranger_s_request_is_not_read() {
    let of = |login: &str, bot| {
        LintAsk::of(&PullRequest {
            reference: URL.parse().expect("a pull request"),
            head_sha: commit_id("a"),
            base: TRUNK.to_owned(),
            author: login.into(),
            bot,
            changed_count: 1,
            state: PrState::Open,
            head_branch: "topic".to_owned(),
            base_sha: Some(commit_id("b")),
            draft: true,
        })
    };
    assert_eq!(of("stranger", false), None);
    assert_eq!(
        of("the-app", true).expect("it is read").head,
        commit_id("a")
    );
}
