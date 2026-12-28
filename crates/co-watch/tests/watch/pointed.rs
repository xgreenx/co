//! What a command points at in a clone: it is handed over whole, built as other people's code, and answered by itself.

use std::{
    fs,
    os::unix::fs::symlink,
    path::PathBuf,
    slice,
    sync::Arc,
    thread,
};

use co_callers::Shelf;
use co_core::{
    Sha,
    System,
    daemon::Serves as _,
};
use co_fixtures::github::FakeGitHub;
use co_watch::{
    callersindex::{
        IndexNews,
        KeepsNothing,
        Pace,
        Place,
    },
    duty::Duty as _,
    pointed::{
        PointAsk,
        PointServed,
        Pointed,
        Pointing,
    },
};

use crate::callersindex::{
    Desk,
    Open,
};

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

    fn passes(&self) -> bool {
        let mut duty = self.desk.duty(FakeGitHub::new(), &[]);
        duty.pass(&mut KeepsNothing, Desk::at(0)).is_ok()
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
    let at = |first, last| (Place::Pointed { first, last }, Pace::Awaited);
    assert_eq!(
        clone.desk.compiler.places(),
        [at(true, false), at(false, true)]
    );
    for commit in [base, head] {
        assert_eq!(clone.holds(commit), [true, false], "{commit}");
    }
    assert!(!clone.pack(&clone.pointed).exists());
    assert!(!clone.desk.state.path().join("pointed/copy.git").exists());

    // Another change from the same commit.
    let next = Pointed {
        head: Desk::head(&clone.path, 3),
        ..clone.pointed.clone()
    };
    clone.hands_over(&next);
    assert!(clone.passes() && clone.passes());
    assert_eq!(clone.desk.compiler.asked()[2..], [made(&next.head)]);
    assert_eq!(clone.desk.compiler.places()[2..], [at(true, true)]);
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

/// Breaks: have a head built twice that the daemon builds by itself; say that a change was built that was not handed over; or
/// keep whoever waits past the end of the build.
#[test]
fn whoever_points_at_a_change_hears_of_the_end_of_its_build() {
    let clone = Clone::new();
    let (news, heard) = IndexNews::of();
    let news = Arc::new(news);
    let served = |open| {
        Arc::new(PointServed {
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
    ours.pr = "https://github.com/far/away/pull/7"
        .parse()
        .expect("a request");
    let of_request = served(vec![ours]).serve(ask(true));
    assert_eq!(of_request.expect("an answer"), Pointing::Soon);
    let served = served(Vec::new());
    let stands = |waits| served.serve(ask(waits)).expect("an answer");
    assert_eq!(stands(true), Pointing::Rests);
    clone.hands_over(&clone.pointed);
    assert_eq!(stands(false), Pointing::UnderWay);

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
