//! What the author of a request hears of a head that does not build.

use std::sync::Arc;

use co_callers::{
    Index,
    NoIndex,
    Shelf,
    Why,
};
use co_core::Sha;
use co_fixtures::tasks::{
    REPO,
    URL,
    commit_id,
};
use co_messages::members::KeptStaff;
use co_watch::{
    callersindex::{
        ReviewBase,
        Reviewed,
        UnderReview,
    },
    duty::{
        Duty as _,
        Tell,
    },
    unbuilt::{
        Unbuilt,
        UnbuiltTold,
    },
};
use jiff::Timestamp;

use crate::{
    duties::Desk,
    lints::{
        self,
        Open,
    },
};

/// The staffed task, whose developer wrote the request, and the duty over its repository.
struct Case {
    shelf: Shelf,
    open: Arc<Open>,
    duty: Unbuilt,
    told: UnbuiltTold,
    _desk: Desk,
}

impl Case {
    fn new() -> Case {
        let desk = Desk::planned(&[]);
        let state = desk.tasks.root().join("state");
        let open = Arc::<Open>::default();
        Case {
            shelf: Shelf::of(&state, &REPO.parse().expect("a repository")),
            duty: Unbuilt {
                state,
                reviewed: Arc::clone(&open) as Arc<dyn Reviewed>,
                staff: Arc::new(KeptStaff::of(Arc::clone(desk.store.reading()))),
                looks: lints::Case::looks_elsewhere(),
            },
            open,
            told: UnbuiltTold::default(),
            _desk: desk,
        }
    }

    fn request(head: &Sha) -> UnderReview {
        UnderReview {
            name: URL.parse().expect("a pull request"),
            head: head.clone(),
            base: ReviewBase::Branch("main".to_owned()),
            below: None,
            ours: true,
            branch: None,
            draft: false,
            pushed: None,
        }
    }

    /// Keeps the index of `commit`, which began from [`Case::base`], with what the compiler did not read of it and why.
    fn read(&self, commit: &Sha, unread: &[(&str, &str)]) {
        let unread: Vec<String> = unread
            .iter()
            .map(|(part, why)| format!(r#""{part}":"{why}""#))
            .collect();
        let index = format!(
            r#"{{"commit":"{commit}","items":[],"unread":{{{}}}}}"#,
            unread.join(",")
        );
        let index = Index::read(index.as_bytes()).expect("an index");
        self.shelf.keep(&index, Some(&Case::base())).expect("kept");
    }

    /// Keeps why `head`, which began from [`Case::base`], has no index.
    fn none(&self, head: &Sha, why: NoIndex) {
        self.shelf
            .keep_none(head, Some(&Case::base()), why)
            .expect("kept");
    }

    fn base() -> Sha {
        commit_id("b")
    }

    /// A fault of the commit itself.
    fn fault() -> NoIndex {
        NoIndex::Never(Why::Hindered("error: no `Row`, at next.rs:1:19".to_owned()))
    }

    /// One pass while `request` is all that is open.
    fn pass(&mut self, request: UnderReview) -> Vec<Tell> {
        *self.open.0.lock().expect("the requests") = Some(vec![request]);
        self.duty
            .pass(&mut self.told, Timestamp::UNIX_EPOCH)
            .expect("a pass")
    }
}

/// Breaks: tell of a head at each pass, or of the first one alone; leave out what the compiler said; or tell somebody
/// else than the author.
#[test]
fn the_author_hears_once_of_each_head_that_does_not_build() {
    let mut case = Case::new();
    case.read(&Case::base(), &[]);
    for head in [commit_id("c"), commit_id("d")] {
        assert_eq!(case.pass(Case::request(&head)), [], "nobody tried yet");
        case.none(&head, Case::fault());
        let tells = case.pass(Case::request(&head));
        let [tell] = tells.as_slice() else {
            panic!("one message: {tells:?}")
        };
        assert_eq!(tell.address, "local_developer");
        assert!(!tell.notice, "it asks for a mend");
        for part in [
            URL,
            head.as_str(),
            "Rust 1.101.0",
            "error: no `Row`, at next.rs:1:19",
        ] {
            assert!(tell.text.contains(part), "{part}: {}", tell.text);
        }
        assert_eq!(case.pass(Case::request(&head)), [], "the same head");
    }
}

/// Breaks: tell the author what is no fault of the head: a build that failed for now, a repository without Rust, or a
/// commit that the branch began from and that does not build either.
#[test]
fn what_is_no_fault_of_the_head_is_not_told() {
    let mut case = Case::new();
    let head = commit_id("c");
    let passing = NoIndex::NotNow {
        why: "the disk is full".to_owned(),
        again: Timestamp::UNIX_EPOCH,
    };
    case.none(&head, Case::fault());
    assert_eq!(case.pass(Case::request(&head)), [], "nobody read its base");
    case.shelf
        .keep_none(&Case::base(), None, Case::fault())
        .expect("kept");
    assert_eq!(case.pass(Case::request(&head)), [], "nor does its base");
    case.read(&Case::base(), &[]);
    for why in [passing, NoIndex::Never(Why::NoCode)] {
        case.none(&head, why.clone());
        assert_eq!(case.pass(Case::request(&head)), [], "{why:?}");
    }
    case.none(&head, Case::fault());
    assert_eq!(case.pass(Case::request(&head)).len(), 1);
}

/// Breaks: say nothing of tests that the head broke, since its program builds; or tell of a part that its base does not
/// read either.
#[test]
fn a_part_that_the_head_broke_is_told() {
    let mut case = Case::new();
    let head = commit_id("c");
    let before = ("The code below `tools` was not read", "error: one");
    case.read(&Case::base(), &[before]);
    case.read(&head, &[before]);
    assert_eq!(case.pass(Case::request(&head)), []);
    let next = commit_id("d");
    let broke = (
        "None of the tests was read",
        "error: two, at tests/a.rs:1:1",
    );
    case.read(&next, &[before, broke]);
    let tells = case.pass(Case::request(&next));
    let [tell] = tells.as_slice() else {
        panic!("one message: {tells:?}")
    };
    let line = "- None of the tests was read: error: two, at tests/a.rs:1:1";
    assert!(tell.text.contains(line), "{}", tell.text);
    assert!(!tell.text.contains("tools"), "{}", tell.text);
}

/// Breaks: tell of a draft, whose author still works on it, and not once it is ready; or write a member about a
/// stranger's request.
#[test]
fn a_draft_and_a_stranger_s_request_are_passed_over() {
    let mut case = Case::new();
    let head = commit_id("c");
    case.read(&Case::base(), &[]);
    case.none(&head, Case::fault());
    let ready = Case::request(&head);
    let draft = UnderReview {
        draft: true,
        ..ready.clone()
    };
    let stranger = UnderReview {
        ours: false,
        ..ready.clone()
    };
    assert_eq!(case.pass(draft), []);
    assert_eq!(case.pass(stranger), []);
    assert_eq!(case.pass(ready).len(), 1);
}

/// Breaks: tell an author of the fault that the lints tell them, or leave out one that the lints do not.
#[test]
fn a_fault_that_the_lints_tell_is_told_by_them_alone() {
    let mut lints = lints::Case::new();
    let head = lints.push(lints::NEXT.file, "pub fn next(row: &Row) {}\n");
    lints
        .shelf()
        .keep_none(&head, Some(&lints.base), Case::fault())
        .expect("kept");
    let (told, _) = lints.pass(&head);
    assert_eq!(told.len(), 1, "{told:?}");
    for (looks, messages) in [
        (lints.looks.clone(), 0),
        (lints::Case::looks_elsewhere(), 1),
    ] {
        let mut case = Case::new();
        case.duty.looks = looks;
        case.read(&Case::base(), &[]);
        case.none(&head, Case::fault());
        assert_eq!(case.pass(Case::request(&head)).len(), messages);
    }
}
