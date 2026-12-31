//! What a shelf answers by the indexes that the version before made.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs::{
        self,
        Permissions,
    },
    io::Write as _,
    os::unix::fs::PermissionsExt as _,
    path::{
        Path,
        PathBuf,
    },
    slice,
    time::{
        Duration,
        SystemTime,
    },
};

use co_callers::{
    Answer,
    Index,
    MAKER,
    NoIndex,
    ReadBy,
    Reading,
    Shelf,
    Why,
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
        let newest = main.clone();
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

/// Breaks: put an index that lacks one part in the place of one that lacks another, or leave out when either is made again;
/// let the whole one wait behind them; or blame a change for what its base lacks until the next try.
#[test]
fn an_index_that_reads_less_replaces_none() {
    let state = tempfile::tempdir().expect("a folder");
    let shelf = Shelf::of(state.path(), &"a/post".parse().expect("a repository"));
    let [base, head] = ["a", "b"].map(|letter| {
        let commit: Sha = letter.repeat(40).parse().expect("a commit");
        commit
    });
    let index = |commit: &Sha, files: &[&str], unread: &str| {
        let text = format!(
            r#"{{"commit":"{commit}","items":[],"files":{files:?},"unread":{{{unread}}}}}"#
        );
        Index::read(text.as_bytes()).expect("an index")
    };
    let kept = |commit| match shelf.note(commit).expect("a look").map(|one| one.reading) {
        Some(Reading::Index { unread, again, .. }) => (unread.len(), again),
        other => panic!("{other:?}"),
    };
    let later = |hours: u64| Timestamp::UNIX_EPOCH + Duration::from_secs(hours * 3600);
    let fault = r#""No Rust":"error""#;

    let both = index(&base, &["a.rs", "b.ts"], "");
    let less = index(&base, &["a.rs"], fault);
    shelf.keep_until(&both, None, Some(later(1))).expect("kept");
    shelf.keep_until(&less, None, Some(later(2))).expect("kept");
    assert_eq!(kept(&base), (0, Some(later(2))));
    shelf
        .keep(&index(&head, &["b.ts"], fault), Some(&base))
        .expect("kept");
    assert_eq!(shelf.fault(&head, None).expect("a look"), None);

    shelf
        .keep(&index(&base, &["a.rs"], ""), None)
        .expect("kept");
    assert_eq!(kept(&base), (0, None));
    let blamed = shelf.fault(&head, None).expect("a look");
    assert_eq!(blamed.as_deref(), Some("- No Rust: error"));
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
        let is_due = case.shelf.is_due(commit, None, Timestamp::UNIX_EPOCH);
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

/// Breaks: let the index of a reviewed head go once its request is closed, by an update, its age or the room; have it take the
/// room of the others; keep an older one beside this version's; or keep a stranger's other heads with it.
#[test]
fn the_index_of_a_reviewed_head_stays_without_its_request() {
    let case = Case::new();
    let stranger_s = case.shelf.stranger_s(7);
    for commit in [&case.head, &case.main] {
        let index = case.post.index_now(commit);
        stranger_s.keep(&index, None).expect("kept");
    }
    let none = (&BTreeSet::new(), &BTreeMap::new());
    let reviewed = BTreeMap::from([(7, BTreeSet::from([case.head.clone()]))]);
    let drop_rest = || {
        case.shelf
            .keep_with_reviewed(none, &reviewed)
            .expect("kept");
    };
    case.folder().update("before");
    case.folder().join("strangers/7").update("before");
    case.keep(&case.main);
    drop_rest();
    assert_eq!(case.older("before"), [case.head.clone()].into());
    assert!(case.answers());
    let its = case.folder().join("strangers/7").names();
    assert_eq!(its.len(), 1, "{its:?}");
    assert!(its.iter().all(|name| name.starts_with(case.head.as_str())));

    case.keep(&case.head);
    case.keep(&case.base);
    let names = case.folder().names();
    let mut own = names
        .iter()
        .filter(|name| name.starts_with(case.head.as_str()) && !name.contains("before"));
    let own = case.folder().join(own.next().expect("it is kept"));
    let file = fs::File::options().write(true).open(&own).expect("a file");
    file.set_len(300 << 20).expect("grown");
    file.set_modified(SystemTime::now() - Duration::from_secs(200 * 3600))
        .expect("set back");
    drop_rest();
    assert_eq!(case.older("before"), BTreeSet::new());
    assert!(own.exists());
    assert!(case.shelf.holds(&case.base).expect("a look"), "it has room");

    case.shelf.keep_only(none.0, none.1).expect("kept");
    assert!(!own.exists() && !case.folder().join("strangers/7").exists());
}

/// Breaks: let the indexes of reviewed heads take any room, those of an older maker too, and a busy repository fills the disk; or
/// let the newest go first.
#[test]
fn the_indexes_of_reviewed_heads_have_a_room_of_their_own() {
    let case = Case::new();
    let index_of = |commit: &Sha| {
        let names = case.folder().names().into_iter();
        let mut its = names.filter(|name| name.starts_with(commit.as_str()));
        case.folder().join(its.next().expect("it is kept"))
    };
    let judged = [&case.base, &case.head];
    let files = judged.map(index_of);
    for (hours, file) in [2, 1].into_iter().zip(&files) {
        let file = fs::File::options().write(true).open(file).expect("a file");
        file.set_len(400 << 20).expect("grown");
        let written = SystemTime::now() - Duration::from_secs(hours * 3600);
        file.set_modified(written).expect("set back");
    }
    let reviewed = BTreeMap::from([(7, judged.map(Sha::clone).into())]);
    let stay = || {
        let none = (&BTreeSet::new(), &BTreeMap::new());
        case.shelf
            .keep_with_reviewed(none, &reviewed)
            .expect("kept");
        files.each_ref().map(|file| file.exists())
    };
    assert_eq!(stay(), [true, true]);
    let newer = fs::File::options().write(true).open(&files[1]);
    newer.expect("a file").set_len(700 << 20).expect("grown");
    assert_eq!(stay(), [false, true], "the oldest goes");

    // Those of an older maker are in the same room.
    case.folder().update("before");
    case.keep(&case.main);
    case.keep(&case.base);
    let own = fs::File::options().write(true).open(index_of(&case.base));
    own.expect("a file").set_len(400 << 20).expect("grown");
    stay();
    assert_eq!(case.older("before"), BTreeSet::new());
    assert!(case.shelf.holds(&case.base).expect("a look"));
}

/// Writes `text` to `file`, packed as an index is.
fn write(file: &Path, text: &str) {
    let mut packed =
        GzEncoder::new(fs::File::create(file).expect("a file"), Compression::fast());
    packed.write_all(text.as_bytes()).expect("written");
    packed.finish().expect("packed");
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
    let index = fs::read(head(10)).expect("an index");
    let note = r#"{"v1":{"base":null,"reading":{"index":{"unread":{}}}}}"#;
    for text in [
        "{\"v2\":[]}\n{}".to_owned(),
        format!("{note}\n{{\"v2\":[]}}"),
    ] {
        write(&head(10), &text);
        assert!(!case.answers(), "{text}");
    }
    for length in [0, index.len() / 2] {
        fs::write(head(10), &index[..length]).expect("written");
        case.drop_rest();
        assert!(!case.answers(), "{length} bytes, as a power cut leaves it");
    }
    fs::write(head(10), &index).expect("written");
    write(
        &folder.join(format!("{}.10-second.gz", case.base)),
        "{\"v2\":[]}\n{}",
    );
    assert!(case.answers(), "the head reads, and its base does not");
    fs::remove_file(head(10)).expect("gone");
    fs::write(head(6), index).expect("written");
    assert!(!case.answers());
    case.drop_rest();
    assert!(!head(6).exists());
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

/// Breaks: keep the older indexes of a repository whose main nobody reads, which no reading of it ends; or refuse the word of an
/// older version that none is read.
#[test]
fn the_older_indexes_go_where_no_main_is_read() {
    let case = Case::new();
    case.folder().update("before");
    let unread = r#"{"v1":{"unread":"no such branch"}}"#;
    fs::write(case.folder().join("main.json"), unread).expect("written");
    case.drop_rest();
    let request = BTreeSet::from([case.base.clone(), case.head.clone()]);
    assert_eq!(case.older("before"), request);
    assert!(case.answers());
}

/// Breaks: while main waits for its reading, keep older indexes that no request needs beyond the room of all, or beyond their
/// days; or let those of a request go for either.
#[test]
fn the_older_indexes_have_as_much_room_as_the_others() {
    const ROOM: u64 = 256 * 1024 * 1024;
    let case = Case::new();
    case.folder().update("before");
    let file = |commit: &Sha| {
        let path = case.folder().join(format!("{commit}.10-before.gz"));
        fs::File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(path)
            .expect("a file")
    };
    let days = |days: u64| SystemTime::now() - Duration::from_secs(days * 24 * 60 * 60);
    let [large, aged] =
        ["1", "2"].map(|n| n.repeat(40).parse::<Sha>().expect("a commit"));
    // It takes no room on the disk.
    file(&large).set_len(ROOM).expect("large");
    file(&large).set_modified(days(1)).expect("a day old");
    file(&aged).set_modified(days(5)).expect("aged");
    file(&case.head).set_modified(days(5)).expect("aged");
    let all = [&case.base, &case.head, &case.main].map(Sha::clone);
    case.drop_rest();
    assert_eq!(case.older("before"), BTreeSet::from(all));

    file(&large).set_len(ROOM / 2).expect("smaller");
    file(&large).set_modified(days(1)).expect("a day old");
    case.drop_rest();
    assert!(case.older("before").contains(&large), "it has room");
}

/// Break: take an index that the system keeps from being read for a damaged one, and let it go.
#[test]
fn an_index_that_may_not_be_read_stays() {
    let case = Case::new();
    let names = case.folder().names().into_iter();
    let mut own = names.filter(|name| name.starts_with(case.main.as_str()));
    let file = case.folder().join(own.next().expect("the index of main"));
    let allow = |mode| {
        fs::set_permissions(&file, Permissions::from_mode(mode)).expect("set");
    };
    allow(0o000);
    assert!(case.shelf.holds(&case.main).is_err());
    allow(0o600);
    assert!(case.shelf.holds(&case.main).expect("a look"));
}

/// Breaks: take a head for unread since a new version has not read it; or for answered without the commit that it is compared
/// with.
#[test]
fn a_head_is_answered_by_any_maker_that_has_its_base() {
    let case = Case::new();
    let answers = |head: &Sha| case.shelf.answers(head).expect("a look");
    assert!(answers(&case.head));
    case.folder().update("before");
    assert!(answers(&case.head), "by the version before");
    assert!(!answers(&"c".repeat(40).parse().expect("a commit")));
    let base = format!("{}.10-before.gz", case.base);
    fs::remove_file(case.folder().join(base)).expect("gone");
    assert!(!answers(&case.head), "without its base");
}

/// Breaks: count a repository as read since its main branch is known, or since it was refused before a project named it; or as
/// new since the version is, since its newest commit has no index yet, or since that one can have none.
#[test]
fn a_repository_is_new_until_something_of_it_was_read() {
    let case = Case::new();
    let state = tempfile::tempdir().expect("a folder");
    let new = Shelf::of(state.path(), &"a/new".parse().expect("a repository"));
    let is_new = |shelf: &Shelf| shelf.is_new().expect("a look");
    assert!(is_new(&new));
    let folder = state.path().join("indexes/a/new");
    fs::create_dir_all(&folder).expect("a folder");
    let unread = r#"{"v1":{"unread":"no project"}}"#;
    fs::write(folder.join("main.json"), unread).expect("written");
    assert!(is_new(&new), "it was refused");
    new.keep_main(&case.main).expect("kept");
    assert!(is_new(&new), "a build that never ended");
    let nothing = NoIndex::Never(Why::Hindered("no code".to_owned()));
    new.keep_none(&case.main, None, nothing).expect("kept");
    assert!(!is_new(&new), "nothing is to be read there");

    assert!(!is_new(&case.shelf));
    case.folder().update("before");
    assert!(!is_new(&case.shelf), "read by the version before");
    let newest = "c".repeat(40).parse().expect("a commit");
    case.shelf.keep_main(&newest).expect("kept");
    assert!(!is_new(&case.shelf), "an earlier commit was read");
}

/// Breaks: take an index that was compiled for one system for that of another; or call what a command points at, which this
/// machine alone builds, one of the other machine's.
#[test]
fn an_index_of_another_system_is_none_of_this_one() {
    let case = Case::new();
    let read_by = ReadBy {
        target: Some("x86_64-unknown-linux-gnu".to_owned()),
        ..ReadBy::default()
    };
    case.shelf.keep_settings(&read_by).expect("kept");
    let repo = "a/post".parse().expect("a repository");
    let there = Shelf::of(case.state.path(), &repo);
    let now = Timestamp::UNIX_EPOCH;
    assert!(there.is_due(&case.base, None, now).expect("a look"));
    assert!(!there.takes(&case.shelf, &case.base, now).expect("a look"));
    let pointed = there.pointed();
    assert_eq!(pointed.read_by(), &ReadBy::default());
    assert!(!pointed.takes(&there, &case.base, now).expect("a look"));
    assert!(pointed.takes(&case.shelf, &case.base, now).expect("a look"));
}

/// Breaks: compare a head read with one set of features to a base read with another; answer nothing until both are read anew;
/// take an index that was read with other features for one's own; or keep the features from the requests of strangers.
#[test]
fn an_index_of_other_features_answers_until_its_commit_is_read_again() {
    let mut case = Case::new();
    let plain = case.shelf.clone();
    let read_by = ReadBy {
        features: ["more".parse().expect("a feature")].into(),
        ..ReadBy::default()
    };
    plain.keep_settings(&read_by).expect("kept");
    let repo = "a/post".parse().expect("a repository");
    case.shelf = Shelf::of(case.state.path(), &repo);
    assert_eq!(case.shelf.read_by(), &read_by);
    assert_eq!(case.shelf.stranger_s(8).read_by(), &read_by);

    let now = Timestamp::UNIX_EPOCH;
    for commit in [&case.base, &case.head, &case.main] {
        assert!(case.shelf.is_due(commit, None, now).expect("a look"));
        assert!(!case.shelf.takes(&plain, commit, now).expect("a look"));
    }
    assert!(case.answers(), "both by the features before");
    case.keep(&case.head);
    case.drop_rest();
    assert!(case.answers(), "the base is not read anew");
    case.keep(&case.base);
    case.keep(&case.main);
    case.drop_rest();
    assert!(case.answers());
    let folder = case.folder().names();
    let of_head = folder
        .iter()
        .filter(|name| name.starts_with(case.head.as_str()) && name.ends_with(".gz"));
    assert_eq!(of_head.count(), 1, "{folder:?}");
}
