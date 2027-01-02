//! What clippy says of a commit that a member is about to push.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs::{
        self,
        File,
    },
    path::PathBuf,
    slice,
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicUsize,
            Ordering,
        },
    },
    thread,
    time::SystemTime,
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
use co_fixtures::github::{
    FakeGitHub,
    Repo as _,
};
use co_github::Mirrors;
use co_watch::{
    callersindex::{
        IndexHeard,
        KeepsNothing,
        Place,
        Reviewed,
        UnderReview,
    },
    duty::{
        Duty as _,
        news::{
            Bell,
            BellNews,
        },
    },
    openchanges::Here,
    pointed::Pointed,
    pushed::{
        BranchFolder,
        ClippyServed,
        Looked,
        PushBuilds,
        Pushed,
    },
    turns::{
        Head,
        MergeTurnServed,
        TurnServed,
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
    opened: Arc<Opened>,
    heard: IndexHeard,
    /// Rings where a draft in line is to be looked at.
    drafts: BellNews,
}

/// The open requests, which a test adds to.
#[derive(Default)]
struct Opened(Mutex<Vec<UnderReview>>);

impl Reviewed for Opened {
    fn repositories(&self) -> BTreeSet<Repo> {
        let open = self.0.lock().expect("them");
        open.iter().map(|one| one.name.repo().clone()).collect()
    }

    fn under_review(&self, _: &Repo) -> Option<Vec<UnderReview>> {
        Some(self.0.lock().expect("them").clone())
    }
}

impl Clone {
    fn new() -> Clone {
        Clone::beside(|_| FakeGitHub::default())
    }

    /// One whose daemon asks the GitHub that `known` gives of the clone's commit.
    fn beside(known: impl FnOnce(&Sha) -> FakeGitHub) -> Clone {
        let desk = Desk::new();
        let (path, base) = desk.main_of("o/r");
        let head = Desk::head(&path, 2);
        let opened = Arc::<Opened>::default();
        let (bell, drafts) = Bell::hung();
        let (builds, heard) = Clone::starts(&desk, &opened, bell);
        let settings = desk.state.path().join("settings");
        fs::create_dir(&settings).expect("a folder");
        let here = "programs = [\"cargo\"]\n[repo.\"o/r\"]\nclippy = \"here\"\n";
        fs::write(settings.join("lanes.toml"), here).expect("written");
        Clone {
            served: Arc::new(ClippyServed {
                build: Build::at(settings),
                github: Arc::new(known(&head)),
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
            opened,
            path,
            heard,
            drafts,
            desk,
        }
    }

    /// The builds of a daemon that starts at `desk`, and what hears of them.
    fn starts(
        desk: &Desk,
        opened: &Arc<Opened>,
        drafts: Bell,
    ) -> (PushBuilds, IndexHeard) {
        let (news, heard) = desk.hears_beside(drafts);
        let state = desk.state.path().to_owned();
        let members = state.join("members");
        let compiler = Arc::new(desk.compiler.clone());
        let builds = PushBuilds::of(
            (state.clone(), members),
            Mirrors {
                folder: state.join("copies"),
                source: desk.origin(),
                forks: Arc::default(),
            },
            Arc::clone(opened) as Arc<dyn Reviewed>,
            compiler,
            Arc::new(news),
        );
        (builds, heard)
    }

    /// Opens a request at `head`, a commit of its folder, whose merge waits for the index of that alone.
    fn waits_to_merge(&self, head: &Sha) {
        self.path.run(&["branch", "merges", head.as_str()]);
        let request = self.desk.request(head);
        self.opened.0.lock().expect("them").push(request.clone());
        let served = TurnServed {
            state: self.desk.state.path().to_owned(),
            reviewed: Arc::clone(&self.opened) as Arc<dyn Reviewed>,
            here: Here { places: Vec::new() },
            writes: Mutex::default(),
        };
        let wait = MergeTurnServed(Arc::new(served)).serve(Head::of(&request));
        assert!(wait.expect("an answer").is_some());
    }

    /// Opens a draft at `head`, whose index is kept, and which is compared with `base`.
    fn compares(&self, head: &Sha, base: &Sha) {
        let index = Desk::index_with_tests(head);
        self.shelf().keep(&index, Some(base)).expect("kept");
        let draft = UnderReview {
            draft: true,
            ..self.desk.request(head)
        };
        self.opened.0.lock().expect("them").push(draft);
    }

    /// Where the files of its commit lie once it handed them over.
    fn pack(&self) -> PathBuf {
        let Pointed { base, head, .. } = &self.pushed.change;
        let folder = self.desk.state.path().join("members/pushed/o/r");
        folder.join(format!("{base}-{head}.pack"))
    }

    /// The same with `head` in place of its commit.
    fn at(&self, head: &Sha) -> Pushed {
        let mut pushed = self.pushed.clone();
        pushed.change.head = head.clone();
        pushed.commits.insert(head.clone());
        pushed
    }

    /// The push of a commit that gives `n`, and whose branch began at `base`.
    fn from(&self, base: &Sha, n: u32) -> Pushed {
        let mut pushed = self.at(&Desk::head(&self.path, n));
        pushed.change.base = base.clone();
        pushed.commits = [pushed.change.head.clone()].into();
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

    /// Each commit that was built so far, in order.
    fn built(&self) -> Vec<String> {
        let asked = self.desk.compiler.asked().into_iter();
        asked.map(|(_, commit)| commit).collect()
    }

    /// The folder in which each build so far went on.
    fn places(&self) -> Vec<Place> {
        self.desk.compiler.places()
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

/// Break: take away, as a daemon starts, the copy in which the push of the one before is still built.
#[test]
fn a_daemon_that_starts_leaves_the_copies_of_the_pushes_before() {
    let desk = Desk::new();
    let copy = desk.state.path().join("pushed/1-a.git");
    fs::create_dir_all(&copy).expect("a folder");
    drop(Clone::starts(&desk, &Arc::default(), Bell::hung().0));
    assert!(copy.exists());
}

/// The push waits for its answer, and one build goes on in a repository at a time. Break: begin a main branch, the head of a
/// request or what a command asked for there while a push is built; or take away the copy that it is built from.
#[test]
fn nothing_else_begins_in_a_repository_while_a_push_is_built() {
    let clone = Clone::new();
    let compiler = &clone.desk.compiler;
    // The last one takes the ref of the request.
    let [asked_for, other] = [3, 4].map(|n| Desk::head(&clone.path, n));
    let mut duty = clone.desk.duty(FakeGitHub::new(), slice::from_ref(&other));
    duty.heard = clone.heard.clone();
    let members = clone.desk.state.path().join("members");
    let change = Pointed {
        head: asked_for.clone(),
        ..clone.pushed.change.clone()
    };
    change
        .hand_over(&clone.path, &members, &System::default())
        .expect("handed over");
    assert_eq!(clone.asks(&clone.pushed), Looked::Unknown);
    clone.hands_over(&clone.pushed);
    let head = &clone.pushed.change.head;
    compiler.halts(Some(head));
    thread::scope(|scope| {
        let (served, pushed) = (Arc::clone(&clone.served), clone.pushed.clone());
        let push = scope.spawn(move || served.serve(pushed).expect("an answer"));
        compiler.begins(head);
        duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
        assert_eq!(compiler.asked().len(), 2, "the push and its base alone");
        let copies = fs::read_dir(clone.desk.state.path().join("pushed"));
        assert_eq!(copies.expect("a folder").count(), 1, "that of the push");
        compiler.halts(None);
        push.join().expect("no panic");
    });

    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    let built = compiler.asked().into_iter().map(|(_, commit)| commit);
    let due = [head, &clone.pushed.change.base, &other, &asked_for];
    let due = due.map(Sha::to_string);
    assert_eq!(built.collect::<BTreeSet<_>>(), BTreeSet::from(due));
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
    assert_eq!(clone.places(), [of_branch, of_branch, of_branch]);
}

/// Breaks: build a commit that GitHub knows and no branch there holds, itself or below a commit of the member's; keep what was
/// handed over of one; or refuse it once a branch holds it.
#[test]
fn a_commit_that_no_branch_of_ours_holds_is_not_built() {
    let clone = Clone::beside(|head| FakeGitHub {
        known: [head.clone()].into(),
        ..FakeGitHub::default()
    });
    clone.desk.compiler.remarks(NOTHING);
    let above = clone.at(&Desk::head(&clone.path, 3));
    clone.path.run(&["branch", "-D", "wider"]);
    let mut unsaid = clone.pushed.clone();
    unsaid.commits.clear();
    for pushed in [&clone.pushed, &above, &unsaid] {
        let Looked::NotHere(why) = clone.pushes(pushed) else {
            panic!("it was looked at");
        };
        assert!(why.contains("no branch there holds"), "{why}");
        assert_eq!(clone.asks(pushed), Looked::Unknown);
    }
    assert!(clone.desk.compiler.asked().is_empty());
    let head = clone.pushed.change.head.as_str();
    clone.path.run(&["branch", "lower", head]);
    assert!(matches!(clone.pushes(&above), Looked::Said(_)));
}

/// Break: take a base that is not on the main branch, so that nothing below it is asked about.
#[test]
fn a_base_that_main_lacks_is_refused() {
    let clone = Clone::new();
    clone.desk.compiler.remarks(NOTHING);
    let mut pushed = clone.at(&Desk::head(&clone.path, 3));
    pushed.change.base = clone.pushed.change.head.clone();
    let Looked::NotHere(why) = clone.pushes(&pushed) else {
        panic!("it was looked at");
    };
    assert!(why.contains("is not on the main branch"), "{why}");
    assert!(clone.desk.compiler.asked().is_empty());
}

/// Break: build a commit though GitHub does not tell whether it holds it, or keep what was handed over of it.
#[test]
fn a_commit_that_github_does_not_tell_of_is_not_built() {
    let clone = Clone::beside(|_| FakeGitHub {
        untold: true,
        ..FakeGitHub::default()
    });
    clone.hands_over(&clone.pushed);
    assert!(clone.served.serve(clone.pushed.clone()).is_err());
    assert!(clone.desk.compiler.asked().is_empty());
    assert!(!clone.pack().exists());
}

/// Breaks: keep what was handed over of a commit whose index is there by now, or whose repository is built elsewhere.
#[test]
fn what_needs_no_build_is_let_go() {
    let clone = Clone::new();
    clone.desk.compiler.remarks(NOTHING);
    assert!(matches!(clone.pushes(&clone.pushed), Looked::Said(_)));
    clone.hands_over(&clone.pushed);
    assert!(matches!(clone.asks(&clone.pushed), Looked::Said(_)));
    assert!(!clone.pack().exists());

    clone.hands_over(&clone.pushed);
    let settings = clone.desk.state.path().join("settings/lanes.toml");
    fs::write(settings, "programs = [\"cargo\"]\n").expect("written");
    assert!(matches!(clone.asks(&clone.pushed), Looked::NotHere(_)));
    assert!(!clone.pack().exists());
}

/// Breaks: have a daemon that starts keep what no push waits for any more, or take away what one waits for.
#[test]
fn a_start_takes_away_what_no_push_waits_for() {
    let clone = Clone::new();
    clone.desk.compiler.remarks(NOTHING);
    let above = clone.at(&Desk::head(&clone.path, 3));
    for pushed in [&clone.pushed, &above] {
        clone.hands_over(pushed);
    }
    let old = clone.pack();
    let folder = old.parent().expect("a folder");
    let laid = folder.join("laid-Xy12");
    fs::create_dir(&laid).expect("a folder");
    let long_ago = SystemTime::now() - 2 * Pushed::LONGEST;
    for made in [&old, &laid] {
        let made = File::open(made).expect("it opens");
        made.set_modified(long_ago).expect("its time");
    }
    let (_builds, _heard) = Clone::starts(&clone.desk, &clone.opened, Bell::hung().0);
    assert!(!old.exists() && !laid.exists());
    assert!(matches!(clone.asks(&above), Looked::Said(_)));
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
    let Pointed { base, head, .. } = &clone.pushed.change;
    for commit in [base, head] {
        let note = clone.shelf().note(commit).expect("a look");
        assert!(note.is_none(), "{note:?}");
    }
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
        clone.desk.compiler.begins(&first);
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

/// Breaks: have the push of one branch wait for that of another where their builds go side by side; or begin it beside that one
/// where they do not.
#[test]
fn pushes_of_two_branches_wait_for_each_other_only_in_one_place() {
    for goes_beside in [true, false] {
        let clone = Clone::new();
        let compiler = &clone.desk.compiler;
        compiler.remarks(NOTHING);
        if goes_beside {
            compiler.goes_beside();
        }
        let first = clone.pushed.change.head.clone();
        let other = Pushed {
            branch: "other".to_owned(),
            ..clone.at(&Desk::head(&clone.path, 3))
        };
        for pushed in [&clone.pushed, &other] {
            clone.hands_over(pushed);
        }
        compiler.halts(Some(&first));
        thread::scope(|scope| {
            let one = scope.spawn(|| clone.asks(&clone.pushed));
            compiler.begins(&first);
            let two = scope.spawn(|| clone.asks(&other));
            if goes_beside {
                let two = two.join().expect("the second");
                assert!(matches!(two, Looked::Said(_)), "{two:?}");
                compiler.halts(None);
            } else {
                compiler.halts(None);
                let two = two.join().expect("the second");
                assert!(matches!(two, Looked::Said(_)), "{two:?}");
            }
            let one = one.join().expect("the first");
            assert!(matches!(one, Looked::Said(_)), "{one:?}");
        });
    }
}

/// Break: have a commit read that GitHub may not know without the word which commit of main it changes; or say one of a commit
/// of main.
#[test]
fn a_build_is_told_what_a_push_changes() {
    let clone = Clone::new();
    clone.desk.compiler.remarks(NOTHING);
    clone.pushes(&clone.pushed);
    let base = clone.pushed.change.base.clone();
    assert_eq!(clone.desk.compiler.bases(), [None, Some(base)]);
}

/// Breaks: leave a push to the queue whose repository another machine reads for the lints; or build one here that this
/// machine alone reads, for its submodules, where its row asks for none.
#[test]
fn a_repository_that_another_machine_reads_needs_no_row() {
    let clone = Clone::new();
    clone.desk.compiler.remarks(NOTHING);
    let leaves = "programs = [\"cargo\"]\n[leaves]\nmachine = \"server\"\nunseen = []\nthreads = 4\n";
    let settings = clone.desk.state.path().join("settings/lanes.toml");
    fs::write(&settings, leaves).expect("written");
    let looked = clone.pushes(&clone.pushed);
    assert!(matches!(looked, Looked::Said(_)), "{looked:?}");

    let entry = format!("160000,{},lib", "1".repeat(40));
    fs::create_dir(clone.path.join("lib")).expect("a folder");
    clone
        .path
        .run(&["update-index", "--add", "--cacheinfo", &entry]);
    let base = Desk::merged(&clone.path, 4);
    let pushed = clone.from(&base, 5);
    let Looked::NotHere(why) = clone.pushes(&pushed) else {
        panic!("it was looked at");
    };
    assert!(why.contains("submodules"), "{why}");
    let row = format!("{leaves}[repo.\"o/r\"]\nclippy = \"here\"\n");
    fs::write(&settings, row).expect("written");
    let looked = clone.pushes(&pushed);
    assert!(matches!(looked, Looked::Said(_)), "{looked:?}");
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
    let pack = clone.pack();
    let elsewhere = clone.desk.state.path().join("elsewhere");
    fs::rename(&pack, &elsewhere).expect("moved");
    std::os::unix::fs::symlink(&elsewhere, &pack).expect("a link");
    let answer = clone.asks(&clone.pushed);
    assert!(!matches!(answer, Looked::Said(_)), "{answer:?}");
    assert!(clone.desk.compiler.asked().is_empty());
    assert!(elsewhere.exists());
}

/// Breaks: leave the base of a push without an index, and the lints compare the push with nothing; or read it again for the
/// next push.
#[test]
fn the_base_of_a_push_is_read_once_and_before_it() {
    let clone = Clone::new();
    clone.desk.compiler.remarks(NOTHING);
    clone.pushes(&clone.pushed);
    let next = clone.at(&Desk::head(&clone.path, 3));
    clone.pushes(&next);
    let Pointed { base, head, .. } = &clone.pushed.change;
    let due = [base, head, &next.change.head];
    assert_eq!(clone.built(), due.map(Sha::to_string));
    assert!(clone.shelf().holds(base).expect("a look"));
}

/// Breaks: build a commit that changes a text alone, in a folder of its own, though its base was read; take the answer of the
/// base for one that changes a lock file, for one whose base nobody read, or where no list tells what the base's build read.
#[test]
fn a_push_that_changes_no_code_has_the_answer_of_its_base() {
    let clone = Clone::new();
    clone.desk.compiler.remarks(NOTHING);
    let Pointed { base, .. } = &clone.pushed.change;
    let commit = |file: &str| {
        let path = clone.path.clone();
        path.run(&["checkout", "--quiet", "-B", "words", base.as_str()]);
        fs::write(path.join(file), "# more\n").expect("written");
        clone.at(&path.commit_all("words").parse().expect("a commit"))
    };
    let [text, unlisted, other, lock] =
        ["README.md", "USES.md", "NOTES.md", "Cargo.lock"].map(commit);
    let nothing = Looked::Said(Remarks::default());

    assert_eq!(clone.pushes(&text), nothing);
    let first = [base, &text.change.head].map(Sha::to_string);
    assert_eq!(clone.built(), first, "its base was not read");

    assert_eq!(clone.pushes(&unlisted), nothing);
    let built = [first.to_vec(), vec![unlisted.change.head.to_string()]].concat();
    assert_eq!(clone.built(), built, "no list of its base is kept");

    let read = Desk::index_said(base, NOTHING);
    clone.shelf().keep(&read, None).expect("kept");
    assert_eq!(clone.pushes(&other), nothing);
    assert_eq!(clone.built(), built);
    let (shelf, head) = (clone.shelf(), &other.change.head);
    assert!(shelf.holds(head).expect("a look"));
    assert_eq!(
        shelf.remarks(head).expect("a look"),
        Some(Remarks::default())
    );

    assert_eq!(clone.pushes(&lock), nothing);
    assert_eq!(clone.built()[3..], [lock.change.head.to_string()]);
}

/// Pushes come without a gap, so the duty builds nothing there. Breaks: leave the base of a request to the duty; read it
/// after the next push; or read it again.
#[test]
fn the_base_of_an_open_request_is_read_before_the_next_push() {
    let clone = Clone::new();
    clone.desk.compiler.remarks(NOTHING);
    let Pointed { base, head, .. } = &clone.pushed.change;
    clone.compares(head, base);
    let newer = Desk::merged(&clone.path, 5);
    let pushes = [6, 7].map(|n| clone.from(&newer, n));
    for pushed in &pushes {
        clone.pushes(pushed);
    }
    let [first, second] = pushes.map(|pushed| pushed.change.head);
    let due = [&newer, &first, base, &second];
    assert_eq!(clone.built(), due.map(Sha::to_string));
}

/// Break: read each base of the open requests before the push that waits.
#[test]
fn a_push_that_waits_goes_before_the_second_base() {
    let clone = Clone::new();
    clone.desk.compiler.remarks(NOTHING);
    let Pointed { base, head, .. } = &clone.pushed.change;
    let mut bases = [base.clone(), Desk::merged(&clone.path, 5)];
    clone.compares(head, &bases[0]);
    clone.compares(&Desk::head(&clone.path, 6), &bases[1]);
    bases.sort();
    let newer = Desk::merged(&clone.path, 7);
    let [first, second] = [8, 9].map(|n| clone.from(&newer, n));
    clone.desk.compiler.halts(Some(&bases[0]));
    clone.pushes(&first);
    clone.desk.compiler.begins(&bases[0]);
    clone.hands_over(&second);
    // With too many that wait it is answered as soon as it stands in line.
    clone.served.waiting.store(1 << 10, Ordering::Relaxed);
    assert_eq!(clone.asks(&second), Looked::UnderWay);
    clone.served.waiting.store(0, Ordering::Relaxed);
    clone.desk.compiler.halts(None);
    assert!(matches!(clone.asks(&second), Looked::Said(_)));
    clone.desk.compiler.begins(&bases[1]);
    let [first, second] = [first, second].map(|pushed| pushed.change.head);
    let due = [&newer, &first, &bases[0], &second, &bases[1]];
    assert_eq!(clone.built(), due.map(Sha::to_string));
}

/// Break: try a base that gave nothing for now again after each push.
#[test]
fn a_base_that_gives_nothing_for_now_is_left_to_the_duty() {
    let clone = Clone::new();
    let Pointed { base, head, .. } = &clone.pushed.change;
    clone.compares(head, base);
    clone.desk.compiler.lacks_at(base, "no room");
    let newer = Desk::merged(&clone.path, 5);
    let pushes = [6, 7, 8].map(|n| clone.from(&newer, n));
    for pushed in &pushes {
        clone.pushes(pushed);
    }
    let [first, second, third] = pushes.map(|pushed| pushed.change.head);
    let due = [&newer, &first, base, &second, &third];
    assert_eq!(clone.built(), due.map(Sha::to_string));
}

/// Breaks: leave a merge that waits for its build alone behind the pushes; build its head after the push; build it again at
/// the next one; or build it beside the base of a push, which gives up before a third build ends.
#[test]
fn a_head_whose_merge_waits_is_read_before_the_push() {
    let clone = Clone::new();
    clone.desk.compiler.remarks(NOTHING);
    let merges = Desk::head(&clone.path, 3);
    clone.waits_to_merge(&merges);
    let next = clone.at(&Desk::head(&clone.path, 4));
    for pushed in [&clone.pushed, &next] {
        assert!(matches!(clone.pushes(pushed), Looked::Said(_)));
    }
    let Pointed { base, head, .. } = &clone.pushed.change;
    let due = [base, head, &merges, &next.change.head];
    assert_eq!(clone.built(), due.map(Sha::to_string));
}

/// Breaks: read the commit of main before the push's own where both can go on at once, or in the folder of the branch; answer
/// before that one is read, and the lints compare the push with nothing; or have the push wait for a head that merges.
#[test]
fn a_push_and_its_base_are_read_side_by_side_where_they_can_be() {
    let clone = Clone::new();
    let compiler = &clone.desk.compiler;
    compiler.remarks(NOTHING);
    compiler.goes_beside();
    let merges = Desk::head(&clone.path, 3);
    clone.waits_to_merge(&merges);
    let Pointed { base, head, .. } = &clone.pushed.change;
    clone.hands_over(&clone.pushed);
    compiler.halts(Some(base));
    thread::scope(|scope| {
        let push = scope.spawn(|| clone.asks(&clone.pushed));
        compiler.begins(base);
        compiler.begins(head);
        assert_eq!(clone.built().len(), 2, "{:?}", clone.built());
        assert!(!push.is_finished());
        compiler.halts(Some(&merges));
        let looked = push.join().expect("an answer");
        assert!(matches!(looked, Looked::Said(_)), "{looked:?}");
    });
    assert!(clone.shelf().holds(base).expect("a look"));
    compiler.begins(&merges);
    compiler.halts(None);
    let built = clone.built().into_iter().zip(clone.places());
    let built: BTreeMap<_, _> = built.collect();
    assert_eq!(built[base.as_str()], Place::Main);
    let of_branch = Place::Branch(BranchFolder::of("mend"));
    assert_eq!(built[head.as_str()], of_branch);
}

/// Breaks: read the base of a push in main's folder, where the next push stops it, though this machine builds a commit with
/// submodules; look for one in the push's own commit alone, or in its base alone; or have the push wait for a head that merges.
#[test]
fn a_push_with_a_submodule_and_its_base_are_read_one_after_the_other() {
    for is_in_base in [false, true] {
        let clone = Clone::new();
        let compiler = &clone.desk.compiler;
        compiler.remarks(NOTHING);
        compiler.goes_beside();
        let old = &clone.pushed.change.base;
        let info = format!("160000,{old},lib/oil");
        let adds = ["update-index", "--add", "--cacheinfo", &info];
        clone.path.run(&adds);
        clone.path.run(&["commit", "-q", "-m", "a library"]);
        let with: Sha = clone.path.head().parse().expect("a commit");
        let (base, head) = match is_in_base {
            true => {
                clone.path.run(&["checkout", "-q", "-B", "wider"]);
                clone.path.run(&["rm", "-q", "--cached", "lib/oil"]);
                clone.path.run(&["commit", "-q", "-m", "no library"]);
                let head = clone.path.head().parse().expect("a commit");
                clone.path.run(&["checkout", "-q", "trunk"]);
                (with, head)
            }
            false => {
                clone.path.run(&["branch", "-f", "wider", with.as_str()]);
                clone.path.run(&["reset", "-q", "--hard", old.as_str()]);
                (old.clone(), with)
            }
        };
        let mut pushed = clone.at(&head);
        pushed.change.base = base.clone();
        pushed.commits = [head.clone()].into();
        let merges = Desk::head(&clone.path, 3);
        clone.waits_to_merge(&merges);
        let looked = clone.pushes(&pushed);
        assert!(matches!(looked, Looked::Said(_)), "{looked:?}");
        assert_eq!(clone.built()[..2], [&base, &head].map(Sha::to_string));
        let of_branch = Place::Branch(BranchFolder::of("mend"));
        assert_eq!(clone.places()[..2], [of_branch, of_branch]);
    }
}

/// Breaks: ring for the push's own commit alone, and a draft in line that waits for the base, or for the head that merges,
/// waits on.
#[test]
fn what_is_read_before_a_push_rings_though_the_push_gets_no_answer() {
    for is_base_read in [false, true] {
        let clone = Clone::new();
        let Pointed { base, head, .. } = &clone.pushed.change;
        if is_base_read {
            let index = Desk::index_with_tests(base);
            clone.shelf().keep(&index, None).expect("kept");
            clone.waits_to_merge(&Desk::head(&clone.path, 3));
        }
        clone.desk.compiler.lacks_at(head, "no room");
        let looked = clone.pushes(&clone.pushed);
        assert!(matches!(looked, Looked::NotHere(_)), "{looked:?}");
        let mut news = clone.drafts.taken().expect("what waits on it");
        // Without its daemon a bell that never rang fails the wait.
        drop(clone);
        news.wait().expect("it rings");
    }
}
