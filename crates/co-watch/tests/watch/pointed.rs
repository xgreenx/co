//! What a command points at in a clone: it is handed over whole, built as other people's code, and answered by itself.

use std::{
    collections::BTreeSet,
    fs::{
        self,
        File,
        Permissions,
    },
    os::unix::fs::{
        PermissionsExt as _,
        symlink,
    },
    path::PathBuf,
    slice,
    sync::{
        Arc,
        atomic::AtomicUsize,
    },
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_callers::{
    NoIndex,
    ReadBy,
    Shelf,
    Why,
};
use co_core::{
    Sha,
    System,
    daemon::Serves as _,
};
use co_fixtures::github::{
    FakeGitHub,
    Repo as _,
};
use co_watch::{
    callersindex::{
        IndexNews,
        KeepsNothing,
        Left,
        Place,
        UnderReview,
    },
    duty::Duty as _,
    event::GitHubEvent,
    pointed::{
        Before,
        PointAsk,
        PointServed,
        Pointed,
        Pointing,
    },
    prs::Hears as _,
};
use jiff::Timestamp;

use crate::callersindex::{
    Comes,
    Desk,
    Open,
    Unread,
};

/// How a change stands, for a command that does not wait.
trait Stands {
    fn stands(&self, pointed: &Pointed) -> Pointing;
}

impl Stands for PointServed {
    fn stands(&self, pointed: &Pointed) -> Pointing {
        let pointed = pointed.clone();
        let waits = false;
        self.serve(PointAsk { pointed, waits }).expect("an answer")
    }
}

/// A clone of a repository that nobody named, with a change in it that was pushed nowhere.
struct Clone {
    desk: Desk,
    path: PathBuf,
    pointed: Pointed,
}

impl Clone {
    fn new() -> Clone {
        let desk = Desk::new();
        let (path, base) = desk.main_of("far/away");
        let head = Desk::head(&path, 2);
        Clone {
            pointed: Pointed {
                repo: "far/away".parse().expect("a repository"),
                base,
                head,
            },
            path,
            desk,
        }
    }

    fn members(&self) -> PathBuf {
        self.desk.state.path().join("members")
    }

    fn hands_over(&self, pointed: &Pointed) {
        pointed
            .hand_over(&self.path, &self.members(), &System::default())
            .expect("handed over");
    }

    /// The file that is handed over of `pointed`.
    fn pack(&self, pointed: &Pointed) -> PathBuf {
        let name = format!("{}-{}.pack", pointed.base, pointed.head);
        self.members().join("pointed/far/away").join(name)
    }

    /// Lets go the indexes of what somebody pointed at.
    fn forgets(&self) {
        let pointed = self.desk.state.path().join("indexes/far/away/pointed");
        fs::remove_dir_all(pointed).expect("it is there");
    }

    /// How many copies the daemon holds of what somebody pointed at.
    fn copies(&self) -> usize {
        let copies = fs::read_dir(self.desk.state.path().join("pointed"));
        copies.expect("a folder").count()
    }

    fn passes(&self) -> bool {
        let mut duty = self.desk.duty(FakeGitHub::new(), &[]);
        duty.pass(&mut KeepsNothing, Desk::at(0)).is_ok()
    }

    /// Answers a command that asks how a change stands, while `news` tells the duty.
    fn served(&self, news: &Arc<IndexNews>) -> PointServed {
        PointServed {
            state: self.desk.state.path().to_owned(),
            waiting: AtomicUsize::new(0),
            members: self.members(),
            reviewed: Arc::new(Open(Vec::new())),
            news: Arc::clone(news),
        }
    }

    /// The indexes of what somebody pointed at, and those of the repository itself.
    fn shelves(&self) -> [Shelf; 2] {
        let own = Shelf::of(self.desk.state.path(), &self.pointed.repo);
        [own.pointed(), own]
    }

    fn holds(&self, commit: &Sha) -> [bool; 2] {
        self.shelves()
            .map(|shelf| shelf.holds(commit).expect("a look"))
    }
}

/// Breaks: ask for a setting, a request or a push; build it as our own code; keep it where the repository's own commits are
/// compared; or build it at each pass.
#[test]
fn a_change_of_a_clone_that_nobody_named_is_built_as_other_people_s() {
    let clone = Clone::new();
    let Pointed { base, head, .. } = &clone.pointed;
    clone.hands_over(&clone.pointed);
    assert!(clone.passes());
    let made = |commit: &Sha| ("far/away".to_owned(), commit.to_string());
    assert_eq!(clone.desk.compiler.asked(), [made(base), made(head)]);
    let at = |left| Place::Pointed { left };
    assert_eq!(
        clone.desk.compiler.places(),
        [at(Left::ByOthers), at(Left::ByItsStart)]
    );
    assert_eq!(clone.desk.compiler.let_go(), ["far/away"]);
    for commit in [base, head] {
        assert_eq!(clone.holds(commit), [true, false], "{commit}");
    }
    assert!(!clone.pack(&clone.pointed).exists());
    assert_eq!(clone.copies(), 0);

    // Another change from the same commit.
    let next = Pointed {
        head: Desk::head(&clone.path, 3),
        ..clone.pointed.clone()
    };
    clone.hands_over(&next);
    assert!(clone.passes() && clone.passes());
    assert_eq!(clone.desk.compiler.asked()[2..], [made(&next.head)]);
    assert_eq!(clone.desk.compiler.places()[2..], [at(Left::ByOthers)]);
    assert_eq!(clone.desk.compiler.let_go().len(), 2);

    // The same last commit from one that nobody read: its folder goes though the last commit is not built there.
    let wider = Pointed {
        base: Desk::head(&clone.path, 4),
        ..next.clone()
    };
    clone.hands_over(&wider);
    assert!(clone.passes());
    assert_eq!(clone.desk.compiler.asked()[3..], [made(&wider.base)]);
    assert_eq!(clone.desk.compiler.let_go().len(), 3);
    for commit in [&next.head, &wider.base] {
        let note = clone.shelves()[0].note(commit).expect("a look");
        assert_eq!(
            note.expect("a note").base,
            None,
            "each base has its own answer"
        );
    }
}

/// Break: build a change of a repository where nobody works without the features that the settings name for it.
#[test]
fn a_change_of_a_clone_is_built_with_the_features_of_its_repository() {
    let clone = Clone::new();
    let read_by = ReadBy {
        features: ["more".parse().expect("a feature")].into(),
        ..ReadBy::default()
    };
    clone.desk.compiler.says(Some(read_by.clone()));
    clone.hands_over(&clone.pointed);
    assert!(clone.passes());
    let both = [read_by.clone(), read_by];
    assert_eq!(clone.desk.compiler.read_by(), both, "the base and the head");
}

/// A build goes on where its daemon ends, and starts git in its copy until its end. Breaks: make the copy of a change where a
/// daemon before made its own; take away one that such a build may read; or leave it once that build ended.
#[test]
fn a_copy_of_a_daemon_before_stays_until_its_build_ended() {
    let clone = Clone::new();
    let state = clone.desk.state.path();
    let left = [
        "pointed/copy.git",
        "pointed/1-a.git",
        "pushed/1-b.git",
        "texts/1-c.git",
    ]
    .map(|copy| state.join(copy).join("objects"));
    for objects in &left {
        fs::create_dir_all(objects).expect("a folder");
    }
    clone.desk.compiler.builds_for_one_before(true);
    clone.hands_over(&clone.pointed);
    assert!(clone.passes());
    assert_eq!(clone.desk.compiler.asked().len(), 2, "a new one is built");
    for objects in &left {
        assert!(objects.exists(), "{}", objects.display());
    }
    assert_eq!(clone.copies(), 2, "its own went");
    clone.desk.compiler.builds_for_one_before(false);
    assert!(clone.passes());
    for objects in &left {
        let copy = objects.parent().expect("a copy");
        assert!(!copy.exists(), "{}", copy.display());
    }
}

/// Breaks: leave a commit without a list of its tests that was built behind another and that a change starts from now; or build it
/// again once it has one.
#[test]
fn a_start_that_was_built_behind_another_commit_gets_its_list_of_tests() {
    let clone = Clone::new();
    let head = &clone.pointed.head;
    let alone = Pointed {
        base: head.clone(),
        ..clone.pointed.clone()
    };
    let is_due = || {
        let due = clone.shelves()[0].due((head, head), Timestamp::UNIX_EPOCH);
        !due.expect("a look").is_empty()
    };
    clone.desk.compiler.compiles_code();
    for (pointed, builds, is_due_then) in [
        (&clone.pointed, 2, true),
        (&alone, 3, false),
        (&alone, 3, false),
    ] {
        clone.hands_over(pointed);
        assert!(clone.passes());
        assert_eq!(clone.desk.compiler.asked().len(), builds);
        assert_eq!(is_due(), is_due_then, "{pointed:?}");
    }
    let last = Place::Pointed {
        left: Left::ByOthers,
    };
    assert_eq!(clone.desk.compiler.places().last(), Some(&last));
}

/// Break: build a start for its list of tests at each command, though the last try gave none.
#[test]
fn a_start_whose_build_for_its_tests_failed_rests_until_its_next_try() {
    let clone = Clone::new();
    let alone = Pointed {
        base: clone.pointed.head.clone(),
        ..clone.pointed.clone()
    };
    let builds = |pointed, minutes| {
        clone.hands_over(pointed);
        let mut duty = clone.desk.duty(FakeGitHub::new(), &[]);
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        clone.desk.compiler.asked().len()
    };
    clone.desk.compiler.compiles_code();
    assert_eq!(builds(&clone.pointed, 0), 2);
    clone.desk.compiler.lacks("no room");
    let tries = [0, 1, 59, 61].map(|minutes| builds(&alone, minutes));
    assert_eq!(tries, [3, 3, 3, 4]);
    assert_eq!(clone.holds(&alone.head), [true, false]);
}

/// Breaks: build it again at each command; or leave the folder of a build that failed.
#[test]
fn a_commit_that_does_not_compile_is_built_once_until_its_next_try() {
    let clone = Clone::new();
    let base = Pointed {
        head: clone.pointed.base.clone(),
        ..clone.pointed.clone()
    };
    clone.desk.compiler.lacks("no room");
    let builds = |minutes| {
        clone.hands_over(&base);
        let mut duty = clone.desk.duty(FakeGitHub::new(), &[]);
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        clone.desk.compiler.asked().len()
    };
    assert_eq!([0, 1, 59, 61].map(builds), [1, 1, 1, 2]);
    assert_eq!(clone.desk.compiler.let_go().len(), 2);
}

/// Breaks: read through a link what the command itself may not; take a file for the commits that its name tells; or let one
/// that does not read keep the next one back, come again at each pass, or take the place of what was built.
#[test]
fn a_file_that_is_no_pack_of_its_commits_is_refused_alone() {
    let clone = Clone::new();
    let secret = clone.desk.state.path().join("secret");
    let named = |base: &str| Pointed {
        base: Desk::commit(base),
        ..clone.pointed.clone()
    };
    clone.hands_over(&clone.pointed);
    let whole = clone.pack(&clone.pointed);
    fs::rename(&whole, &secret).expect("moved");
    let (link, other, garbage) = (named("1"), named("2"), named("3"));
    symlink(&secret, clone.pack(&link)).expect("a link");
    fs::copy(&secret, clone.pack(&other)).expect("a copy");
    fs::write(clone.pack(&garbage), "no pack").expect("written");
    let alone = Pointed {
        base: clone.pointed.head.clone(),
        ..clone.pointed.clone()
    };
    clone.hands_over(&alone);
    assert!(clone.passes());
    let asked = clone.desk.compiler.asked();
    let head = ("far/away".to_owned(), alone.head.to_string());
    assert_eq!(asked, [head]);
    for refused in [&link, &other, &garbage] {
        assert!(!clone.pack(refused).exists(), "{refused:?}");
    }
    assert!(secret.exists());
    assert!(clone.passes(), "none of them comes again");
    // What was built of the same commit stays, also where one that does not read comes after it.
    fs::write(clone.pack(&garbage), "no pack").expect("written");
    assert!(clone.passes());
    assert!(!clone.pack(&garbage).exists());
    assert_eq!(clone.holds(&alone.head), [true, false]);
}

/// Breaks: let one folder that does not read keep the others back; follow a link in place of a folder to what stands outside
/// of the members' own; or take away there what is called as a change.
#[test]
fn a_folder_that_does_not_read_or_leads_elsewhere_is_passed_over_alone() {
    let clone = Clone::new();
    clone.hands_over(&clone.pointed);
    let pointed = clone.members().join("pointed");
    let outside = clone.desk.state.path().join("outside");
    fs::create_dir(&outside).expect("a folder");
    let name = clone.pack(&clone.pointed);
    let name = name.file_name().expect("its name");
    let [pack, laid] = [outside.join(name), outside.join("laid-Xy12")];
    fs::copy(clone.pack(&clone.pointed), &pack).expect("a copy");
    fs::create_dir(&laid).expect("a folder");
    fs::write(laid.join("half"), "half").expect("written");
    let old = File::open(&laid).expect("the folder");
    old.set_modified(Desk::at(0).into()).expect("its time");
    fs::create_dir(pointed.join("aa")).expect("a folder");
    symlink(&outside, pointed.join("aa/linked")).expect("a link");
    let closed = pointed.join("aa/closed");
    fs::create_dir(&closed).expect("a folder");
    fs::set_permissions(&closed, Permissions::from_mode(0o000)).expect("closed");

    let mut duty = clone.desk.duty(FakeGitHub::new(), &[]);
    let passed = duty.pass(&mut KeepsNothing, Desk::at(60));
    fs::set_permissions(&closed, Permissions::from_mode(0o700)).expect("open again");
    passed.expect("a pass");
    assert_eq!(clone.holds(&clone.pointed.head), [true, false]);
    let asked = clone.desk.compiler.asked();
    assert!(
        asked.iter().all(|(repo, _)| repo == "far/away"),
        "{asked:?}"
    );
    assert!(pack.exists() && laid.join("half").exists());
}

/// Breaks: write anything into the repository that a change is handed over from, which may be a copy that is not the command's own.
#[test]
fn a_change_is_handed_over_from_a_copy_that_takes_no_writes() {
    let clone = Clone::new();
    let copy = clone.desk.state.path().join("away.git");
    clone
        .path
        .run(&["clone", "-q", "--bare", ".", &copy.to_string_lossy()]);
    // A folder comes before those in it.
    let mut folders = vec![copy.clone()];
    let mut next = 0;
    while let Some(folder) = folders.get(next) {
        let inside = fs::read_dir(folder).expect("a folder");
        let inside = inside.map(|one| one.expect("an entry").path());
        let inside: Vec<PathBuf> = inside.filter(|one| one.is_dir()).collect();
        folders.extend(inside);
        next += 1;
    }
    let allows = |mode| {
        for folder in &folders {
            let mode = Permissions::from_mode(mode);
            fs::set_permissions(folder, mode).expect("its mode");
        }
    };
    allows(0o555);
    let handed = clone
        .pointed
        .hand_over(&copy, &clone.members(), &System::default());
    allows(0o755);
    handed.expect("handed over");
    assert!(clone.passes());
    assert_eq!(clone.holds(&clone.pointed.head), [true, false]);
}

/// Breaks: leave what a killed command packed; take away what one still packs; or take away what no command laid there.
#[test]
fn what_a_killed_command_packed_goes_once_no_packing_is_as_old() {
    let clone = Clone::new();
    clone.hands_over(&clone.pointed);
    let folder = clone.members().join("pointed/far/away");
    let [laid, other] = ["laid-Xy12", "notes"].map(|name| folder.join(name));
    for made in [&laid, &other] {
        fs::create_dir(made).expect("a folder");
        fs::create_dir(made.join("pack")).expect("a folder");
        for half in ["half", "pack/tmp_pack_1"] {
            fs::write(made.join(half), "half").expect("written");
        }
        let made = File::open(made).expect("the folder");
        made.set_modified(Desk::at(0).into()).expect("its time");
    }
    let stands = |minutes| {
        let mut duty = clone.desk.duty(FakeGitHub::new(), &[]);
        duty.pass(&mut KeepsNothing, Desk::at(minutes))
            .expect("a pass");
        [&laid, &other].map(|made| made.exists())
    };
    assert_eq!(stands(9), [true, true]);
    assert_eq!(stands(10), [false, true]);
    assert_eq!(clone.holds(&clone.pointed.head), [true, false]);
}

/// Break: build all that was handed over before a request of ours is looked for again.
#[test]
fn a_request_that_comes_during_a_build_goes_before_the_next_change_of_a_clone() {
    let clone = Clone::new();
    let next = Pointed {
        head: Desk::head(&clone.path, 3),
        ..clone.pointed.clone()
    };
    for pointed in [&clone.pointed, &next] {
        clone.hands_over(pointed);
    }
    let [first, second] = [&clone.pointed.head, &next.head];
    let (origin, main) = clone.desk.main_of("p/q");
    let comes = UnderReview {
        name: "https://github.com/p/q/pull/7".parse().expect("a request"),
        ..clone.desk.request(&Desk::head(&origin, 2))
    };
    let theirs = UnderReview {
        ours: false,
        draft: true,
        ..comes.clone()
    };
    let mut duty = clone.desk.duty(FakeGitHub::new(), &[]);
    duty.reviewed = Arc::new(Comes {
        open: Open(vec![theirs, comes.clone()]),
        compiler: clone.desk.compiler.clone(),
    });
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    let asked = clone.desk.compiler.asked();
    let commits: Vec<&str> = asked.iter().map(|(_, commit)| &**commit).collect();
    let made = [&clone.pointed.base, first, &main, &comes.head, second];
    assert_eq!(commits, made.map(Sha::as_str));
}

/// Break: leave the change marked as the one that is built once its build made way.
#[test]
fn a_change_whose_build_was_stopped_is_told_to_wait_while_a_head_of_ours_is_built() {
    let clone = Clone::new();
    let compiler = &clone.desk.compiler;
    clone.hands_over(&clone.pointed);
    let (origin, _) = clone.desk.main_of("p/q");
    let comes = UnderReview {
        name: "https://github.com/p/q/pull/7".parse().expect("a request"),
        ..clone.desk.request(&Desk::head(&origin, 2))
    };
    let theirs = UnderReview {
        ours: false,
        draft: true,
        ..comes.clone()
    };
    let (news, heard) = clone.desk.hears();
    let served = clone.served(&Arc::new(news));
    let mut duty = clone.desk.duty(FakeGitHub::new(), &[]);
    duty.heard = heard;
    compiler.stops_pointed();
    compiler.halts(Some(&comes.head));
    duty.reviewed = Arc::new(Comes {
        open: Open(vec![theirs, comes]),
        compiler: compiler.clone(),
    });
    let told = thread::scope(|scope| {
        let pass = scope.spawn(|| duty.pass(&mut KeepsNothing, Desk::at(0)));
        compiler.begun(|places| {
            places
                .iter()
                .any(|place| matches!(place, Place::Request(_)))
        });
        let told = served.stands(&clone.pointed);
        compiler.halts(None);
        pass.join().expect("no panic").expect("a pass");
        told
    });
    let (own, others) = (true, 0);
    assert_eq!(told, Pointing::Behind(Before { own, others }));
    assert_eq!(served.stands(&clone.pointed), Pointing::Rests);
}

/// Breaks: let go what was handed over, or its folder, as its build is stopped; leave it to a later pass; build it from
/// nothing; or go on there with another change.
#[test]
fn a_change_whose_build_was_stopped_goes_on_before_the_next() {
    let clone = Clone::new();
    let compiler = &clone.desk.compiler;
    let next = Pointed {
        base: Desk::head(&clone.path, 4),
        head: Desk::head(&clone.path, 3),
        ..clone.pointed.clone()
    };
    for pointed in [&clone.pointed, &next] {
        clone.hands_over(pointed);
    }
    let [first, second] = [&clone.pointed, &next];
    let at = |left| Place::Pointed { left };
    compiler.stops_pointed();
    assert!(clone.passes());
    let built: Vec<_> = compiler
        .asked()
        .into_iter()
        .map(|(_, commit)| commit)
        .collect();
    let due = [first, first, first, second, second];
    let due = [
        &due[0].base,
        &due[1].base,
        &due[2].head,
        &due[3].base,
        &due[4].head,
    ];
    assert_eq!(built, due.map(Sha::to_string));
    assert_eq!(
        compiler.places(),
        [
            at(Left::ByOthers),
            at(Left::ByItself),
            at(Left::ByItsStart),
            at(Left::ByOthers),
            at(Left::ByItsStart)
        ]
    );
    assert_eq!(compiler.let_go().len(), 2);
    for pack in [first, second].map(|one| clone.pack(one)) {
        assert!(!pack.exists(), "{}", pack.display());
    }
}

/// Breaks: have a head of ours wait for the end of the build that a command asked for; or stop that for a push which brings
/// none: to another branch, of a commit that is built, or one that deletes the branch.
#[test]
fn a_push_to_an_open_request_stops_the_build_that_a_command_asked_for() {
    let clone = Clone::new();
    let compiler = &clone.desk.compiler;
    let (origin, _) = clone.desk.main_of("p/q");
    let head = Desk::head(&origin, 2);
    let ours = UnderReview {
        name: "https://github.com/p/q/pull/7".parse().expect("a request"),
        branch: Some("topic".to_owned()),
        ..clone.desk.request(&head)
    };
    let (news, heard) = clone.desk.hears();
    let mut duty = clone.desk.duty(FakeGitHub::new(), &[]);
    duty.heard = heard;
    duty.reviewed = Arc::new(Open(vec![ours]));
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    let own = Shelf::of(
        clone.desk.state.path(),
        &"p/q".parse().expect("a repository"),
    );
    assert!(own.holds(&head).expect("a look"));
    let newer = Desk::head(&origin, 3);

    for (branch, commit, stops) in [
        ("other", Some(&newer), 0),
        ("topic", Some(&head), 0),
        ("topic", None, 0),
        ("topic", Some(&newer), 1),
    ] {
        clone.hands_over(&clone.pointed);
        let begun = compiler.places().len();
        compiler.halts(Some(&clone.pointed.head));
        thread::scope(|scope| {
            let pass = scope.spawn(|| duty.pass(&mut KeepsNothing, Desk::at(0)));
            compiler.begun(|places| {
                places[begun..].iter().any(|place| {
                    matches!(place, Place::Pointed { left } if *left == Left::ByItsStart)
                })
            });
            news.hear(&GitHubEvent {
                head: commit.cloned(),
                ..Desk::push("p/q", branch)
            });
            compiler.halts(None);
            pass.join().expect("no panic").expect("a pass");
        });
        assert_eq!(compiler.yielded(), stops, "{branch} {commit:?}");
        assert_eq!(clone.pack(&clone.pointed).exists(), stops > 0);
        clone.forgets();
    }
}

/// Breaks: go on with what a command asked for before GitHub tells the head that it made way for, or before that is built; say
/// that it is built meanwhile;
/// let its folder go meanwhile; or wait for good where none is told.
#[test]
fn what_made_way_for_a_pushed_head_goes_on_behind_it() {
    for is_told in [true, false] {
        let clone = Clone::new();
        let compiler = &clone.desk.compiler;
        let (origin, _) = clone.desk.main_of("p/q");
        let first = Desk::head(&origin, 2);
        let ours = |head: &Sha| UnderReview {
            name: "https://github.com/p/q/pull/7".parse().expect("a request"),
            branch: Some("topic".to_owned()),
            ..clone.desk.request(head)
        };
        let (news, heard) = clone.desk.hears();
        let news = Arc::new(news);
        let mut duty = clone.desk.duty(FakeGitHub::new(), &[]);
        duty.heard = heard;
        duty.reviewed = Arc::new(Open(vec![ours(&first)]));
        duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
        let newer = Desk::head(&origin, 3);
        clone.hands_over(&clone.pointed);
        let head = &clone.pointed.head;
        compiler.halts(Some(head));
        let begun = compiler.places().len();
        thread::scope(|scope| {
            let pass = scope.spawn(|| duty.pass(&mut KeepsNothing, Desk::at(0)));
            compiler.begun(|places| places.len() == begun + 2);
            news.hear(&GitHubEvent {
                head: Some(newer.clone()),
                ..Desk::push("p/q", "topic")
            });
            pass.join().expect("no panic").expect("a pass");
        });
        let (own, others) = (true, 0);
        let told = clone.served(&news).stands(&clone.pointed);
        assert_eq!(told, Pointing::Behind(Before { own, others }));
        let stopped = compiler.asked().len();
        duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
        assert_eq!(compiler.asked().len(), stopped, "the head is to come");
        assert_eq!(duty.next(Desk::at(0)), Some(Desk::at(1)));
        let kept = || compiler.kept().get(&clone.pointed.repo).cloned();
        let left = Left::ByItsStart;
        let folder = BTreeSet::from([Place::Pointed { left }]);
        assert_eq!(kept(), Some(Some(folder)));

        let (minute, due) = match is_told {
            true => {
                duty.reviewed = Arc::new(Open(vec![ours(&newer)]));
                (0, vec![&newer, head])
            }
            false => (1, vec![head]),
        };
        duty.pass(&mut KeepsNothing, Desk::at(minute))
            .expect("a pass");
        let asked = compiler.asked();
        let built: Vec<_> = asked[stopped..].iter().map(|(_, one)| &**one).collect();
        assert_eq!(built, due.into_iter().map(Sha::as_str).collect::<Vec<_>>());
        assert_eq!(duty.next(Desk::at(minute)), None);
        assert_eq!(kept(), None, "nothing of it is kept any more");
        assert!(!clone.pack(&clone.pointed).exists());
    }
}

/// Breaks: build for a command what the repository's own shelf holds; or take an index from there that has no list of its tests.
#[test]
fn a_commit_that_the_own_shelf_holds_is_not_built_for_a_command() {
    let clone = Clone::new();
    let Pointed { base, head, .. } = &clone.pointed;
    let [pointed, own] = clone.shelves();
    let index = Desk::index_with_tests(base);
    let alone = Pointed {
        head: base.clone(),
        ..clone.pointed.clone()
    };
    own.keep(&index.clone().without_tests(), None)
        .expect("kept");
    clone.hands_over(&alone);
    assert!(clone.passes());
    assert_eq!(clone.desk.compiler.asked().len(), 1, "it lacks the list");

    clone.forgets();
    own.keep(&index, None).expect("kept");
    clone.hands_over(&clone.pointed);
    assert!(clone.passes());
    let asked = clone.desk.compiler.asked();
    assert_eq!(asked[1..], [("far/away".to_owned(), head.to_string())]);
    let left = Left::ByOthers;
    assert_eq!(clone.desk.compiler.places()[1], Place::Pointed { left });
    assert_eq!(clone.holds(base), [true, true]);
    let due = pointed.due((base, base), Timestamp::UNIX_EPOCH);
    assert!(due.expect("a look").is_empty(), "its list came along");
}

/// Breaks: have a head built twice that the daemon builds by itself; wait for one that it read and passed over; hold a thread for
/// each of any number of commands; say that a change was built that was not handed over; or
/// keep whoever waits past the end of the build; or have the head of a stranger's request handed over.
#[test]
fn whoever_points_at_a_change_hears_of_the_end_of_its_build() {
    let clone = Clone::new();
    let (news, heard) = clone.desk.hears();
    let news = Arc::new(news);
    let served = |open, waiting| {
        Arc::new(PointServed {
            state: clone.desk.state.path().to_owned(),
            waiting: AtomicUsize::new(waiting),
            members: clone.members(),
            reviewed: Arc::new(Open(open)),
            news: Arc::clone(&news),
        })
    };
    let ask = |waits| PointAsk {
        pointed: clone.pointed.clone(),
        waits,
    };
    let mut ours = clone.desk.request(&clone.pointed.head);
    ours.name = "https://github.com/far/away/pull/7"
        .parse()
        .expect("a request");
    let not_ours = UnderReview {
        ours: false,
        ..ours.clone()
    };
    let stands = served(vec![not_ours], 0).serve(ask(true));
    assert_eq!(stands.expect("an answer"), Pointing::Outside);
    let of_request = served(vec![ours], 0);
    let stands = || of_request.serve(ask(true)).expect("an answer");
    assert_eq!(stands(), Pointing::Soon);
    let another = Desk::commit("c");
    let tried = |again| NoIndex::NotNow {
        why: "no room".to_owned(),
        again,
    };
    let base = &clone.pointed.base;
    for (by, gave, stands_so) in [
        (&another, NoIndex::Never(Why::Untouched), Pointing::Rests),
        (base, NoIndex::Never(Why::Untouched), Pointing::Rests),
        (base, tried(Timestamp::MAX), Pointing::Rests),
        (base, tried(Desk::at(0)), Pointing::Soon),
    ] {
        clone.shelves()[1]
            .keep_none(&clone.pointed.head, Some(by), gave.clone())
            .expect("kept");
        assert_eq!(stands(), stands_so, "{gave:?} since {by}");
    }
    let crowded = served(Vec::new(), 16);
    let served = served(Vec::new(), 0);
    let stands = |waits| served.serve(ask(waits)).expect("an answer");
    assert_eq!(stands(true), Pointing::Rests);
    clone.hands_over(&clone.pointed);
    let next = Before {
        own: false,
        others: 0,
    };
    assert_eq!(stands(false), Pointing::Behind(next));
    let began = Instant::now();
    let at_once = crowded.serve(ask(true)).expect("an answer");
    assert!(began.elapsed() < Duration::from_secs(50), "it waited");
    assert_eq!(
        at_once,
        Pointing::Behind(next),
        "one more than wait at once"
    );

    let mut duty = clone
        .desk
        .duty(FakeGitHub::new(), slice::from_ref(&Desk::commit("b")));
    duty.reviewed = Arc::new(Open(Vec::new()));
    duty.heard = heard;
    let waits = {
        let (served, ask) = (Arc::clone(&served), ask(true));
        thread::spawn(move || served.serve(ask).expect("an answer"))
    };
    duty.pass(&mut KeepsNothing, Desk::at(0)).expect("a pass");
    assert_eq!(waits.join().expect("it ends"), Pointing::Rests);
}

/// Breaks: say of a change that waits that it is built now; count one that was handed over later among those before it, or leave
/// out the one that is built; or build them in the order of their names.
#[test]
fn a_change_that_waits_is_told_how_many_builds_go_before_it() {
    let clone = Clone::new();
    let (news, heard) = clone.desk.hears();
    let served = clone.served(&Arc::new(news));
    let stands = |pointed: &Pointed| served.stands(pointed);
    let mut changes: Vec<_> = (2..6)
        .map(|n| Pointed {
            head: Desk::head(&clone.path, n),
            ..clone.pointed.clone()
        })
        .collect();
    changes.sort_by(|one, other| one.head.as_str().cmp(other.head.as_str()));
    // By their names each would go before those that were handed over earlier.
    changes.reverse();
    let [line @ .., late] = &changes[..] else {
        panic!("no change");
    };
    line.iter().for_each(|one| clone.hands_over(one));

    let compiler = &clone.desk.compiler;
    compiler.halts(Some(&line[0].head));
    let mut duty = clone.desk.duty(FakeGitHub::new(), &[]);
    duty.reviewed = Arc::new(Open(Vec::new()));
    duty.heard = heard;
    let behind = |others| Pointing::Behind(Before { own: false, others });
    thread::scope(|scope| {
        let pass = scope.spawn(|| duty.pass(&mut KeepsNothing, Desk::at(0)).is_ok());
        compiler.begun(|places| places.len() == 2);
        clone.hands_over(late);
        let told: Vec<_> = line.iter().chain([late]).map(stands).collect();
        compiler.halts(None);
        let expected = [Pointing::UnderWay, behind(1), behind(2), behind(3)];
        assert_eq!(told, expected);
        assert!(pass.join().expect("it ends"));
    });
    assert_eq!(stands(&line[2]), Pointing::Rests);
}

/// Break: count a change that was passed, since a push of its repository is built, as one that goes before what is built now.
#[test]
fn a_change_that_was_passed_stands_behind_the_one_that_is_built() {
    let clone = Clone::new();
    let (news, heard) = clone.desk.hears();
    let news = Arc::new(news);
    let served = clone.served(&news);
    // By its name it goes first.
    let passed = Pointed {
        repo: "far/ahead".parse().expect("a repository"),
        ..clone.pointed.clone()
    };
    for one in [&passed, &clone.pointed] {
        clone.hands_over(one);
    }
    let compiler = &clone.desk.compiler;
    compiler.halts(Some(&clone.pointed.head));
    let mut duty = clone.desk.duty(FakeGitHub::new(), &[]);
    duty.heard = heard;
    let push = news.wants(&passed.repo);
    thread::scope(|scope| {
        let pass = scope.spawn(|| duty.pass(&mut KeepsNothing, Desk::at(0)).is_ok());
        compiler.begun(|places| places.len() == 2);
        let told = [&clone.pointed, &passed].map(|one| served.stands(one));
        drop(push);
        compiler.halts(None);
        let (own, others) = (false, 1);
        let behind = Pointing::Behind(Before { own, others });
        assert_eq!(told, [Pointing::UnderWay, behind]);
        assert!(pass.join().expect("it ends"));
    });
    assert_eq!(served.stands(&passed), Pointing::Rests);
}

/// Breaks: tell of builds of the daemon's own where none goes on, or leave out one of a main branch or of a request.
#[test]
fn the_daemon_s_own_builds_go_before_a_change_while_they_go_on() {
    let behind = |own| Pointing::Behind(Before { own, others: 0 });
    for is_request in [true, false] {
        let clone = Clone::new();
        let desk = &clone.desk;
        let mut duty = desk.duty(FakeGitHub::new(), &[]);
        let built = match is_request {
            true => {
                let (_, head) = desk.head_beside_main();
                duty.reviewed = Arc::new(Open(vec![desk.request(&head)]));
                head
            }
            false => {
                desk.project(&["o/r"]);
                let repo = "o/r".parse().expect("a repository");
                duty.reviewed = Arc::new(Unread(Some(repo)));
                desk.main_of("o/r").1
            }
        };
        let (news, heard) = desk.hears();
        duty.heard = heard;
        let served = clone.served(&Arc::new(news));
        desk.compiler.halts(Some(&built));
        thread::scope(|scope| {
            let pass = scope.spawn(|| duty.pass(&mut KeepsNothing, Desk::at(0)).is_ok());
            desk.compiler.begins(&built);
            clone.hands_over(&clone.pointed);
            let told = served.stands(&clone.pointed);
            desk.compiler.halts(None);
            assert_eq!(told, behind(true), "of a request: {is_request}");
            assert!(pass.join().expect("it ends"));
        });
        assert_eq!(served.stands(&clone.pointed), Pointing::Rests);
    }
}

/// Break: tell a change whose repository has a push to be built that nothing goes before it.
#[test]
fn a_push_of_its_repository_goes_before_a_change() {
    let clone = Clone::new();
    let (news, _) = clone.desk.hears();
    let news = Arc::new(news);
    let served = clone.served(&news);
    clone.hands_over(&clone.pointed);
    let push = news.wants(&clone.pointed.repo);
    let mut told = vec![served.stands(&clone.pointed)];
    drop(push);
    told.push(served.stands(&clone.pointed));
    let behind = |own| Pointing::Behind(Before { own, others: 0 });
    assert_eq!(told, [behind(true), behind(false)]);
}

/// Break: name the daemon's own builds or the number of the others wrongly.
#[test]
fn what_goes_before_a_build_shows_as_when_it_begins() {
    let told = |own, others| Before { own, others }.to_string();
    assert_eq!(told(false, 0), "next");
    assert_eq!(told(true, 0), "after builds of its own");
    assert_eq!(told(false, 1), "after 1 other build");
    assert_eq!(told(true, 2), "after builds of its own and 2 other builds");
}

/// Break: give an ask that waits for no build the time of one that does, so that a harness ends a command that a silent daemon
/// holds before it says why.
#[test]
fn a_silent_daemon_is_told_of_before_a_harness_ends_the_command() {
    let clone = Clone::new();
    let deadline = |waits| {
        let pointed = clone.pointed.clone();
        PointAsk { pointed, waits }.deadline()
    };
    let both = deadline(false) + deadline(true);
    assert!(both < Duration::from_secs(120), "{both:?}");
}
