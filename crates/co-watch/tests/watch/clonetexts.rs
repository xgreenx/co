//! The texts of a change in a member's clone: handed over, and parsed in the sandbox alone.

use std::{
    fs::{
        self,
        File,
    },
    os::unix::fs::symlink,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_core::{
    Sha,
    System,
    daemon::Serves as _,
};
use co_fixtures::tasks::{
    REPO,
    commit_id,
};
use co_lints::{
    Linted,
    Origin,
    Reader,
};
use co_watch::{
    clonetexts::{
        CloneTexts,
        TextsRead,
        TextsServed,
    },
    guests::{
        Guests,
        READ,
    },
    lints::Linter,
    pointed::Pointed,
};
use jiff::Timestamp;

use crate::lints::{
    Case,
    Held,
    contract,
    large,
};

/// A change that makes a function large in a clone whose texts nothing outside of the sandbox reads.
struct Texts {
    case: Case,
    texts: CloneTexts,
}

impl Texts {
    fn new() -> Texts {
        let mut case = Case::new();
        case.is_closed = true;
        let head = case.push("site/lamp.ts", &large("lamp"));
        Texts {
            texts: CloneTexts(Pointed {
                repo: REPO.parse().expect("a repository"),
                base: case.base.clone(),
                head,
            }),
            case,
        }
    }

    fn members(&self) -> PathBuf {
        self.case.desk.tasks.root().join("members")
    }

    fn served_by(&self, linter: Linter) -> TextsServed {
        TextsServed::of(linter, self.members())
    }

    fn served(&self) -> TextsServed {
        self.served_by(self.case.asks())
    }

    fn hands_over(&self) {
        self.texts
            .hand_over(&self.case.origin(), &self.members(), &System::default())
            .expect("handed over");
    }

    /// The folder of what is handed over.
    fn folder(&self) -> PathBuf {
        self.members().join("texts").join(REPO)
    }

    /// The file that is handed over of the change to `head`.
    fn pack(&self, head: &Sha) -> PathBuf {
        let base = &self.texts.0.base;
        self.folder().join(format!("{base}-{head}.pack"))
    }

    fn said(&self, served: &TextsServed) -> Linted {
        self.hands_over();
        match served.serve(self.texts.clone()).expect("an answer") {
            TextsRead::Said(linted) => linted,
            TextsRead::Unknown => panic!("it was handed over"),
        }
    }
}

/// Breaks: parse the texts outside of the sandbox, or take their author for one of ours; keep what was handed over, or the copy of
/// it; or answer a change that nobody handed over as one without a find.
#[test]
fn the_texts_of_a_clone_are_parsed_in_the_sandbox() {
    let clone = Texts::new();
    let served = clone.served();
    let unknown = served.serve(clone.texts.clone()).expect("an answer");
    assert_eq!(unknown, TextsRead::Unknown);
    let linted = clone.said(&served);
    let found: Vec<&str> = linted.finds.iter().map(|one| one.file.as_str()).collect();
    assert_eq!(found, ["site/lamp.ts"], "{linted:?}");
    assert!(!linted.has_gaps(), "{linted:?}");
    assert_eq!(linted.origin, Origin::NotKnown);
    assert!(!clone.pack(&clone.texts.0.head).exists());
    let state = clone.case.asks().state;
    let copies = fs::read_dir(state.join("texts")).expect("a folder");
    assert_eq!(copies.count(), 0);
    let again = served.serve(clone.texts).expect("an answer");
    assert_eq!(again, TextsRead::Unknown);
}

/// Breaks: ask about a copy in a file that the commit before the change calls generated; or pass over one that the change
/// itself calls so.
#[test]
fn a_copy_in_a_generated_file_of_a_clone_is_asked_of_nobody() {
    let marks = "onchain/here.sol linguist-generated\n";
    let copied = |marked_before: bool| -> Vec<String> {
        let mut clone = Texts::new();
        if marked_before {
            clone.case.write(".gitattributes", marks);
        }
        let there = clone.case.push("onchain/there.sol", &contract("THERE"));
        clone.texts.0.base = there;
        clone.case.write(".gitattributes", marks);
        let here = clone.case.push("onchain/here.sol", &contract("HERE"));
        clone.texts.0.head = here;
        let linted = clone.said(&clone.served());
        assert!(!linted.has_gaps(), "{linted:?}");
        linted.finds.into_iter().map(|one| one.file).collect()
    };
    assert_eq!(copied(true), [""; 0]);
    assert_eq!(copied(false), ["onchain/here.sol"]);
}

/// Break: parse the texts all the same, or say nothing of them, where the system starts no sandbox.
#[test]
fn without_a_sandbox_each_text_of_a_clone_is_told_as_unread() {
    let mut clone = Texts::new();
    clone.case.fences = false;
    let linted = clone.said(&clone.served());
    assert!(linted.finds.is_empty(), "{linted:?}");
    let unread = linted.unread().expect("a line");
    assert!(unread.contains("`site/lamp.ts`"), "{unread}");
    assert!(unread.contains("inside another"), "{unread}");
}

/// Break: hand on a name of the change as it stands, which may carry signs that hide in it.
#[test]
fn the_names_in_a_clone_s_change_are_cut() {
    let mut clone = Texts::new();
    // A copy is told at one place alone, so the second file holds another block.
    let next = large("next").replace("go();", "wait(1);");
    clone.texts.0.head = clone.case.push("site/ne\u{200b}xt.ts", &next);
    let linted = clone.said(&clone.served());
    let mut found: Vec<&str> = linted.finds.iter().map(|one| one.file.as_str()).collect();
    found.sort();
    assert_eq!(found, ["site/lamp.ts", "site/next.ts"], "{linted:?}");
}

/// Breaks: follow a link to a file that the member may not read, or take one that is no pack; or leave it there, so that it is
/// refused again and again.
#[test]
fn a_file_that_is_no_pack_is_refused_once() {
    let clone = Texts::new();
    clone.hands_over();
    let secret = clone.case.desk.tasks.root().join("secret");
    fs::rename(clone.pack(&clone.texts.0.head), &secret).expect("moved");
    let served = clone.served();
    let [link, garbage] = ["1", "2"].map(|head| {
        CloneTexts(Pointed {
            head: commit_id(head),
            ..clone.texts.0.clone()
        })
    });
    symlink(&secret, clone.pack(&link.0.head)).expect("a link");
    fs::write(clone.pack(&garbage.0.head), "no pack").expect("written");
    for refused in [link, garbage] {
        assert!(served.serve(refused.clone()).is_err(), "{refused:?}");
        let again = served.serve(refused.clone()).expect("an answer");
        assert_eq!(again, TextsRead::Unknown, "{refused:?}");
    }
    assert!(secret.exists());
}

/// Breaks: keep what was handed over to a daemon that ended; keep what a killed command packed; or take away what one still packs.
#[test]
fn what_nobody_waits_for_goes() {
    let clone = Texts::new();
    clone.hands_over();
    let [killed, packs] =
        ["laid-Xy12", "laid-Zz34"].map(|name| clone.folder().join(name));
    for laid in [&killed, &packs] {
        fs::create_dir(laid).expect("a folder");
        fs::write(laid.join("tmp_pack_1"), "half").expect("written");
    }
    let old = File::open(&killed).expect("the folder");
    old.set_modified(Timestamp::UNIX_EPOCH.into())
        .expect("its time");
    clone.served();
    assert!(!clone.pack(&clone.texts.0.head).exists());
    assert_eq!([&killed, &packs].map(|laid| laid.exists()), [false, true]);
}

/// Break: hold a thread of the daemon for each command that asks, however many do.
#[test]
fn a_fifth_command_does_not_wait_for_the_texts_of_four() {
    let clone = Texts::new();
    let (began, begins) = mpsc::channel();
    let (go, goes) = mpsc::channel();
    let held = Arc::new(Held {
        began,
        go: Mutex::new(goes),
        most: Duration::from_secs(60),
    });
    let guests = Guests::by(READ, move |_| Ok(Reader(Arc::clone(&held) as _)));
    let served = clone.served_by(Linter {
        guests: Arc::new(guests),
        ..clone.case.asks()
    });
    clone.hands_over();
    let next = CloneTexts(Pointed {
        base: clone.texts.0.head.clone(),
        ..clone.texts.0.clone()
    });
    thread::scope(|all| {
        let first = all.spawn(|| served.serve(clone.texts.clone()));
        begins.recv().expect("it reads");
        let (origin, members) = (clone.case.origin(), clone.members());
        next.hand_over(&origin, &members, &System::default())
            .expect("handed over");
        let ask = || served.serve(next.clone());
        let (answered, answers) = mpsc::channel();
        for _ in 0..4 {
            let answered = answered.clone();
            all.spawn(move || answered.send(ask()).expect("the test waits"));
        }
        let answer = || answers.recv().expect("an answer");
        let refused = answer().expect_err("one too many").to_string();
        assert!(refused.contains("4 asks wait already"), "{refused}");
        drop(go);
        let read = first.join().expect("no panic").expect("an answer");
        assert!(matches!(read, TextsRead::Said(_)), "{read:?}");
        let read = [(); 3].map(|()| answer().expect("an answer"));
        let unknown = read.iter().filter(|read| **read == TextsRead::Unknown);
        assert_eq!(unknown.count(), 2, "one of them took it: {read:?}");
    });
}
