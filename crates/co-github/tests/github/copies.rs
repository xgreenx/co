//! What two commits differ by, as the daemon's copy of their repository tells it, and which reviews count by that.

use std::{
    collections::HashMap,
    fs::{
        self,
        File,
        Permissions,
    },
    os::unix::fs::{
        PermissionsExt as _,
        symlink,
    },
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        atomic::{
            AtomicUsize,
            Ordering,
        },
    },
};

use co_core::{
    Decision,
    IfThere as _,
    Repo as Name,
    Sha,
    Verdict,
};
use co_fixtures::{
    github::{
        FakeGitHub,
        REPO,
        Repo as _,
        TRUNK,
    },
    tasks::{
        URL,
        commit_id,
        pull,
        verdict_of,
    },
};
use co_github::{
    Carry,
    Compare,
    Copies,
    FetchLogin,
    FileDiff,
    GitHubError,
    Known,
    Mirrors,
    Source,
    TellsCompares,
    carry::KEPT_PATCHES,
};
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
            source: Source {
                address: format!("file://{}/", self.root.path().join("origin").display()),
                protocol: "file",
                login: FetchLogin::Nobody,
            },
        })
    }

    fn compared(&self, base: &Sha, head: &Sha) -> Result<Compare, GitHubError> {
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

/// `text` numbered from one, `lines` lines of it.
fn numbered(text: &str, lines: usize) -> String {
    (1..=lines).map(|n| format!("{text} {n}\n")).collect()
}

/// Each kind of change reads as GitHub has it. Breaks, each in turn: decode a patch that is no text, and two binary files
/// that differ read alike; give a file whose mode changes its patch, and the mode is hidden; or take the raw list's first path
/// of a rename for the new one.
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
        !kept(&served(Some(whole)), known(), &merged),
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

/// Tells of each pair one file whose patch is `0` bytes long, and counts the questions.
#[derive(Debug)]
struct Long(usize, AtomicUsize);

impl TellsCompares for Long {
    fn compare(&self, _: &Name, (base, _): (&Sha, &Sha)) -> Result<Compare, GitHubError> {
        self.1.fetch_add(1, Ordering::Relaxed);
        let file = FileDiff {
            filename: "a.txt".to_owned(),
            status: "modified".to_owned(),
            previous_filename: None,
            blob: None,
            patch: Some(" ".repeat(self.0)),
            changes: 0,
        };
        Ok(Compare {
            files: vec![file],
            merge_base: base.to_string(),
        })
    }

    fn holds(&self, _: &Name, _: &Sha, _: &Sha) -> Result<bool, GitHubError> {
        Ok(false)
    }

    fn texts(
        &self,
        _: &Name,
        _: &Sha,
        _: &[&str],
    ) -> Result<HashMap<String, Option<String>>, GitHubError> {
        Ok(HashMap::new())
    }
}

/// Breaks: count no bytes, and long patches fill the memory of a program that runs for days; or let go of a pair while there
/// is room for all, and each look reads every one of them again.
#[test]
fn the_kept_compares_hold_so_many_bytes_at_most() {
    let github = FakeGitHub::cloned(Path::new("."));
    let cache = TempDir::new().expect("a folder");
    let ids: Vec<Sha> = ["a", "b", "c", "d"]
        .map(|one| commit_id(&one.repeat(40)))
        .to_vec();
    let long = KEPT_PATCHES * 2 / 3;
    for (bytes, most, asked) in [
        (KEPT_PATCHES / 8, None, 2),
        (long, None, 4),
        (long, Some(2 * long), 2),
    ] {
        let long = Arc::new(Long(bytes, AtomicUsize::new(0)));
        let known = Known::new(cache.path()).compared_by(long.clone());
        let known = match most {
            Some(most) => known.holding(most),
            None => known,
        };
        let mut carry = Carry::new(&github, known, Carry::monotonic());
        for _ in 0..2 {
            for [base, head] in [[&ids[0], &ids[1]], [&ids[2], &ids[3]]] {
                let verdict = Verdict {
                    sha: Some(head.clone()),
                    base_sha: Some(base.clone()),
                    ..verdict_of("reviewer", Decision::Approve)
                };
                assert!(
                    carry
                        .same(&repo(REPO), base, head, &verdict)
                        .expect("the same pair twice")
                );
            }
        }
        assert_eq!(
            long.1.load(Ordering::Relaxed),
            asked,
            "{bytes} bytes a compare, {most:?} at most"
        );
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
/// as one kind and stands as another is in no step; or count one whose kind first changes later as new, and the paths that
/// call a reviewer back for what it read miss it.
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
            (names(&["later", "run"]), names(&["beside.txt"])),
            "{approved:?}, then {now:?}"
        );
    }
}
