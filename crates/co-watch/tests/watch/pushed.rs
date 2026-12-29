//! What clippy says of a commit that a member is about to push.

use std::{
    collections::BTreeSet,
    fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::AtomicUsize,
    },
    thread,
};

use co_callers::{
    Remarks,
    Shelf,
};
use co_core::{
    Build,
    Repo,
    Sha,
    System,
    daemon::Serves as _,
};
use co_watch::{
    callersindex::{
        IndexHeard,
        Pace,
        Place,
        ReviewBase,
        Reviewed,
        UnderReview,
    },
    openchanges::ReviewName,
    pointed::Pointed,
    pushed::{
        BranchFolder,
        ClippyServed,
        Looked,
        PushBuilds,
        Pushed,
    },
};

use crate::callersindex::Desk;

/// What clippy says of a commit that it finds nothing in, as a file holds it.
const NOTHING: &str = r#"{"said":[],"more":0,"unread":[]}"#;

/// A member's clone, whose branch `mend` has one commit that was pushed nowhere, and the daemon that is asked of it.
struct Clone {
    desk: Desk,
    path: PathBuf,
    pushed: Pushed,
    served: Arc<ClippyServed>,
    _heard: IndexHeard,
}

/// The open requests of a repository; none where they are not known yet.
struct Requests(Option<Vec<UnderReview>>);

impl Reviewed for Requests {
    fn repositories(&self) -> BTreeSet<Repo> {
        BTreeSet::new()
    }

    fn under_review(&self, _: &Repo) -> Option<Vec<UnderReview>> {
        self.0.clone()
    }
}

impl Clone {
    fn new() -> Clone {
        Clone::among(|_| Some(Vec::new()))
    }

    /// One whose daemon knows the open requests that `open` gives of the clone's commit.
    fn among(open: impl FnOnce(&Sha) -> Option<Vec<UnderReview>>) -> Clone {
        let desk = Desk::new();
        let (path, base) = desk.main_of("o/r");
        let head = Desk::head(&path, 2);
        let (news, heard) = desk.hears();
        let state = desk.state.path().to_owned();
        let members = state.join("members");
        let settings = state.join("settings");
        fs::create_dir(&settings).expect("a folder");
        let here = "programs = [\"cargo\"]\n[repo.\"o/r\"]\nclippy = \"here\"\n";
        fs::write(settings.join("lanes.toml"), here).expect("written");
        let compiler = Arc::new(desk.compiler.clone());
        let builds = PushBuilds::of((state, members), compiler, Arc::new(news));
        Clone {
            served: Arc::new(ClippyServed {
                build: Build::at(settings),
                reviewed: Arc::new(Requests(open(&head))),
                builds: Arc::new(builds),
                waiting: AtomicUsize::new(0),
            }),
            pushed: Pushed {
                commits: [head.clone()].into(),
                change: Pointed {
                    repo: "o/r".parse().expect("a repository"),
                    base,
                    head,
                },
                branch: "mend".to_owned(),
            },
            path,
            _heard: heard,
            desk,
        }
    }

    /// The same with `head` in place of its commit.
    fn at(&self, head: &Sha) -> Pushed {
        let mut pushed = self.pushed.clone();
        pushed.change.head = head.clone();
        pushed.commits.insert(head.clone());
        pushed
    }

    fn hands_over(&self, pushed: &Pushed) {
        let members = self.desk.state.path().join("members");
        pushed
            .hand_over(&self.path, &members, &System::default())
            .expect("handed over");
    }

    fn asks(&self, pushed: &Pushed) -> Looked {
        self.served.serve(pushed.clone()).expect("an answer")
    }

    /// The answer of a push that hands its commit over.
    fn pushes(&self, pushed: &Pushed) -> Looked {
        assert_eq!(self.asks(pushed), Looked::Unknown);
        self.hands_over(pushed);
        self.asks(pushed)
    }

    fn shelf(&self) -> Shelf {
        Shelf::of(self.desk.state.path(), &self.pushed.change.repo)
    }

    /// The folder in which each build so far went on.
    fn places(&self) -> Vec<Place> {
        let places = self.desk.compiler.places();
        assert!(places.iter().all(|(_, pace)| *pace == Pace::Awaited));
        places.into_iter().map(|(place, _)| place).collect()
    }
}

/// Breaks: build it as a stranger's; keep its index where the request's head has none; or build it again at the next ask.
#[test]
fn a_commit_is_built_once_in_the_folder_of_its_branch() {
    let clone = Clone::new();
    clone.desk.compiler.remarks(NOTHING);
    let head = &clone.pushed.change.head;
    assert_eq!(
        clone.pushes(&clone.pushed),
        Looked::Said(Remarks::default())
    );
    assert_eq!(clone.places()[0], Place::Branch(BranchFolder::of("mend")));
    assert!(clone.shelf().holds(head).expect("a look"));
    assert_eq!(clone.desk.compiler.yielded(), 1);
    clone.asks(&clone.pushed);
    let builds = clone.desk.compiler.asked();
    let of_head = builds.iter().filter(|(_, commit)| commit == head.as_str());
    assert_eq!(of_head.count(), 1);
}

/// Break: build the commit that a caller names as the start of the branch, in the folder that each other begins as a copy of.
#[test]
fn a_push_has_nothing_built_in_the_folder_of_main() {
    let clone = Clone::new();
    clone.desk.compiler.remarks(NOTHING);
    clone.pushes(&clone.pushed);
    let next = clone.at(&Desk::head(&clone.path, 3));
    clone.pushes(&next);
    let of_branch = Place::Branch(BranchFolder::of("mend"));
    assert_eq!(clone.places(), [of_branch, of_branch]);
}

/// An open request of a stranger, or of ours, whose last commit is `head`.
fn request(head: &Sha, ours: bool) -> UnderReview {
    let name = "https://github.com/o/r/pull/7".parse().expect("a request");
    UnderReview {
        name: ReviewName::Request(name),
        head: head.clone(),
        base: ReviewBase::Branch("trunk".to_owned()),
        ours,
        branch: None,
        below: None,
        draft: false,
        pushed: None,
    }
}

/// Breaks: build a stranger's commit that a member's clone holds as our own code, itself or below a commit of the member's;
/// or build one before it is known whose the open requests are.
#[test]
fn a_stranger_s_commit_is_not_built_as_ours() {
    let refused = |clone: &Clone, pushed: &Pushed| {
        clone.desk.compiler.remarks(NOTHING);
        clone.hands_over(pushed);
        let Looked::NotHere(why) = clone.asks(pushed) else {
            panic!("it was looked at");
        };
        assert!(clone.desk.compiler.asked().is_empty());
        why
    };
    let clone = Clone::among(|head| Some(vec![request(head, false)]));
    let above = clone.at(&Desk::head(&clone.path, 3));
    for pushed in [&clone.pushed, &above] {
        let why = refused(&clone, pushed);
        assert!(why.contains("of a stranger"), "{why}");
    }
    let clone = Clone::among(|_| None);
    let why = refused(&clone, &clone.pushed);
    assert!(why.contains("not known yet"), "{why}");
    let clone = Clone::among(|head| Some(vec![request(head, true)]));
    clone.desk.compiler.remarks(NOTHING);
    assert!(matches!(clone.pushes(&clone.pushed), Looked::Said(_)));
}

/// Break: answer that nothing was found where clippy found something.
#[test]
fn what_clippy_says_reaches_the_push() {
    let clone = Clone::new();
    let said = r#"{"said":["warning: unused"],"more":0,"unread":[]}"#;
    clone.desk.compiler.remarks(said);
    let Looked::Said(remarks) = clone.pushes(&clone.pushed) else {
        panic!("clippy looked at it");
    };
    assert!(!remarks.is_clean());
    assert!(remarks.said.contains("warning: unused"));
}

/// Break: tell a commit that does not compile as one that this machine cannot build.
#[test]
fn a_commit_that_does_not_compile_is_told_with_its_reason() {
    let clone = Clone::new();
    clone.desk.compiler.refuses("error: no such name");
    let Looked::Said(remarks) = clone.pushes(&clone.pushed) else {
        panic!("its build was looked at");
    };
    assert!(!remarks.is_clean());
}

/// Break: keep that a build found no room, so that the head of the request is not built.
#[test]
fn what_may_pass_leaves_the_push_to_another_machine_and_is_not_kept() {
    let clone = Clone::new();
    clone.desk.compiler.lacks("no room");
    let Looked::NotHere(why) = clone.pushes(&clone.pushed) else {
        panic!("nothing looked at it");
    };
    assert!(why.contains("no room"), "{why}");
    let note = clone.shelf().note(&clone.pushed.change.head);
    assert!(note.expect("a look").is_none());
}

/// Breaks: build a commit that a newer one of its branch replaced; or let its push wait on.
#[test]
fn a_newer_commit_of_the_branch_takes_the_place_of_one_that_waits() {
    let clone = Clone::new();
    clone.desk.compiler.remarks(NOTHING);
    let [second, third] = [3, 4].map(|n| clone.at(&Desk::head(&clone.path, n)));
    let first = clone.pushed.change.head.clone();
    clone.desk.compiler.halts(Some(&first));
    for pushed in [&clone.pushed, &second, &third] {
        clone.hands_over(pushed);
    }
    let answers = thread::scope(|scope| {
        let one = scope.spawn(|| clone.asks(&clone.pushed));
        clone.desk.compiler.begun(|places| places.len() == 1);
        let two = scope.spawn(|| clone.asks(&second));
        // The first hears that another took its place, which is once the second stands in line.
        let one = one.join().expect("the first");
        let three = scope.spawn(|| clone.asks(&third));
        let two = two.join().expect("the second");
        clone.desk.compiler.halts(None);
        [one, two, three.join().expect("the third")]
    });
    let [Looked::NotHere(_), Looked::NotHere(_), Looked::Said(_)] = &answers else {
        panic!("{answers:?}");
    };
    let built = clone.desk.compiler.asked();
    let second = second.change.head.as_str();
    assert!(built.iter().all(|(_, commit)| commit != second));
}

/// Break: build any repository that a caller names, as our own code.
#[test]
fn a_repository_that_the_settings_do_not_name_is_not_built() {
    let clone = Clone::new();
    clone.desk.compiler.remarks(NOTHING);
    let mut pushed = clone.pushed.clone();
    pushed.change.repo = "far/away".parse().expect("a repository");
    clone.hands_over(&pushed);
    let Looked::NotHere(why) = clone.asks(&pushed) else {
        panic!("it was looked at");
    };
    assert!(why.contains("far/away"), "{why}");
    assert!(clone.desk.compiler.asked().is_empty());
}

/// Break: follow a link that stands where the files of a commit should.
#[test]
fn a_link_in_place_of_the_files_is_not_followed() {
    let clone = Clone::new();
    clone.desk.compiler.remarks(NOTHING);
    clone.hands_over(&clone.pushed);
    let Pointed { base, head, .. } = &clone.pushed.change;
    let folder = clone.desk.state.path().join("members/pushed/o/r");
    let pack = folder.join(format!("{base}-{head}.pack"));
    let elsewhere = clone.desk.state.path().join("elsewhere");
    fs::rename(&pack, &elsewhere).expect("moved");
    std::os::unix::fs::symlink(&elsewhere, &pack).expect("a link");
    let answer = clone.asks(&clone.pushed);
    assert!(!matches!(answer, Looked::Said(_)), "{answer:?}");
    assert!(clone.desk.compiler.asked().is_empty());
    assert!(elsewhere.exists());
}
