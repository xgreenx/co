//! What a shelf answers by the indexes that the version before made.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    io::Write as _,
    path::{
        Path,
        PathBuf,
    },
    slice,
};

use co_callers::{
    Answer,
    MAKER,
    MainBranch,
    NoIndex,
    Shelf,
};
use co_core::{
    Sha,
    System,
};
use flate2::{
    Compression,
    write::GzEncoder,
};
use jiff::Timestamp;
use tempfile::TempDir;

use crate::code::Post;

/// The files of a shelf, as the version of co before left them.
pub(crate) trait Update {
    /// Has each index that this version made be one of the version `before`.
    fn update(&self, before: &str);

    /// The names of the files.
    fn names(&self) -> BTreeSet<String>;
}

impl Update for Path {
    fn update(&self, before: &str) {
        for name in self.names() {
            let older = name.replace(MAKER, before);
            fs::rename(self.join(&name), self.join(older)).expect("renamed");
        }
    }

    fn names(&self) -> BTreeSet<String> {
        let files = fs::read_dir(self).expect("the folder");
        files
            .map(|file| file.expect("a file").file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .collect()
    }
}

/// A request at `head` whose branch began at `base`, and the newest commit of main, each with an index.
struct Case {
    post: Post,
    state: TempDir,
    shelf: Shelf,
    base: Sha,
    head: Sha,
    main: Sha,
}

impl Case {
    fn new() -> Case {
        let (post, state) = (Post::new(), tempfile::tempdir().expect("a folder"));
        let shelf = Shelf::of(state.path(), &"a/post".parse().expect("a repository"));
        let [head, main] = [4, 5].map(|n| {
            post.change(&[("    size();\n", &format!("    size();\n    {n};\n"))])
        });
        let newest = MainBranch::At(main.clone());
        shelf.keep_main(&newest).expect("kept");
        let base = post.base.clone();
        let case = Case {
            post,
            state,
            shelf,
            base,
            head,
            main,
        };
        for commit in [&case.base, &case.head, &case.main] {
            case.keep(commit);
        }
        case
    }

    fn keep(&self, commit: &Sha) {
        let base = (*commit == self.head).then_some(&self.base);
        let index = self.post.index_now(commit);
        self.shelf.keep(&index, base).expect("kept");
    }

    fn folder(&self) -> PathBuf {
        self.state.path().join("indexes/a/post")
    }

    /// Lets go what the one request does not need.
    fn drop_rest(&self) {
        let heads = slice::from_ref(&self.head).iter().cloned().collect();
        self.shelf
            .keep_only(&heads, &BTreeMap::new())
            .expect("kept");
    }

    fn answers(&self) -> bool {
        let asked = self.post.asked(&self.base, &self.head);
        let answer = self.shelf.reaches(&asked, &System::default());
        matches!(answer.expect("an answer"), Answer::Reaches(_))
    }

    /// The commits whose older index is there.
    fn older(&self, before: &str) -> BTreeSet<Sha> {
        let names = self.folder().names().into_iter();
        names
            .filter(|name| name.contains(before))
            .filter_map(|name| name.split('.').next()?.parse().ok())
            .collect()
    }
}

/// Breaks: answer nothing after an update; take an older index for this version's, so that none is made; let one go before
/// this version read the same commit, or the base of a head before the head; or keep one beside this version's.
#[test]
fn an_older_index_answers_until_its_commit_is_read_again() {
    let case = Case::new();
    let [base, head, main] = [&case.base, &case.head, &case.main].map(Sha::clone);
    case.folder().update("before");
    let all = BTreeSet::from([base.clone(), head.clone(), main.clone()]);
    case.drop_rest();
    assert_eq!(case.older("before"), all);
    assert!(case.answers());
    for commit in &all {
        let is_due = case.shelf.is_due(commit, Timestamp::UNIX_EPOCH);
        assert!(is_due.expect("a look"), "this version did not read it");
    }

    case.keep(&main);
    case.drop_rest();
    let request = BTreeSet::from([base.clone(), head.clone()]);
    assert_eq!(case.older("before"), request, "main is read");
    case.keep(&base);
    case.drop_rest();
    assert_eq!(case.older("before"), request, "the head is not read");
    assert!(case.answers());

    let waits = NoIndex::NotNow {
        why: "no room".to_owned(),
        again: Timestamp::MAX,
    };
    case.shelf
        .keep_none(&head, Some(&base), waits)
        .expect("kept");
    case.drop_rest();
    assert!(case.answers(), "what stands in the way may pass");
    case.keep(&head);
    case.drop_rest();
    assert_eq!(case.older("before"), BTreeSet::new());
    assert!(case.answers());
}

/// Breaks: read a file of another form; fail at one that does not read, which this version makes anew anyway; or keep more
/// than one older index of a commit, a version each.
#[test]
fn an_older_index_that_does_not_read_is_none() {
    let case = Case::new();
    let folder = case.folder();
    folder.update("first");
    for commit in [&case.base, &case.head, &case.main] {
        case.keep(commit);
    }
    folder.update("second");
    case.drop_rest();
    assert_eq!(case.older("first"), BTreeSet::new());
    assert_eq!(case.older("second").len(), 3);
    assert!(case.answers());

    let head = |form: u32| folder.join(format!("{}.{form}-second.gz", case.head));
    let index = fs::read(head(1)).expect("an index");
    let note = r#"{"v1":{"base":null,"reading":{"index":{"unread":{}}}}}"#;
    for text in [
        "{\"v2\":[]}\n{}".to_owned(),
        format!("{note}\n{{\"v2\":[]}}"),
    ] {
        let file = fs::File::create(head(1)).expect("a file");
        let mut packed = GzEncoder::new(file, Compression::fast());
        packed.write_all(text.as_bytes()).expect("written");
        packed.finish().expect("packed");
        assert!(!case.answers(), "{text}");
    }
    fs::remove_file(head(1)).expect("gone");
    fs::write(head(0), index).expect("written");
    assert!(!case.answers());
    case.drop_rest();
    assert!(!head(0).exists());
}

/// Breaks: ask the shelf of our requests for a stranger's head after an update, or let its older index go.
#[test]
fn a_stranger_s_older_index_answers_too() {
    let case = Case::new();
    let stranger_s = case.shelf.stranger_s(7);
    let head = case
        .post
        .change(&[("    size();\n", "    size();\n    6;\n")]);
    let index = case.post.index_now(&head);
    stranger_s.keep(&index, Some(&case.base)).expect("kept");
    let folder = case.folder().join("strangers/7");
    folder.update("before");
    case.folder().update("before");
    let strangers = BTreeMap::from([(7, head.clone())]);
    let asked = case.post.asked(&case.base, &head);
    let answers = || {
        let telling = case.shelf.clone().telling(7, &head).expect("a look");
        let answer = telling.reaches(&asked, &System::default());
        matches!(answer.expect("an answer"), Answer::Reaches(_))
    };
    case.keep(&case.main);
    case.shelf
        .keep_only(&BTreeSet::new(), &strangers)
        .expect("kept");
    assert!(answers());
    assert_eq!(case.older("before"), [case.base.clone()].into());

    case.keep(&case.base);
    stranger_s.keep(&index, Some(&case.base)).expect("kept");
    case.shelf
        .keep_only(&BTreeSet::new(), &strangers)
        .expect("kept");
    assert!(answers());
    assert_eq!(case.older("before"), BTreeSet::new());
    assert!(folder.names().iter().all(|name| !name.contains("before")));
}
