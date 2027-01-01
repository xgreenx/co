//! What two commits differ by, as the daemon's copy of their repository tells it, and which reviews count by that.

use std::{
    collections::BTreeSet,
    fs::{
        self,
        File,
        Permissions,
    },
    io::{
        ErrorKind,
        Write as _,
    },
    net::TcpListener,
    os::unix::fs::{
        PermissionsExt as _,
        symlink,
    },
    path::PathBuf,
    process::Stdio,
    slice,
    sync::{
        Arc,
        Barrier,
    },
    thread,
    time::Duration,
};

use co_core::{
    Decision,
    IfThere as _,
    PrState,
    Sha,
    System,
    Verdict,
};
use co_fixtures::{
    github::{
        Answer,
        FakeGitHub,
        REPO,
        Repo as _,
        ScriptedGh,
        TRUNK,
        opened,
    },
    store::command,
    tasks::{
        URL,
        commit_id,
        pull,
        verdict_of,
    },
};
use co_github::{
    Answers,
    Carry,
    Compare,
    Copies,
    FetchLogin,
    FileDiff,
    GitHub as _,
    GitHubError,
    Known,
    Mirrors,
    ReadTokens,
    Source,
    TellsCompares,
};
use co_sys::Used;
use tempfile::TempDir;

use crate::repo;

/// A repository as GitHub serves it, and the folder of the copies.
struct Shelf {
    root: TempDir,
}

impl Shelf {
    fn open() -> Shelf {
        let shelf = Shelf {
            root: TempDir::new().expect("a folder"),
        };
        fs::create_dir_all(shelf.origin()).expect("the repository");
        shelf.origin().init(TRUNK);
        shelf
    }

    fn origin(&self) -> PathBuf {
        self.root.path().join("origin").join(format!("{REPO}.git"))
    }

    fn copy(&self) -> PathBuf {
        self.root.path().join("copies").join(format!("{REPO}.git"))
    }

    fn write(&self, path: &str, bytes: impl AsRef<[u8]>) {
        let at = self.origin().join(path);
        fs::create_dir_all(at.parent().expect("a parent")).expect("a folder");
        fs::write(at, bytes).expect("a file");
    }

    fn commit(&self, message: &str) -> Sha {
        commit_id(&self.origin().commit_all(message))
    }

    /// The copies, as a daemon that starts now has them.
    fn copies(&self) -> Copies {
        Copies::of(Mirrors {
            folder: self.root.path().join("copies"),
            source: self.source(),
            forks: Arc::default(),
        })
    }

    /// Where they are fetched from.
    fn source(&self) -> Source {
        Source {
            address: format!("file://{}/", self.root.path().join("origin").display()),
            protocol: "file",
            login: FetchLogin::Nobody,
            checkouts: Default::default(),
        }
    }

    fn compared(&self, base: &Sha, head: &Sha) -> Result<Arc<Compare>, GitHubError> {
        self.copies().compared(&repo(REPO), (base, head))
    }
}

/// A copy whose removal broke off is made again. Break: remove the folder whole, and the next compare takes what is left of
/// it for a copy.
#[test]
fn a_copy_half_removed_is_made_again() {
    let shelf = Shelf::open();
    shelf.write("a.txt", "one\n");
    let base = shelf.commit("start");
    shelf.write("a.txt", "two\n");
    let head = shelf.commit("the change");
    shelf.compared(&base, &head).expect("the copy tells");
    let copy = shelf.copy();
    let grown = File::create(copy.join("objects/pack/left")).expect("a file");
    grown.set_len(2 << 30).expect("it grows");
    // One of these comes before the file that says that the copy stands, in whatever order the folder is read.
    let held: Vec<PathBuf> = (0..32)
        .map(|n| copy.join(format!("info/held-{n}")))
        .collect();
    let may = |mode| {
        for folder in &held {
            fs::set_permissions(folder, Permissions::from_mode(mode))
                .expect("its owner sets it");
        }
    };
    for folder in &held {
        fs::create_dir(folder).expect("a folder");
        fs::write(folder.join("file"), "").expect("a file");
    }
    may(0o500);
    shelf.write("b.txt", "one\n");
    let next = shelf.commit("one more");
    shelf
        .compared(&head, &next)
        .expect_err("the folder does not go");

    may(0o700);
    assert!(
        !copy.join("info/attributes").exists(),
        "what is left says that it stands"
    );
    fs::remove_file(copy.join("HEAD"))
        .if_there()
        .expect("it goes");
    let compare = shelf.compared(&head, &next).expect("the copy tells again");
    assert_eq!(compare.files.len(), 1, "{compare:?}");
}

/// Files read from the copy as GitHub tells them. Breaks, each in turn: take a commit that the copy lacks for one without
/// these files; take a folder for a file that is not there; or decode a picture.
#[test]
fn a_copy_tells_the_texts_of_a_commit() {
    let shelf = Shelf::open();
    shelf.write("a folder/a b.txt", "one\n");
    shelf.write("empty.txt", "");
    shelf.write("picture.png", [0x89, b'P', 0, 0xff]);
    let first = shelf.commit("start");
    shelf.write("a folder/a b.txt", "two\n");
    let second = shelf.commit("the change");
    let copies = shelf.copies();
    let texts = |at: &Sha, paths: &[&str]| copies.texts(&repo(REPO), at, paths);

    let asked = ["a folder/a b.txt", "none.txt", "empty.txt"];
    for (at, text) in [(&first, "one\n"), (&second, "two\n")] {
        let told = texts(at, &asked).expect("the copy tells");
        let told = asked.map(|path| told[path].as_deref());
        assert_eq!(told, [Some(text), None, Some("")]);
    }
    for path in ["picture.png", "a folder"] {
        let why = texts(&second, &["empty.txt", path]).expect_err("no text");
        assert!(matches!(why, GitHubError::NoText { .. }), "{path}: {why:?}");
    }
    let two = texts(&second, &["a\nb"]).expect_err("two names");
    assert!(two.to_string().contains("one line"), "{two}");
    let nowhere = commit_id(&"a".repeat(40));
    texts(&nowhere, &asked).expect_err("GitHub has no such commit");
}

/// Break: read the files before their sizes, or count one that stands at two paths once.
#[test]
fn a_copy_gives_so_many_bytes_of_files_at_most() {
    let shelf = Shelf::open();
    let large = "a".repeat(9 << 20);
    shelf.write("one.txt", &large);
    shelf.write("two.txt", &large);
    let head = shelf.commit("start");
    let copies = shelf.copies();
    let texts = |paths: &[&str]| copies.texts(&repo(REPO), &head, paths);

    let one = texts(&["one.txt", "none.txt"]).expect("the copy tells");
    assert_eq!(one["one.txt"].as_ref().map(String::len), Some(9 << 20));
    let why = texts(&["one.txt", "two.txt"]).expect_err("too many bytes");
    assert!(why.to_string().contains("at most"), "{why}");
}

/// The App on the account of [`REPO`], or on none.
struct App(bool);

impl ReadTokens for App {
    fn token(&self, _: &str) -> Option<String> {
        self.0.then(|| "reads".to_owned())
    }
}

/// An answer of GitHub on a request.
trait OnRequest {
    /// GitHub's word on where the ends of a request stand, and how many files it counts between them.
    fn ends(base: &Sha, head: &Sha, files: usize) -> Answer;
}

impl OnRequest for Answer {
    fn ends(base: &Sha, head: &Sha, files: usize) -> Answer {
        Answer::ok(format!(
            r#"{{"data": {{"p0": {{"pullRequest": {{"baseRefOid": "{base}", "headRefOid": "{head}", "changedFiles": {files}}}}}}}}}"#
        ))
    }
}

impl Shelf {
    /// Commits a request that moves one file and writes another: the base, the first commit and the head.
    fn requested(&self) -> [Sha; 3] {
        let at = self.origin();
        self.write("old.txt", numbered("line", 20));
        let base = self.commit("start");
        at.run(&["checkout", "-q", "-b", "feature"]);
        fs::rename(at.join("old.txt"), at.join("new.txt")).expect("it moves");
        let first = self.commit("it moves");
        self.write("more.txt", "more\n");
        [base, first, self.commit("one more")]
    }
}

impl Shelf {
    /// `count` empty commits in a row on a branch of their own, on top of `base`: the last two.
    fn empty_commits(&self, base: &Sha, count: usize) -> [Sha; 2] {
        let mut stream = String::new();
        for n in 0..count {
            stream
                .push_str("commit refs/heads/long\ncommitter t <t@t> 1700000000 +0000\n");
            stream.push_str("data 0\n");
            if n == 0 {
                stream.push_str(&format!("from {base}\n"));
            }
        }
        let mut import = command(&self.origin())
            .args(["fast-import", "--quiet"])
            .stdin(Stdio::piped())
            .spawn()
            .expect("git runs");
        let mut input = import.stdin.take().expect("its input");
        input.write_all(stream.as_bytes()).expect("the commits");
        drop(input);
        assert!(import.wait().expect("git ends").success());
        ["long~1", "long"].map(|at| commit_id(&self.origin().run(&["rev-parse", at])))
    }
}

/// Whoever pushes says how many commits there are. Breaks: read a list of any length, and one push fills the daemon's memory;
/// refuse one that GitHub gives whole; tell the 250 newest, or GitHub's own cut list, as if they were all; or count no further
/// than a list goes.
#[test]
fn more_commits_than_a_list_holds_are_an_error_and_counted_all_the_same() {
    let shelf = Shelf::open();
    shelf.write("a.txt", "one\n");
    let base = shelf.commit("start");
    let [most, over] = shelf.empty_commits(&base, 251);
    let script = ScriptedGh::new(&[Answer::ends(&base, &over, 0)]);
    let github = script
        .gh()
        .reading_with(App(true))
        .copied_in(Arc::new(shelf.copies()));
    let name = repo(REPO);

    let whole = shelf.copies().commits(&name, (&base, &most));
    let whole = whole.expect("as many as a list holds");
    assert_eq!((whole.len(), whole.last()), (250, Some(&most)));
    let cut = github.pr_commits(&pull(URL));
    assert!(
        matches!(cut, Err(GitHubError::TooMany { most: 250, .. })),
        "{cut:?}"
    );
    assert_eq!(script.calls().len(), 1, "where the ends stand alone");
    let ahead = github.ahead(&name, &base, over.as_str());
    assert_eq!(ahead.expect("a number"), 251);
}

/// Breaks: read any of these from GitHub's own routes though a copy holds it; or name a rename by its new path alone, and
/// whoever must review the old one is not asked.
#[test]
fn what_git_holds_comes_from_the_copy_and_github_says_where_the_ends_stand() {
    let shelf = Shelf::open();
    let [base, first, head] = shelf.requested();
    let script = ScriptedGh::new(&[Answer::ends(&base, &head, 2)]);
    let github = script
        .gh()
        .reading_with(App(true))
        .copied_in(Arc::new(shelf.copies()));
    let (name, pr) = (repo(REPO), pull(URL));

    let files = github.pr_files(&pr).expect("its files");
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|file| (file.filename.as_str(), file.status.as_str()))
        .collect();
    assert_eq!(files, [("more.txt", "added"), ("new.txt", "renamed")]);
    let every = ["more.txt", "new.txt", "old.txt"].map(str::to_owned);
    let paths = github.changed_paths(slice::from_ref(&pr));
    let paths = paths.and_then(Answers::whole).expect("its paths");
    assert_eq!(paths[&pr].as_deref(), Some(&every[..]));
    let commits = github.pr_commits(&pr).expect("its commits");
    assert_eq!(commits, [first.clone(), head.clone()]);
    assert_eq!(
        script.calls().len(),
        3,
        "one question each: where the ends stand"
    );

    let mut request = opened(pr, head.as_str());
    (request.base_sha, request.changed_count) = (Some(base.clone()), 2);
    for state in [PrState::Open, PrState::Merged] {
        request.state = state;
        assert_eq!(github.changed_files(&request).expect("its paths"), every);
    }
    assert_eq!(github.parents(&name, &head).expect("its parents"), [first]);
    assert_eq!(github.parents(&name, &base).expect("none"), []);
    let (from, to) = (base.as_str(), head.as_str());
    let compare = github.compare(&name, from, to).expect("a compare");
    assert_eq!(compare.merge_base, from);
    assert!(github.contains(&name, &base, to).expect("it holds it"));
    assert!(!github.contains(&name, &head, from).expect("it lacks it"));
    assert_eq!(github.ahead(&name, &base, to).expect("two"), 2);
    assert_eq!(github.merge_base(&name, from, to).expect("the base"), base);
    let text = github.file_text(&name, "more.txt", to).expect("a text");
    assert_eq!(text.as_deref(), Some("more\n"));
    assert_eq!(
        script.calls().len(),
        3,
        "GitHub is asked for nothing that git holds"
    );
}

/// Breaks: take the copy's list where GitHub counts another number of files, and a copy that is not what GitHub holds decides
/// who reviews; or ask a copy for a repository of an account without the App.
#[test]
fn github_tells_what_no_copy_does() {
    let shelf = Shelf::open();
    let [base, _, head] = shelf.requested();
    let listed = r#"[{"filename": "of-github.txt", "status": "added", "patch": null, "changes": 0}]"#;
    let answers = |answers: &[Answer], app: bool| {
        let script = ScriptedGh::new(answers);
        let github = script
            .gh()
            .reading_with(App(app))
            .copied_in(Arc::new(shelf.copies()));
        (script, github)
    };
    let more = [Answer::ends(&base, &head, 3), Answer::ok(listed)];
    for (told, app) in [(&more[..], true), (&more[1..], false)] {
        let (script, github) = answers(told, app);
        let files = github.pr_files(&pull(URL)).expect("GitHub's list");
        assert_eq!(files[0].filename, "of-github.txt", "{app}");
        let calls = script.calls();
        let last = calls.last().expect("a call");
        assert!(last.iter().any(|word| word.contains("/files?")), "{last:?}");
    }
}

/// Breaks: hand a branch's name to a copy, which holds no branch of the moment; or leave the whole question to GitHub.
#[test]
fn github_says_where_a_branch_stands_and_the_copy_what_it_holds() {
    let shelf = Shelf::open();
    let [base, first, head] = shelf.requested();
    let stands = Answer::ok(format!(
        r#"{{"data": {{"repository": {{"commit": {{"oid": "{first}"}}}}}}}}"#
    ));
    let script = ScriptedGh::new(&[stands]);
    let github = script
        .gh()
        .reading_with(App(true))
        .copied_in(Arc::new(shelf.copies()));
    let (name, branch) = (repo(REPO), "refs/heads/feature");

    assert!(github.contains(&name, &base, branch).expect("an answer"));
    assert!(!github.contains(&name, &head, branch).expect("an answer"));
    let ahead = github.ahead(&name, &base, branch);
    assert_eq!(ahead.expect("an answer"), 1);
    let shared = github.merge_base(&name, branch, head.as_str());
    assert_eq!(shared.expect("an answer"), first);
    let compare = github.compare(&name, branch, head.as_str());
    assert_eq!(compare.expect("an answer").files.len(), 1);
    let text = github.file_text(&name, "new.txt", branch);
    assert_eq!(text.expect("an answer"), Some(numbered("line", 20)));
    let calls = script.calls();
    assert_eq!(calls.len(), 6, "one question each: where the branch stands");
    for call in calls {
        let named = format!("ref={branch}");
        assert!(call.contains(&named), "{call:?}");
        assert!(!call.iter().any(|word| word.contains("text")), "{call:?}");
    }
}

/// Breaks: tell nothing, or nothing new, of a commit that is not there; or ask GitHub for it again.
#[test]
fn a_commit_that_the_repository_lacks_is_refused_and_github_not_asked() {
    let shelf = Shelf::open();
    let [base, ..] = shelf.requested();
    let script = ScriptedGh::new(&[Answer::ok("{}")]);
    let github = script
        .gh()
        .reading_with(App(true))
        .copied_in(Arc::new(shelf.copies()));
    let (name, none) = (repo(REPO), commit_id(&"f".repeat(40)));
    let to = none.as_str();

    let refused = [
        github.compare(&name, base.as_str(), to).map(drop),
        github.contains(&name, &base, to).map(drop),
        github.ahead(&name, &base, to).map(drop),
        github.merge_base(&name, base.as_str(), to).map(drop),
        github.parents(&name, &none).map(drop),
        github.file_text(&name, "old.txt", to).map(drop),
    ];
    for (which, told) in refused.into_iter().enumerate() {
        let why = told.expect_err("no such commit");
        assert!(
            why.answered() && why.to_string().contains(to),
            "{which}: {why}"
        );
    }
    assert_eq!(script.calls().len(), 0);
}

/// Break: copy only where an App reads, and a company without one has GitHub asked for what git holds.
#[test]
fn a_company_without_an_app_is_told_by_a_copy_too() {
    let shelf = Shelf::open();
    let [base, _, head] = shelf.requested();
    let script = ScriptedGh::new(&[Answer::ok("{}")]);
    let github = script.gh().copied_in(Arc::new(shelf.copies()));

    let compare = github.compare(&repo(REPO), base.as_str(), head.as_str());
    assert_eq!(compare.expect("the copy tells").files.len(), 2);
    assert_eq!(script.calls().len(), 0);
}

/// Whoever can write into the copy's folder names a program there. Breaks: heed the copy's hooks as a ref is let go; or show
/// a commit's signature, which the program does that `gpg.program` names.
#[test]
fn no_program_that_a_copy_s_folder_names_is_started() {
    let shelf = Shelf::open();
    shelf.write("a.txt", "one\n");
    let base = shelf.commit("start");
    let origin = shelf.origin();
    let commit = origin.run(&["cat-file", "commit", "HEAD"]);
    let (head, text) = commit.split_once("\n\n").expect("its text");
    let signed = shelf.root.path().join("signed");
    let sign = "-----BEGIN PGP SIGNATURE-----\n \n AAAA\n -----END PGP SIGNATURE-----";
    let lines = format!("{head}\nparent {base}\ngpgsig {sign}\n\n{text}\n");
    let (tree, rest) = lines.split_once('\n').expect("its tree");
    let (who, parent) = rest.split_once("\nparent").expect("its parent");
    let (parent, rest) = parent.split_once('\n').expect("a line");
    fs::write(&signed, format!("{tree}\nparent{parent}\n{who}\n{rest}"))
        .expect("a commit");
    let signed = signed.display().to_string();
    let signed = origin.run(&["hash-object", "-t", "commit", "-w", &signed]);
    origin.run(&["update-ref", "refs/heads/signed", &signed]);
    let mirrors = Mirrors {
        folder: shelf.root.path().join("copies"),
        source: shelf.source(),
        forks: Arc::default(),
    };
    let copy = mirrors.of(&repo(REPO));
    let bases = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
    copy.fetch(&bases(&[TRUNK, "signed"]), &[].into())
        .expect("a fetch");

    let (ran, program) = (shelf.root.path().join("ran"), shelf.copy().join("program"));
    fs::write(
        &program,
        format!("#!/bin/sh\necho \"$0\" >> '{}'\n", ran.display()),
    )
    .expect("a program");
    fs::set_permissions(&program, Permissions::from_mode(0o755)).expect("it runs");
    let hooks = shelf.copy().join("hooks");
    fs::create_dir_all(&hooks).expect("a folder");
    symlink(&program, hooks.join("reference-transaction")).expect("a hook");
    let settings = [
        ("gpg.program", program.display().to_string()),
        ("log.showSignature", "true".to_owned()),
    ];
    for (name, value) in settings {
        shelf.copy().run(&["config", name, &value]);
    }

    let landed = copy
        .landings(&base, &commit_id(&signed))
        .expect("its commits");
    assert_eq!(landed.len(), 1);
    copy.fetch(&bases(&[TRUNK]), &[].into())
        .expect("one base goes");
    assert_eq!(copy.refs().expect("its refs").base("signed"), None);
    assert!(!ran.exists(), "{:?}", fs::read_to_string(&ran));
}

/// Whoever writes a line into the copy's folder makes a request smaller than it is. Breaks: heed `info/grafts`, and a commit
/// that brought a file counts as one of the base's; heed `refs/replace`; or heed `shallow`, and the request's own commits end
/// at the one it names.
#[test]
fn a_copy_heeds_no_other_parents_than_a_commit_has() {
    let shelf = Shelf::open();
    let [base, first, head] = shelf.requested();
    let whole = shelf.compared(&base, &head).expect("the copy tells");
    let parents = |commit: &Sha| shelf.copies().parents(&repo(REPO), commit);
    let copy = shelf.copy();
    fs::create_dir_all(copy.join("info")).expect("a folder");
    fs::write(copy.join("info/grafts"), format!("{base} {first}\n")).expect("a graft");
    let replaced = copy.join("refs/replace").join(head.as_str());
    fs::create_dir_all(replaced.parent().expect("a folder")).expect("a folder");
    fs::write(replaced, format!("{base}\n")).expect("another commit in its place");
    fs::write(copy.join("shallow"), format!("{head}\n")).expect("a head without parents");

    assert_eq!(shelf.compared(&base, &head).expect("the copy tells"), whole);
    assert_eq!(parents(&base).expect("the copy tells"), []);
    assert_eq!(
        parents(&head).expect("the copy tells"),
        slice::from_ref(&first)
    );
    let commits = shelf.copies().commits(&repo(REPO), (&base, &head));
    assert_eq!(commits.expect("the copy tells"), [first, head]);
}

/// Whoever writes a change says how long it is. Break: read every line of it, and one request fills the daemon's memory.
#[test]
fn a_copy_lists_a_very_long_change_without_its_lines() {
    let shelf = Shelf::open();
    shelf.write("a.txt", "one\n");
    let base = shelf.commit("start");
    shelf.write("a.txt", "two\n");
    shelf.write("long.txt", "line\n".repeat(27 << 20));
    let head = shelf.commit("a long file");
    let compare = shelf.compared(&base, &head).expect("the copy tells");
    let told: Vec<_> = compare
        .files
        .iter()
        .map(|file| {
            (
                file.filename.as_str(),
                file.status.as_str(),
                file.patch.is_some(),
            )
        })
        .collect();
    assert_eq!(
        told,
        [("a.txt", "modified", false), ("long.txt", "added", false)]
    );
}

/// `text` numbered from one, `lines` lines of it.
fn numbered(text: &str, lines: usize) -> String {
    (1..=lines).map(|n| format!("{text} {n}\n")).collect()
}

/// Each kind of change reads as GitHub has it. Breaks, each in turn: decode a patch that is no text, and two binary files
/// that differ read alike; give a file whose mode changes its patch, and the mode is hidden; or take the raw list's first path
/// of a rename for the new one; or read the lines of files that are only named.
#[test]
fn a_copy_tells_each_kind_of_change() {
    let shelf = Shelf::open();
    shelf.write("edited.txt", numbered("line", 20));
    shelf.write("gone.txt", "gone\n");
    shelf.write("moved.txt", numbered("moved", 20));
    shelf.write("moved and edited.txt", numbered("both", 20));
    shelf.write("picture.png", [0x89, b'P', 0, 0xff]);
    shelf.write("run.sh", "echo one\n");
    shelf.write("link", "target");
    shelf.write("hidden.txt", "one\n");
    let base = shelf.commit("start");
    let at = shelf.origin();
    shelf.write(
        "edited.txt",
        numbered("line", 20).replace("line 9\n", "nine\n"),
    );
    fs::remove_file(at.join("gone.txt")).expect("it goes");
    fs::rename(at.join("moved.txt"), at.join("a new\nplace.txt")).expect("it moves");
    fs::rename(at.join("moved and edited.txt"), at.join("both.txt")).expect("it moves");
    shelf.write(
        "both.txt",
        numbered("both", 20).replace("both 9\n", "nine\n"),
    );
    shelf.write("picture.png", [0x89, b'P', 0, 0xfe]);
    shelf.write("run.sh", "echo two\n");
    fs::set_permissions(at.join("run.sh"), Permissions::from_mode(0o755))
        .expect("it runs");
    fs::remove_file(at.join("link")).expect("it goes");
    symlink("target", at.join("link")).expect("a link");
    shelf.write("hidden.txt", "two");
    shelf.write(".gitattributes", "hidden.txt binary\n");
    shelf.write("diff --git a.txt", "diff --git a/x b/x\n@@ -1 +1 @@\n");
    symlink("target", at.join("new link")).expect("a link");
    shelf.write("new.sh", "echo one\n");
    fs::set_permissions(at.join("new.sh"), Permissions::from_mode(0o755))
        .expect("it runs");
    let head = shelf.commit("the change");

    let compare = shelf.compared(&base, &head).expect("the copy tells");
    assert_eq!(compare.merge_base, base.as_str());
    let file = |name: &str| -> &FileDiff {
        let found = compare.files.iter().find(|file| file.filename == name);
        found.unwrap_or_else(|| panic!("no {name}: {compare:?}"))
    };
    let told = |name: &str| {
        let FileDiff {
            status,
            previous_filename,
            changes,
            patch,
            ..
        } = file(name);
        (
            status.as_str(),
            previous_filename.as_deref(),
            *changes,
            patch.is_some(),
        )
    };
    assert_eq!(compare.files.len(), 12, "{compare:?}");
    assert_eq!(told("edited.txt"), ("modified", None, 2, true));
    assert_eq!(
        file("edited.txt").patch.as_deref(),
        Some(
            "@@ -6,7 +6,7 @@ line 5\n line 6\n line 7\n line 8\n-line 9\n+nine\n line 10\n line 11\n line 12"
        )
    );
    assert_eq!(told("gone.txt"), ("removed", None, 1, true));
    assert_eq!(
        told("a new\nplace.txt"),
        ("renamed", Some("moved.txt"), 0, false)
    );
    assert!(file("a new\nplace.txt").moved().is_some());
    assert_eq!(
        told("both.txt"),
        ("renamed", Some("moved and edited.txt"), 2, true)
    );
    assert_eq!(told("picture.png"), ("modified", None, 0, false));
    assert_eq!(told("run.sh"), ("changed to 100755", None, 0, false));
    assert_eq!(told("link"), ("changed to 120000", None, 0, false));
    assert_eq!(told("hidden.txt"), ("modified", None, 2, true));
    assert!(
        file("hidden.txt")
            .patch
            .as_deref()
            .is_some_and(|patch| patch.ends_with("+two\n\\ No newline at end of file"))
    );
    assert_eq!(told("diff --git a.txt"), ("added", None, 2, true));
    assert_eq!(told("new link"), ("added as 120000", None, 1, true));
    assert_eq!(told("new.sh"), ("added as 100755", None, 1, true));

    for kept in shelf.filed() {
        fs::remove_file(kept).expect("it goes");
    }
    let listed = shelf.copies().listed(&repo(REPO), (&base, &head));
    let listed = listed.expect("the copy tells").files.clone();
    let bare = compare.files.iter().map(|file| FileDiff {
        patch: None,
        changes: 0,
        ..file.clone()
    });
    assert_eq!(listed, bare.collect::<Vec<_>>(), "the same files, no lines");

    let same = shelf.compared(&head, &head).expect("the copy tells");
    assert_eq!(
        (same.files.len(), same.merge_base.as_str()),
        (0, head.as_str())
    );
}

/// Breaks: fetch at each question, and a GitHub that is away stops what the copy holds; take a commit that GitHub has not
/// for a call that failed, and each look asks again as if it might come; or read a copy that borrows, and whoever writes
/// one line points it at other objects.
#[test]
fn a_copy_fetches_what_it_lacks_and_nothing_else() {
    let shelf = Shelf::open();
    shelf.write("a.txt", "one\n");
    let base = shelf.commit("one");
    shelf.write("a.txt", "two\n");
    let head = shelf.commit("two");
    shelf.compared(&base, &head).expect("one fetch");
    shelf.write("a.txt", "three\n");
    let later = shelf.commit("three");

    let nowhere = commit_id(&"f".repeat(40));
    let unknown = shelf.compared(&base, &nowhere).expect_err("no such commit");
    assert!(unknown.answered(), "{unknown}");

    let (origin, away) = (
        shelf.root.path().join("origin"),
        shelf.root.path().join("away"),
    );
    fs::rename(&origin, &away).expect("GitHub is away");
    shelf.compared(&base, &head).expect("the copy holds both");
    let failed = shelf.compared(&base, &later).expect_err("GitHub is away");
    assert!(!failed.answered(), "{failed}");
    fs::rename(&away, &origin).expect("GitHub is back");
    let brought = shelf
        .compared(&base, &later)
        .expect("the next question brings it");
    assert_eq!(brought.files.len(), 1);

    fs::write(
        shelf.copy().join("objects/info/alternates"),
        "/elsewhere/objects\n",
    )
    .expect("a line");
    let borrowed = shelf.compared(&base, &head).expect_err("it borrows");
    assert!(borrowed.to_string().contains("borrows"), "{borrowed}");
}

/// Breaks: tell where a head left main by the main that an earlier question brought; or tell one of a head that shares
/// nothing with it.
#[test]
fn where_a_head_left_main_is_told_by_main_as_it_stands() {
    let shelf = Shelf::open();
    shelf.write("a.txt", "one\n");
    let first = shelf.commit("one");
    shelf.write("a.txt", "two\n");
    let second = shelf.commit("two");
    shelf.write("b.txt", "three\n");
    let head = shelf.commit("three");
    let git = |args: &[&str]| shelf.origin().git(args).expect("git");
    let (copies, repo) = (shelf.copies(), repo(REPO));
    let told = || copies.left_main(&repo, &head).expect("the copy tells");
    git(&["branch", "change", head.as_str()]);
    let left = |main: &Sha| {
        git(&["reset", "-q", "--hard", main.as_str()]);
        told()
    };
    assert_eq!(left(&first), Some(first.clone()));
    assert_eq!(left(&second), Some(second.clone()));
    git(&["checkout", "-q", "--orphan", "apart"]);
    let apart = shelf.commit("apart");
    git(&["checkout", "-q", "-B", TRUNK, apart.as_str()]);
    assert_eq!(told(), None);
}

/// A commit that the copy lacks is looked for once before it is fetched: the common commit, the newer one, the size of the
/// copy and the fetch, then the common commit, the sizes and the change. Break: look for it again where nobody fetched
/// meanwhile, and three programs more start for each push.
#[test]
fn a_commit_that_is_lacking_is_looked_for_once_before_its_fetch() {
    let shelf = Shelf::open();
    let [before, between, after] = shelf.two_changes();
    let copies = shelf.copies();
    let name = repo(REPO);
    let first = copies.compare(&name, (&before, &between));
    first.expect("git tells it");
    let (programs, second) = started(|| copies.compare(&name, (&between, &after)));
    second.expect("it is fetched");
    assert_eq!(programs, 8);
}

/// Whether the base holds the one that an approve was given on. A no counts nothing, and a commit that comes later is
/// fetched for it.
///
/// Breaks: ask GitHub for it again in each look; or take the copy's word where a merge is judged.
#[test]
fn a_look_asks_the_copy_whether_the_base_holds_a_commit_and_a_merge_asks_github() {
    let shelf = Shelf::open();
    let at = shelf.origin();
    shelf.write("README.md", "one\n");
    let tip = shelf.commit("start");
    shelf.write("README.md", "two\n");
    let moved = shelf.commit("main moved");
    at.run(&["checkout", "-q", "-b", "feature", tip.as_str()]);
    shelf.write("a.txt", "one\n");
    let head = shelf.commit("the change");
    let mut github = FakeGitHub::cloned(&at);
    github.add(URL, head.as_str(), &["a.txt"]);
    github.prs.get_mut(URL).expect("the request").base_sha = Some(moved.clone());
    // GitHub says of both the contrary, which tells whose answer it is.
    let of = |base: &Sha| (REPO.to_owned(), base.to_string(), moved.to_string());
    github.lacks.insert(of(&tip));
    github.holds.insert(of(&head));
    let cache = TempDir::new().expect("a folder");
    let look = Known::new(cache.path()).compared_by(Arc::new(shelf.copies()));
    for (known, by_copy) in [(look.clone(), true), (look.for_merges(), false)] {
        let mut carry = Carry::new(&github, known, Carry::monotonic());
        for (base, held) in [(&tip, true), (&head, false)] {
            let approve = Verdict {
                sha: Some(head.clone()),
                base_sha: Some(base.clone()),
                ..verdict_of("reviewer", Decision::Approve)
            };
            let on_base = carry.on_base(&pull(URL), &approve).expect("an answer");
            assert_eq!(on_base, held == by_copy, "{base}, by the copy: {by_copy}");
        }
    }
}

/// Whether the base branch holds what a head merged is told by the copy too, and a merge is judged by GitHub's word, also
/// after a look judged the same head. Breaks: ask GitHub in a look; or hand a look's judgement to a merge.
#[test]
fn a_look_asks_the_copy_whether_the_base_branch_holds_what_a_head_merged() {
    let shelf = Shelf::open();
    let at = shelf.origin();
    shelf.write("README.md", "one\n");
    shelf.commit("start");
    at.run(&["checkout", "-q", "-b", "feature"]);
    shelf.write("a.txt", "one\n");
    let approved = shelf.commit("the change");
    at.run(&["checkout", "-q", TRUNK]);
    shelf.write("README.md", "two\n");
    let moved = shelf.commit("main moved");
    at.run(&["checkout", "-q", "-b", "other"]);
    shelf.write("b.txt", "one\n");
    let other = shelf.commit("another branch");
    let merges = |from: &str| {
        at.run(&["checkout", "-q", "-B", "head", approved.as_str()]);
        at.run(&["merge", "-q", "--no-edit", from]);
        commit_id(&at.head())
    };
    let cache = TempDir::new().expect("a folder");
    let look = Known::new(cache.path()).compared_by(Arc::new(shelf.copies()));
    for (from, taken, held) in [(TRUNK, &moved, true), ("other", &other, false)] {
        let head = merges(from);
        let mut github = FakeGitHub::cloned(&at);
        github.add(URL, head.as_str(), &["a.txt"]);
        github.prs.get_mut(URL).expect("the request").base_sha = Some(moved.clone());
        // GitHub says the contrary, which tells whose answer it is.
        let contrary = if held {
            &mut github.lacks
        } else {
            &mut github.holds
        };
        contrary.insert((
            REPO.to_owned(),
            taken.to_string(),
            format!("refs/heads/{TRUNK}"),
        ));
        for (known, by_copy) in [(look.clone(), true), (look.clone().for_merges(), false)]
        {
            let mut carry = Carry::new(&github, known, Carry::monotonic());
            let heads = carry.heads(&pull(URL), &head).expect("an answer");
            let counts = if held == by_copy {
                vec![approved.clone()]
            } else {
                Vec::new()
            };
            assert_eq!(heads, counts, "{from}, by the copy: {by_copy}");
        }
    }
}

/// An approve on a request of more files than GitHub lists counts at the merge of the base after it, and at none that
/// changes a line of it. Break: compare by GitHub, whose list is cut short, and its reviewer reads all of it again.
#[test]
fn a_review_of_more_files_than_github_lists_counts_at_the_next_commit() {
    let shelf = Shelf::open();
    let at = shelf.origin();
    shelf.write("README.md", "one\n");
    let tip = shelf.commit("start");
    at.run(&["checkout", "-q", "-b", "feature"]);
    for n in 0..320 {
        shelf.write(&format!("files/{n}.txt"), format!("file {n}\n"));
    }
    let read = shelf.commit("many files");
    at.run(&["checkout", "-q", TRUNK]);
    shelf.write("README.md", "two\n");
    let moved = shelf.commit("main moved");
    at.run(&["checkout", "-q", "feature"]);
    at.run(&["merge", "-q", "--no-edit", TRUNK]);
    let merged = commit_id(&at.head());
    shelf.write("files/7.txt", "another\n");
    let edited = shelf.commit("one line more");

    let approve = Verdict {
        sha: Some(read),
        base_sha: Some(tip),
        ..verdict_of("reviewer", Decision::Approve)
    };
    let served = |compare_any: Option<Compare>| {
        let mut github = FakeGitHub::cloned(&at);
        github.add(URL, edited.as_str(), &["files/7.txt"]);
        github.prs.get_mut(URL).expect("the request").base_sha = Some(moved.clone());
        github.compare_any = compare_any;
        github
    };
    let kept = |github: &FakeGitHub, known: Known, sha: &Sha| {
        let mut carry = Carry::new(github, known, Carry::monotonic());
        carry.kept(&pull(URL), sha, &approve).expect("an answer")
    };
    let cache = TempDir::new().expect("a folder");
    let known = || Known::new(cache.path());
    let whole = shelf.compared(&moved, &merged).expect("the copy tells");
    assert!(
        !kept(&served(Some(Arc::unwrap_or_clone(whole))), known(), &merged),
        "GitHub's list is cut short"
    );
    let by_copy = |sha: &Sha| {
        kept(
            &served(None),
            known().compared_by(Arc::new(shelf.copies())),
            sha,
        )
    };
    assert!(by_copy(&merged));
    assert!(!by_copy(&edited));
}

impl Shelf {
    /// Takes the repository and its copy away: what is told from now on was kept.
    fn gone(&self) {
        for folder in [self.origin(), self.copy()] {
            fs::remove_dir_all(folder).expect("it stood");
        }
    }

    /// Two changes in a row, of one file each: the commits before, between and after them.
    fn two_changes(&self) -> [Sha; 3] {
        ["one", "two", "three"].map(|text| {
            self.write("a.txt", numbered(text, 40));
            self.commit(text)
        })
    }
}

/// What git told of two commits is told again without git, the same for each question. Break: keep one of the five answers
/// no more, or keep an answer by one of the two commits alone.
#[test]
fn what_git_told_of_two_commits_is_told_again_without_it() {
    let shelf = Shelf::open();
    let [before, between, after] = shelf.two_changes();
    let copies = shelf.copies();
    let name = repo(REPO);
    let told = || {
        let pairs = [[&before, &between], [&before, &after], [&between, &after]];
        pairs.map(|[base, head]| {
            let pair = (base, head);
            Ok::<_, GitHubError>((
                copies.compare(&name, pair)?,
                copies.fork(&name, pair)?,
                copies.commits(&name, pair)?,
                [
                    copies.holds(&name, head, base)?,
                    copies.holds(&name, base, head)?,
                ],
            ))
        })
    };
    let first = told().map(|one| one.expect("git tells it"));
    let commits: Vec<usize> = first
        .iter()
        .map(|(_, _, commits, _)| commits.len())
        .collect();
    assert_eq!(commits, [1, 2, 1]);
    assert_eq!(first[1].3, [true, false]);
    assert_ne!(first[0].0, first[1].0);
    shelf.gone();
    assert_eq!(told().map(|one| one.expect("it is kept")), first);
    let listed = copies.listed(&name, (&before, &after));
    assert_eq!(listed.expect("the compare tells it"), first[1].0);
    let unasked = copies.compare(&name, (&after, &before));
    assert!(unasked.is_err(), "nobody asked for this pair: {unasked:?}");
}

/// Where two commits part is asked of git once, whichever question on them comes first. Break: keep the fork only where
/// it is asked for by itself.
#[test]
fn a_list_of_the_files_keeps_where_the_two_commits_part() {
    let shelf = Shelf::open();
    let [before, _, after] = shelf.two_changes();
    let copies = shelf.copies();
    let name = repo(REPO);
    let list = copies.listed(&name, (&before, &after));
    let told = list.expect("git tells it").merge_base.clone();
    shelf.gone();
    let fork = copies.fork(&name, (&before, &after));
    assert_eq!(fork.expect("it is kept").as_str(), told);
    assert!(copies.fork(&name, (&after, &before)).is_err());
}

/// The copies of two folders that share where commits part ask git once for a pair, though the second lacks both commits.
/// Break: keep it for each folder apart.
#[test]
fn copies_that_share_their_forks_ask_git_once_for_a_pair() {
    let shelf = Shelf::open();
    let [before, _, after] = shelf.two_changes();
    let mirrors = Mirrors {
        folder: shelf.root.path().join("copies"),
        source: shelf.source(),
        forks: Arc::default(),
    };
    let name = repo(REPO);
    let copy = mirrors.of(&name);
    copy.hold(&[&before, &after]).expect("it is fetched");
    let first = copy.fork(&before, &after).expect("git tells it");
    assert_eq!(first.as_ref(), Some(&before));
    let folder = shelf.root.path().join("others");
    let others = Mirrors {
        folder: folder.clone(),
        ..mirrors.clone()
    };
    let told = others.of(&name).fork(&before, &after);
    assert_eq!(told.expect("it is kept"), first);
    let apart = Mirrors {
        folder,
        forks: Arc::default(),
        ..mirrors
    };
    assert!(apart.of(&name).fork(&before, &after).is_err());
}

/// Of several who ask of one pair at once, one starts git, and nothing stays of their turns. Breaks: ask where commits part
/// without a turn, or compare them or ask whether one holds the other without one; or leave a pair's place in the list.
#[test]
fn several_who_ask_of_a_pair_at_once_start_one_git() {
    const ASKING: usize = 8;
    System::tell_ended(Used::ended);
    let shelf = Shelf::open();
    let [before, between, after] = shelf.two_changes();
    let mirrors = Mirrors {
        folder: shelf.root.path().join("copies"),
        source: shelf.source(),
        forks: Arc::default(),
    };
    let name = repo(REPO);
    let copy = mirrors.of(&name);
    copy.hold(&[&before, &after]).expect("it is fetched");
    let begins = Barrier::new(ASKING);
    let programs = |ask: &(dyn Fn() + Sync)| -> u64 {
        thread::scope(|scope| {
            let asks = (0..ASKING).map(|_| {
                scope.spawn(|| {
                    begins.wait();
                    ask();
                    Used::so_far().programs
                })
            });
            let asks: Vec<_> = asks.collect();
            asks.into_iter().map(|one| one.join().expect("told")).sum()
        })
    };
    let forks = programs(&|| {
        mirrors.of(&name).fork(&before, &after).expect("git tells");
    });
    assert_eq!(forks, 1);
    assert_eq!(mirrors.forks.asked(), 0);

    let copies = Copies::of(mirrors);
    // The first compare asks git for its version too.
    copies.compared(&name, (&before, &after)).expect("told");
    let started = Used::so_far().programs;
    copies.compared(&name, (&before, &between)).expect("told");
    let alone = Used::so_far().programs - started;
    let compares = programs(&|| {
        copies.compared(&name, (&between, &after)).expect("told");
    });
    assert_eq!(compares, alone);

    let started = Used::so_far().programs;
    copies.holds(&name, &between, &before).expect("told");
    let alone = Used::so_far().programs - started;
    let holds = programs(&|| {
        assert!(copies.holds(&name, &after, &between).expect("told"));
    });
    assert_eq!(holds, alone);
}

/// Who reads in the copy again gets the kept compare without git, and a copy made anew is given the commits first.
/// Breaks: compare at each reading; or take the kept compare for a copy that was made anew, and it lacks what is read.
#[test]
fn a_second_reading_compares_nothing_and_finds_its_commits_in_a_copy_made_anew() {
    let shelf = Shelf::open();
    let [before, between, after] = shelf.two_changes();
    let copies = shelf.copies();
    let name = repo(REPO);
    let read = || {
        copies.reading(&name, (&before, &after), |folder, start, compare| {
            let holds = |commit: &Sha| {
                let mut asked = command(folder);
                asked.args(["cat-file", "-e", commit.as_str()]);
                asked.status().expect("git runs").success()
            };
            (compare.clone(), holds(start) && holds(&after))
        })
    };
    let (first, held) = read().expect("git tells it");
    assert!(held);
    fs::remove_dir_all(shelf.copy()).expect("it stood");
    // Another question makes the copy anew, and brings its own two commits alone.
    let other = copies.compare(&name, (&before, &between));
    other.expect("git tells it");
    assert_eq!(read().expect("it is fetched again"), (first.clone(), true));
    let objects = shelf.copy().join("objects");
    fs::rename(&objects, shelf.copy().join("away")).expect("they stood");
    fs::rename(shelf.origin(), shelf.root.path().join("away")).expect("it stood");
    assert_eq!(read().expect("it is kept"), (first, false));
}

/// A head compared with two bases that it left at one commit is compared once, whether its first compare was made or read
/// from disk, and git tells once where it left each of them, whichever start asks. Breaks: keep a compare by the base asked
/// for, in memory or on disk; don't keep on disk where the two part; or don't keep it of one that disk tells.
#[test]
fn two_bases_that_a_head_left_at_one_commit_share_its_compare() {
    let shelf = Shelf::open();
    let [start, head, _] = shelf.two_changes();
    let origin = shelf.origin();
    origin.run(&["checkout", "-q", "-B", "main-goes-on", start.as_str()]);
    let bases = ["b.txt", "c.txt"].map(|file| {
        shelf.write(file, "one\n");
        shelf.commit(file)
    });
    let name = repo(REPO);
    let copies = shelf.copies();
    let first = copies.compared(&name, (&bases[0], &head));
    let first = first.expect("git tells it");
    assert_eq!(first.merge_base, start.as_str());
    copies
        .fork(&name, (&bases[1], &head))
        .expect("the copy brings the other base");

    let (programs, second) = started(|| copies.compared(&name, (&bases[1], &head)));
    assert_eq!((programs, second.expect("it is kept")), (0, first.clone()));

    let copies = shelf.copies();
    let ask = |base| copies.compared(&name, (base, &head));
    let (programs, second) = started(|| ask(&bases[1]));
    assert_eq!(second.expect("disk tells it"), first);
    assert_eq!(programs, 2, "git tells its version and where the two part");

    let copies = shelf.copies();
    let ask = || copies.compared(&name, (&bases[0], &head));
    for base in &bases {
        let copies = shelf.copies();
        let (programs, third) = started(|| copies.compared(&name, (base, &head)));
        assert_eq!(
            (programs, third.expect("disk tells it")),
            (1, first.clone())
        );
    }
    ask().expect("disk tells it");
    shelf.gone();
    assert_eq!(ask().expect("it is kept"), first);
}

/// Where a head left a base is told by disk only of the pair asked for, and only where it reads. Breaks: take a file that is
/// cut, or one of another pair, for an answer; or leave it there.
#[test]
fn where_another_pair_parts_is_no_answer() {
    let shelf = Shelf::open();
    let [start, early, late] = shelf.two_changes();
    let origin = shelf.origin();
    origin.run(&["checkout", "-q", "-B", "main-goes-on", early.as_str()]);
    shelf.write("b.txt", "one\n");
    let base = shelf.commit("b.txt");
    let first = shelf.compared(&base, &late).expect("git tells it");
    assert_eq!(first.merge_base, early.as_str());
    shelf.compared(&start, &late).expect("git tells it");

    let own = shelf.filed().into_iter();
    let own = own.filter(|file| file.to_string_lossy().ends_with(".start.json"));
    let [own] = own.collect::<Vec<_>>().try_into().expect("one start");
    let text = fs::read_to_string(&own).expect("it stands");
    let other = text
        .replace(base.as_str(), late.as_str())
        .replace(early.as_str(), start.as_str());
    for wrong in [&text[..text.len() / 2], &other] {
        fs::write(&own, wrong).expect("it is written");
        let told = shelf.compared(&base, &late);
        assert_eq!(told.expect("git tells it"), first, "{wrong}");
        let (programs, _) = started(|| shelf.compared(&base, &late));
        assert_eq!(programs, 1, "it is written anew: {wrong}");
    }
}

impl Shelf {
    /// The files of the kept compares.
    fn filed(&self) -> Vec<PathBuf> {
        let made_by = fs::read_dir(self.copy().join("told")).expect("a folder");
        let made_by: Vec<_> = made_by.map(|one| one.expect("an entry").path()).collect();
        let [folder] = made_by.as_slice() else {
            panic!("one folder: {made_by:?}")
        };
        let files = fs::read_dir(folder).expect("a folder");
        files.map(|one| one.expect("an entry").path()).collect()
    }
}

/// How many programs `ask` starts, with what it answers.
fn started<T>(ask: impl FnOnce() -> T) -> (u64, T) {
    System::tell_ended(Used::ended);
    let before = Used::so_far().programs;
    let answer = ask();
    (Used::so_far().programs - before, answer)
}

/// A daemon that starts again reads what the last one compared: git is asked for its version alone. Who reads in the copy
/// has git show that it holds the two, once. Breaks: keep the compares in memory alone; take a file for the word that the
/// copy holds the commits; or let a file take that word's place.
#[test]
fn a_new_start_compares_nothing_again() {
    let shelf = Shelf::open();
    let [before, _, after] = shelf.two_changes();
    let first = shelf.compared(&before, &after).expect("git tells it");
    let copies = shelf.copies();
    let name = repo(REPO);
    let again = || copies.compared(&name, (&before, &after));
    let (programs, told) = started(again);
    assert_eq!((programs, told.expect("it is kept")), (1, first));
    assert_eq!(started(again).0, 0);
    let reading = || copies.reading(&name, (&before, &after), |_, _, _| ());
    let (programs, read) = started(reading);
    read.expect("git tells it");
    assert_eq!(programs, 1, "git shows the commits");

    let copies = shelf.copies();
    let reading = || copies.reading(&name, (&before, &after), |_, _, _| ());
    reading().expect("git tells it");
    assert_eq!(started(reading).0, 0, "the copy told where they part");
}

/// Compares made at once in a copy that keeps none of this git are all kept, and those of something else go. Each round is
/// a start of its own, and the many files of the others keep their folder going while the rest come. Break: remove the
/// folder of them all before the own one is made.
#[test]
fn compares_made_at_once_at_a_first_start_are_all_kept() {
    const AT_ONCE: usize = 8;
    const ROUNDS: usize = 5;
    let shelf = Shelf::open();
    let [base, ..] = shelf.two_changes();
    let heads: Vec<Sha> = (0..AT_ONCE)
        .map(|n| {
            shelf.write("b.txt", numbered("more", n + 1));
            shelf.commit("more")
        })
        .collect();
    let name = repo(REPO);
    for head in &heads {
        let held = shelf.copies().holds(&name, head, &base);
        assert!(held.expect("git tells it"));
    }
    let told = shelf.copy().join("told");
    let mut wanted: Vec<String> = heads
        .iter()
        .map(|head| format!("{base}-{head}.json"))
        .collect();
    wanted.sort();
    for round in 0..ROUNDS {
        fs::remove_dir_all(&told).if_there().expect("it goes");
        let others = told.join("others");
        fs::create_dir_all(&others).expect("a folder");
        for n in 0..500 {
            fs::write(others.join(n.to_string()), "").expect("a file");
        }
        let copies = shelf.copies();
        let together = Barrier::new(AT_ONCE);
        thread::scope(|threads| {
            for head in &heads {
                threads.spawn(|| {
                    together.wait();
                    let compared = copies.compared(&name, (&base, head));
                    compared.expect("git tells it");
                });
            }
        });
        let mut kept: Vec<String> = shelf
            .filed()
            .iter()
            .map(|file| file.file_name().expect("a name").to_string_lossy().into())
            .collect();
        kept.sort();
        assert_eq!(kept, wanted, "round {round}");
    }
}

/// A kept compare counts for the git and the pair it was made of alone, and only where it reads. Breaks: leave git's
/// version out of the folder's name; leave the folders of others there; take a file that is cut for an answer; or don't
/// compare the pair in it with the one asked for.
#[test]
fn a_kept_compare_of_something_else_is_made_again() {
    let shelf = Shelf::open();
    let [before, between, after] = shelf.two_changes();
    let name = repo(REPO);
    let first = shelf.compared(&before, &after).expect("git tells it");
    let made_again = |copies: Copies| {
        let (programs, told) = started(|| copies.compared(&name, (&before, &after)));
        assert_eq!(told.expect("git tells it"), first);
        programs > 1
    };
    assert!(!made_again(shelf.copies()));

    let [own] = shelf.filed().try_into().expect("one file");
    let text = fs::read(&own).expect("it stands");
    fs::write(&own, &text[..text.len() / 2]).expect("it is cut");
    assert!(made_again(shelf.copies()));

    shelf.compared(&before, &between).expect("git tells it");
    let other = shelf.filed().into_iter().find(|file| *file != own);
    fs::copy(other.expect("the other pair"), &own).expect("it is written");
    assert!(made_again(shelf.copies()));

    let shaped = shelf.copies().filed_as(|| Ok("another shape".to_owned()));
    assert!(made_again(shaped));
    assert!(
        made_again(shelf.copies()),
        "the other shape's folder is gone"
    );

    let newer = shelf.root.path().join("newer-git");
    fs::write(&newer, "#!/bin/sh\necho git version 99\n").expect("a program");
    fs::set_permissions(&newer, Permissions::from_mode(0o755)).expect("it runs");
    assert!(made_again(shelf.copies().filed_by(&newer)));
    assert_eq!(shelf.filed().len(), 1);
}

/// The kept compares of a copy take so many bytes of the disk at most, whole blocks, and the one asked for longest ago goes.
/// Breaks: count nothing, or the bytes of their text alone;
/// or let the one written first go, though it was asked for again.
#[test]
fn the_compares_on_disk_hold_so_many_bytes_at_most() {
    let shelf = Shelf::open();
    let [before, between, after] = shelf.two_changes();
    let name = repo(REPO);
    for pair in [(&before, &between), (&between, &after)] {
        shelf.compared(pair.0, pair.1).expect("git tells it");
    }
    let bytes = |file: &PathBuf| {
        let bytes = fs::metadata(file).expect("it stands").len();
        bytes.next_multiple_of(4096)
    };
    let held = shelf.filed();
    let (one, both) = (bytes(&held[0]), held.iter().map(bytes).sum::<u64>());
    let copies = || shelf.copies().filing(both + one / 2);
    copies()
        .compared(&name, (&before, &between))
        .expect("it is kept");
    copies()
        .compared(&name, (&before, &after))
        .expect("git tells it");
    let kept = |pair| started(|| copies().compared(&name, pair)).0 == 1;
    assert_eq!(shelf.filed().len(), 2);
    assert!(kept((&before, &between)));
    assert!(kept((&before, &after)));
}

/// A list asked without its lines is kept too, and never told as a compare with them. Break: keep both in one place.
#[test]
fn a_list_that_is_kept_is_no_compare() {
    let shelf = Shelf::open();
    let [before, between, after] = shelf.two_changes();
    let copies = shelf.copies();
    let name = repo(REPO);
    let list = || copies.listed(&name, (&before, &after));
    let first = list().expect("git tells it");
    assert_eq!(first.files[0].patch, None);
    let compare = copies.compare(&name, (&before, &after));
    assert!(compare.expect("git tells it").files[0].patch.is_some());

    let list = || copies.listed(&name, (&between, &after));
    let first = list().expect("git tells it");
    shelf.gone();
    assert_eq!(list().expect("it is kept"), first);
    assert!(copies.compare(&name, (&between, &after)).is_err());
}

/// Breaks: look on disk for a compare with its lines alone; or keep those with the list, where no bound counts them.
#[test]
fn a_list_of_the_files_is_told_by_a_compare_on_disk() {
    let shelf = Shelf::open();
    let [before, _, after] = shelf.two_changes();
    let first = shelf.compared(&before, &after).expect("git tells it");
    let copies = shelf.copies().holding(1);
    let list = || copies.listed(&repo(REPO), (&before, &after));
    let (programs, listed) = started(list);
    let mut without = Compare::clone(&first);
    for file in &mut without.files {
        assert!(file.patch.take().is_some(), "{file:?}");
    }
    assert_eq!(
        (programs, listed.expect("it is kept")),
        (1, Arc::new(without))
    );
    let holds = |newer, older| copies.holds(&repo(REPO), newer, older);
    let (programs, held) =
        started(|| (holds(&after, &before).ok(), holds(&before, &after).ok()));
    assert_eq!((programs, held), (0, (Some(true), Some(false))));
}

/// Breaks: ask git for a text that it told; keep it by its path alone; or ask again for a file that is not there.
#[test]
fn a_text_is_asked_of_git_once() {
    let shelf = Shelf::open();
    shelf.write("a.txt", "one\n");
    shelf.write("b.txt", "b\n");
    let first = shelf.commit("start");
    shelf.write("a.txt", "two\n");
    let second = shelf.commit("the change");
    let copies = shelf.copies();
    let text = |at: &Sha, path: &str| {
        let texts = copies.texts(&repo(REPO), at, &[path]).expect("git tells");
        texts[path].clone()
    };
    let told = || {
        [
            text(&first, "a.txt"),
            text(&second, "a.txt"),
            text(&first, "none"),
        ]
    };
    let one = told();
    assert_eq!(
        one,
        [Some("one\n".to_owned()), Some("two\n".to_owned()), None]
    );
    assert_eq!(started(told), (0, one));
    let both = ["a.txt", "b.txt"];
    let (programs, texts) = started(|| copies.texts(&repo(REPO), &first, &both));
    let texts = texts.expect("git tells the other");
    let texts = both.map(|path| texts[path].as_deref());
    assert_eq!((programs, texts), (2, [Some("one\n"), Some("b\n")]));
}

/// Breaks: keep every text that was read; or count the text alone, without its path.
#[test]
fn the_texts_that_are_kept_take_so_many_bytes_at_most() {
    let shelf = Shelf::open();
    shelf.write("a.txt", "one\n");
    shelf.write("b.txt", "two\n");
    let head = shelf.commit("start");
    // One of them with its path takes 9.
    let copies = shelf.copies().holding(10);
    let asks = |path| started(|| copies.texts(&repo(REPO), &head, &[path]).is_ok()).0;
    assert!(asks("a.txt") > 0);
    assert_eq!(asks("a.txt"), 0);
    assert!(asks("b.txt") > 0);
    assert_eq!(asks("b.txt"), 0);
    assert!(asks("a.txt") > 0, "it left for the other");
}

/// The place of a ref is a file of the copy itself. Breaks: ask git for it; or look for a checkout above the copy, whose
/// branch has the same name.
#[test]
fn a_branch_of_a_copy_is_read_from_its_own_files() {
    let shelf = Shelf::open();
    shelf.write("a.txt", "one\n");
    let head = shelf.commit("start");
    let above = shelf.root.path().to_owned();
    above.init(TRUNK);
    fs::write(above.join("b.txt"), "other\n").expect("a file");
    above.commit_paths(&["b.txt"], "another repository");
    let mirrors = Mirrors {
        folder: shelf.root.path().join("copies"),
        source: shelf.source(),
        forks: Arc::default(),
    };
    let name = repo(REPO);
    let copy = mirrors.of(&name);
    copy.fetch(&[TRUNK.to_owned()].into(), &BTreeSet::new())
        .expect("it is fetched");
    let (programs, at) = started(|| copy.base(TRUNK));
    assert_eq!((programs, at.expect("the branch")), (0, head));
}

/// Breaks: count no bytes, and long patches fill the memory of a program that runs for days; or let go of a pair while there
/// is room for all, and each look reads every one of them again.
#[test]
fn the_kept_compares_hold_so_many_bytes_at_most() {
    for (most, kept) in [
        (Some(1), [false, false]),
        (Some(1100), [false, true]),
        (None, [true, true]),
    ] {
        let shelf = Shelf::open();
        let [before, between, after] = shelf.two_changes();
        let copies = shelf.copies();
        let copies = match most {
            Some(most) => copies.holding(most),
            None => copies,
        };
        let name = repo(REPO);
        let pairs = [(&before, &between), (&between, &after)];
        for pair in pairs {
            let compare = copies.compare(&name, pair).expect("git tells it");
            let length = compare.files[0].patch.as_ref().map(String::len);
            assert!(
                length.is_some_and(|bytes| (550..1100).contains(&bytes)),
                "{length:?}"
            );
        }
        shelf.gone();
        let told = pairs.map(|pair| copies.compare(&name, pair).is_ok());
        assert_eq!(told, kept, "{most:?} bytes at most");
    }
}

/// What stands at a path: a plain file, a program or a link, each with the same content.
#[derive(Clone, Copy, Debug)]
enum Stands {
    Plain,
    Program,
    Link,
}

impl Shelf {
    fn stands(&self, path: &str, as_what: Stands) -> Sha {
        let at = self.origin().join(path);
        fs::remove_file(&at).ok();
        match as_what {
            Stands::Link => symlink("target", &at).expect("a link"),
            Stands::Plain | Stands::Program => {
                self.write(path, "target");
                let mode = if matches!(as_what, Stands::Program) {
                    0o755
                } else {
                    0o644
                };
                fs::set_permissions(&at, Permissions::from_mode(mode)).expect("its mode");
            }
        }
        self.commit(&format!("{as_what:?}"))
    }
}

/// A change of a file's kind calls its reviewers again. Break: name each change of kind alike, and the file that was approved
/// as one kind and stands as another is in no step; or count `later`, which the request leaves alone until then, as one
/// that it changed before.
#[test]
fn a_file_approved_as_one_kind_is_read_again_as_another() {
    use Stands::{
        Link,
        Plain,
        Program,
    };
    for [start, approved, now] in [
        [Plain, Program, Link],
        [Link, Plain, Program],
        [Program, Plain, Link],
        [Program, Link, Plain],
    ] {
        let shelf = Shelf::open();
        shelf.stands("later", Plain);
        let tip = shelf.stands("run", start);
        shelf.origin().run(&["checkout", "-q", "-b", "feature"]);
        let read = shelf.stands("run", approved);
        shelf.write("beside.txt", "more\n");
        let kept = shelf.commit("beside it");
        shelf.stands("later", Program);
        let head = shelf.stands("run", now);
        let approve = Verdict {
            sha: Some(read),
            base_sha: Some(tip.clone()),
            ..verdict_of("reviewer", Decision::Approve)
        };
        let brought = |sha: &Sha| {
            let mut github = FakeGitHub::cloned(shelf.origin());
            github.add(URL, sha.as_str(), &["run"]);
            github.prs.get_mut(URL).expect("the request").base_sha = Some(tip.clone());
            let cache = TempDir::new().expect("a folder");
            let known = Known::new(cache.path()).compared_by(Arc::new(shelf.copies()));
            let mut carry = Carry::new(&github, known, Carry::monotonic());
            let step = carry
                .step(&pull(URL), sha, &approve)
                .expect("an answer")
                .expect("a step");
            (step.changed, step.new)
        };
        let names = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
        assert_eq!(
            brought(&kept),
            (names(&[]), names(&["beside.txt"])),
            "{approved:?} stays"
        );
        assert_eq!(
            brought(&head),
            (names(&["run"]), names(&["beside.txt", "later"])),
            "{approved:?}, then {now:?}"
        );
    }
}

/// A source that does not answer in time is asked once for two questions: the second goes to GitHub at once. Break: keep
/// no word of the fetch that ran out of time, and the second question waits as long again and asks the source again.
#[test]
fn a_source_that_does_not_answer_in_time_is_asked_once_for_two_questions() {
    let silent = TcpListener::bind("127.0.0.1:0").expect("a port");
    silent
        .set_nonblocking(true)
        .expect("a listener that does not wait");
    let folder = TempDir::new().expect("a folder");
    let copies = Copies::of(Mirrors {
        folder: folder.path().join("copies"),
        source: Source {
            address: format!("git://{}/", silent.local_addr().expect("its address")),
            protocol: "git",
            login: FetchLogin::Nobody,
            checkouts: Default::default(),
        },
        forks: Arc::default(),
    })
    .fetching_within(Duration::from_secs(1));
    let (base, head) = (commit_id(&"a".repeat(40)), commit_id(&"b".repeat(40)));

    let first = copies
        .compared(&repo(REPO), (&base, &head))
        .expect_err("no answer");
    let second = copies
        .compared(&repo(REPO), (&base, &head))
        .expect_err("not asked");

    assert!(first.late(), "{first}");
    assert!(
        matches!(second, GitHubError::Resting { .. }) && !second.answered(),
        "{second}"
    );
    let mut asked = 0;
    loop {
        match silent.accept() {
            Ok(_) => asked += 1,
            Err(e) if e.kind() == ErrorKind::WouldBlock => break,
            Err(e) => panic!("{e}"),
        }
    }
    assert_eq!(asked, 1);
}
