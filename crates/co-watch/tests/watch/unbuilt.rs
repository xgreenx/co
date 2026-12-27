//! What the author of a request hears of a head that does not build.

use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        Mutex,
    },
};

use co_callers::{
    Missing,
    Shelf,
};
use co_core::{
    Repo,
    Sha,
};
use co_fixtures::tasks::{
    REPO,
    URL,
    commit_id,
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
    unbuilt::{
        Unbuilt,
        UnbuiltTold,
    },
};
use jiff::Timestamp;

use crate::duties::Desk;

/// The open requests of the repository; none while they are not known.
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
            },
            open,
            told: UnbuiltTold::default(),
            _desk: desk,
        }
    }

    fn request(head: &Sha) -> UnderReview {
        UnderReview {
            pr: URL.parse().expect("a pull request"),
            head: head.clone(),
            base: "main".to_owned(),
            ours: true,
            draft: false,
        }
    }

    /// Why `head` has no index, by a fault of its own.
    fn fault(head: &Sha) -> Missing {
        Missing {
            commit: Some(head.clone()),
            at: Timestamp::UNIX_EPOCH,
            why: "error: no `Row`, at next.rs:1:19".to_owned(),
            tried: Some("1.0.0".to_owned()),
            no_code: false,
        }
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
    for head in [commit_id("c"), commit_id("d")] {
        assert_eq!(case.pass(Case::request(&head)), [], "nobody tried yet");
        case.shelf
            .keep_unmade(&head, &Case::fault(&head))
            .expect("kept");
        let tells = case.pass(Case::request(&head));
        let [tell] = tells.as_slice() else {
            panic!("one message: {tells:?}")
        };
        assert_eq!(tell.address, "local_developer");
        assert!(!tell.notice, "it asks for a mend");
        for part in [URL, head.as_str(), "error: no `Row`, at next.rs:1:19"] {
            assert!(tell.text.contains(part), "{part}: {}", tell.text);
        }
        assert_eq!(case.pass(Case::request(&head)), [], "the same head");
    }
}

/// Breaks: tell the author what is no fault of the head: a build that failed for now, a repository without Rust, or a
/// main branch that does not build either.
#[test]
fn what_is_no_fault_of_the_head_is_not_told() {
    let mut case = Case::new();
    let head = commit_id("c");
    let fault = Case::fault(&head);
    let passing = Missing {
        tried: None,
        ..fault.clone()
    };
    let no_code = Missing {
        no_code: true,
        ..fault.clone()
    };
    for why in [passing, no_code] {
        case.shelf.keep_unmade(&head, &why).expect("kept");
        assert_eq!(case.pass(Case::request(&head)), [], "{why:?}");
    }
    case.shelf.keep_unmade(&head, &fault).expect("kept");
    case.shelf
        .keep_missing(&Case::fault(&commit_id("b")))
        .expect("kept");
    assert_eq!(case.pass(Case::request(&head)), [], "main does not build");
}

/// Breaks: tell of a draft, whose author still works on it, and not once it is ready; or write a member about a
/// stranger's request.
#[test]
fn a_draft_and_a_stranger_s_request_are_passed_over() {
    let mut case = Case::new();
    let head = commit_id("c");
    case.shelf
        .keep_unmade(&head, &Case::fault(&head))
        .expect("kept");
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
