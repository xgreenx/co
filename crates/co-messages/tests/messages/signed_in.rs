//! Who is signed in at the owner's page, and on which proofs.

use std::{
    collections::BTreeSet,
    fs,
    path::PathBuf,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Clock as _,
    EachWay,
    Refusal,
    Way,
};
use co_fixtures::clock::Hands;
use co_messages::door::{
    Browser,
    Chats,
    Company,
    DoorError,
    EntryCode,
    Errand,
    Holds,
    Joined,
    Joins,
    Knock,
    Let,
    Made,
    NewProof,
    Pass,
    Passkeys,
    ProofKind,
    Proven,
    Purpose,
    SignInError,
    SignIns,
    Stood,
};
use co_session::prompt::Prompted;
use co_shown::{
    SignIn,
    SiteName,
};
use jiff::SignedDuration;
use tempfile::TempDir;

use crate::{
    door::{
        BOSS,
        DEV,
        Office,
        asking,
        label,
    },
    passkey::{
        AWAY,
        PAGE,
        Phone,
    },
    provider::vouched,
};

pub(crate) struct Desk {
    folder: TempDir,
    clock: Arc<Hands>,
    office: Arc<Office>,
    pub(crate) page: Arc<SignIns>,
}

fn kind(provider: &str) -> ProofKind {
    ProofKind::Account(provider.parse().expect("a provider's name"))
}

/// The owner's account, new here.
fn mail() -> NewProof {
    NewProof::Account(vouched("mail", "ada-1", Errand::Join))
}

pub(crate) fn safari() -> Knock {
    Knock {
        device: "100.64.0.7".parse().expect("an address"),
        browser: label("Safari, iPhone"),
    }
}

fn page(
    file: PathBuf,
    clock: &Arc<Hands>,
    office: &Arc<Office>,
    chats: Arc<dyn Chats>,
) -> Arc<SignIns> {
    let hosts = EachWay {
        inside: PAGE.parse::<SiteName>().expect("a host"),
        internet: Some(AWAY.parse().expect("a host")),
    };
    let passkeys = hosts
        .try_map(|host| Passkeys::new(host, clock.clone()))
        .expect("random bytes");
    let asks = SignIn {
        new: 2,
        known: 1,
        providers: Default::default(),
        internet: None,
    };
    let company = Company {
        staff: office.clone(),
        chats,
        clock: clock.clone(),
    };
    Arc::new(SignIns::open(file, asks, passkeys, company))
}

impl Desk {
    fn new() -> Desk {
        let folder = tempfile::tempdir().expect("a folder");
        let clock =
            Arc::new(Hands::at("2026-12-18T12:00:00Z".parse().expect("a moment")));
        let office = Arc::new(Office::default());
        Desk {
            page: page(
                folder.path().join(SignIns::FILE),
                &clock,
                &office,
                office.clone(),
            ),
            folder,
            clock,
            office,
        }
    }

    /// One whose list holds the account `ada-1` at `mail` and the passkey of [`Phone`], and what its browser was given.
    pub(crate) fn with_two() -> (Desk, Let) {
        let desk = Desk::new();
        desk.page.take_new(&asking(BOSS)).expect("open");
        let first = desk.brings(None, mail());
        let both = desk.brings(Some(&first.pass), desk.made());
        desk.types(&both.code);
        desk.page
            .enroll(&asking(BOSS), &both.code)
            .expect("on the list");
        let Joins::In { passes } =
            desk.page.joins(Way::Inside, &both.pass).expect("an answer")
        else {
            panic!("its code was typed");
        };
        (desk, passes)
    }

    fn file(&self) -> PathBuf {
        self.folder.path().join(SignIns::FILE)
    }

    /// The daemon started anew on the same file.
    pub(crate) fn restart(&mut self) {
        self.page = page(self.file(), &self.clock, &self.office, self.office.clone());
    }

    /// Does `during` while the file can't be written: its folder is away.
    pub(crate) fn unwritable<T>(&self, during: impl FnOnce(&SignIns) -> T) -> T {
        let away = self.folder.path().with_extension("away");
        fs::rename(self.folder.path(), &away).expect("the folder goes");
        let did = during(&self.page);
        fs::rename(&away, self.folder.path()).expect("the folder comes back");
        did
    }

    pub(crate) fn wind(&self, by: SignedDuration) {
        self.clock.pass(by);
    }

    /// The owner types `code` to the manager now.
    fn types(&self, code: &EntryCode) {
        self.office
            .said(BOSS, &format!("mine is {code}"), true, self.clock.now());
    }

    fn brings(&self, pass: Option<&Pass>, new: NewProof) -> Joined {
        self.page
            .join(Way::Inside, safari(), pass, new)
            .expect("it is taken")
    }

    /// The passkey of [`Phone`], just made.
    fn made(&self) -> NewProof {
        let phone = Phone::making();
        NewProof::Passkey(Made {
            passkey: phone.passkey(),
            told: phone.told(
                &self
                    .page
                    .challenge(Way::Inside, &Purpose::Join)
                    .expect("a challenge"),
            ),
        })
    }

    fn shows(&self, holds: &Holds, shown: Proven) -> Stood {
        self.page
            .sign_in(Way::Inside, safari(), holds, shown)
            .expect("it is on the list")
    }

    fn mail(&self) -> Proven {
        Proven::Account(vouched("mail", "ada-1", Errand::SignIn))
    }

    fn passkey(&self) -> Proven {
        self.passkey_at(Way::Inside)
    }

    fn passkey_at(&self, way: Way) -> Proven {
        let challenge = self
            .page
            .challenge(way, &Purpose::SignIn)
            .expect("a challenge");
        Proven::Passkey(Phone::at(way).signs(&challenge))
    }

    /// What a new browser is given that says it is `name`, once it showed both proofs.
    pub(crate) fn inside(&self, name: &str) -> Let {
        self.lets(Way::Inside, name)
    }

    /// The same for one that comes by `way`.
    pub(crate) fn lets(&self, way: Way, name: &str) -> Let {
        let knock = Knock {
            browser: label(name),
            ..safari()
        };
        let sign_in =
            |holds: Holds, shown| self.page.sign_in(way, knock.clone(), &holds, shown);
        let first = sign_in(Holds::default(), self.mail()).expect("it is on the list");
        let Stood::OneMore { halfway, .. } = first else {
            panic!("one kind is not enough");
        };
        let holds = Holds {
            halfway: Some(halfway),
            known: None,
        };
        let Stood::In { passes, .. } =
            sign_in(holds, self.passkey_at(way)).expect("it is on the list")
        else {
            panic!("two kinds are enough");
        };
        passes
    }

    fn looks(&self, pass: &Pass, uses: bool) -> bool {
        self.page
            .look(Way::Inside, pass, uses)
            .expect("an answer")
            .is_some()
    }
}

/// A pass that a browser was given.
trait InBrowser {
    /// What the browser holds that was given it before.
    fn held(&self) -> Holds;
}

impl InBrowser for Pass {
    fn held(&self) -> Holds {
        Holds {
            halfway: None,
            known: Some(self.clone()),
        }
    }
}

/// Breaks, each in turn: ask a new browser for one proof, and whoever has the owner's mail is in; count two proofs of
/// one kind twice; or let a pass to look press.
#[test]
fn a_new_browser_shows_two_kinds_and_a_known_one_shows_one() {
    let (mut desk, first) = Desk::with_two();
    assert!(desk.looks(&first.look, true));
    let presser = desk
        .page
        .press(Way::Inside, &first.press)
        .expect("an answer")
        .expect("it is in");
    assert_eq!(presser.name, label("Safari, iPhone"));
    assert!(
        desk.page
            .press(Way::Inside, &first.look)
            .expect("an answer")
            .is_none()
    );
    desk.restart();

    let mut holds = Holds::default();
    for _ in 0..2 {
        let Stood::OneMore { halfway, shown, .. } = desk.shows(&holds, desk.mail())
        else {
            panic!("one kind is not enough");
        };
        assert_eq!(shown, BTreeSet::from([kind("mail")]));
        holds.halfway = Some(halfway);
    }
    let Stood::In { passes, .. } = desk.shows(&holds, desk.passkey()) else {
        panic!("two kinds are enough");
    };
    assert!(desk.looks(&passes.look, true) && desk.looks(&first.look, true));

    let Stood::In { passes: again, .. } = desk.shows(&passes.known.held(), desk.mail())
    else {
        panic!("a known one shows one");
    };
    assert!(desk.looks(&again.look, true));
    assert!(
        !desk.looks(&passes.look, true),
        "a new sign-in ends the one before"
    );
    assert!(matches!(
        desk.shows(&passes.known.held(), desk.mail()),
        Stood::OneMore { .. }
    ));
}

/// Break: say "one more" to a proof that is not the owner's, and strangers push out a browser that waits for its second.
#[test]
fn a_proof_on_no_list_gets_no_further() {
    let (desk, _) = Desk::with_two();
    for (provider, number) in [("mail", "eve-1"), ("chat", "ada-1")] {
        let brought = Proven::Account(vouched(provider, number, Errand::SignIn));
        let refused =
            desk.page
                .sign_in(Way::Inside, safari(), &Holds::default(), brought);
        assert!(matches!(refused, Err(SignInError::Unlisted)), "{refused:?}");
    }
    let Proven::Passkey(mut signed) = desk.passkey() else {
        panic!("a passkey");
    };
    signed.told = Phone::new().told(
        &desk
            .page
            .challenge(Way::Inside, &Purpose::SignIn)
            .expect("a challenge"),
    );
    let refused = desk.page.sign_in(
        Way::Inside,
        safari(),
        &Holds::default(),
        Proven::Passkey(signed),
    );
    assert!(
        matches!(refused, Err(SignInError::Passkey(_))),
        "{refused:?}"
    );
    let told = refused.map_err(|error| error.to_string());
    assert_eq!(
        told.err().as_deref(),
        Some("your passkey wasn't accepted. Try again")
    );
}

/// Breaks, each in turn: let a proof join the code that stands already, and what somebody adds while the owner types is
/// on the list; or take proofs without a manager's opening.
#[test]
fn a_proof_joins_on_the_code_the_owner_typed_for_exactly_it() {
    let desk = Desk::new();
    let early = desk.page.join(Way::Inside, safari(), None, mail());
    assert!(matches!(early, Err(SignInError::NotJoining)), "{early:?}");
    let member = desk.page.take_new(&asking(DEV));
    assert!(
        matches!(member, Err(SignInError::Door(DoorError::NotManager))),
        "{member:?}"
    );

    desk.page.take_new(&asking(BOSS)).expect("open");
    let first = desk.brings(None, mail());
    let both = desk.brings(Some(&first.pass), desk.made());
    let brought: Vec<_> = both
        .brought
        .iter()
        .map(|brought| (&brought.kind, brought.called.is_some()))
        .collect();
    assert_eq!(
        brought,
        [(&kind("mail"), true), (&ProofKind::Passkey, false)]
    );
    desk.types(&first.code);
    let old = desk.page.enroll(&asking(BOSS), &first.code);
    assert!(
        matches!(old, Err(SignInError::Door(DoorError::NoCode(_)))),
        "{old:?}"
    );
    let untyped = desk.page.enroll(&asking(BOSS), &both.code);
    assert!(
        matches!(untyped, Err(SignInError::Door(DoorError::Untyped(_)))),
        "{untyped:?}"
    );
    assert!(matches!(
        desk.page.joins(Way::Inside, &both.pass).expect("an answer"),
        Joins::Waits { .. }
    ));

    desk.types(&both.code);
    let member = desk.page.enroll(&asking(DEV), &both.code);
    assert!(
        matches!(member, Err(SignInError::Door(DoorError::NotManager))),
        "{member:?}"
    );
    let enrolled = desk
        .page
        .enroll(&asking(BOSS), &both.code)
        .expect("on the list");
    assert_eq!(
        enrolled
            .added
            .iter()
            .map(|(listed, _)| listed.n)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    assert!(matches!(
        desk.page.joins(Way::Inside, &both.pass).expect("an answer"),
        Joins::In { .. }
    ));
    assert_eq!(
        desk.page.joins(Way::Inside, &both.pass).expect("an answer"),
        Joins::Gone
    );
    let after = desk.page.join(Way::Inside, safari(), None, mail());
    assert!(matches!(after, Err(SignInError::NotJoining)), "{after:?}");

    desk.page.take_new(&asking(BOSS)).expect("open");
    desk.wind(SignedDuration::from_mins(10));
    let late = desk.page.join(Way::Inside, safari(), None, mail());
    assert!(matches!(late, Err(SignInError::NotJoining)), "{late:?}");
}

/// Break: count the browsers that wait whatever their device, and one device that brings five pushes the owner's own out.
#[test]
fn a_device_that_brings_proofs_again_and_again_pushes_out_no_other() {
    let desk = Desk::new();
    desk.page.take_new(&asking(BOSS)).expect("open");
    let owner = desk.brings(None, mail());
    let elsewhere = Knock {
        device: "100.64.0.9".parse().expect("an address"),
        ..safari()
    };
    for _ in 0..6 {
        desk.page
            .join(Way::Inside, elsewhere.clone(), None, mail())
            .expect("it is taken");
    }
    let waits = desk
        .page
        .joins(Way::Inside, &owner.pass)
        .expect("an answer");
    assert!(matches!(waits, Joins::Waits { .. }), "{waits:?}");
}

/// Break: take a passkey for the one on the list by its number alone, and one that somebody else made with that number
/// brings its browser in.
#[test]
fn a_passkey_whose_number_is_on_the_list_does_not_join() {
    let (desk, _) = Desk::with_two();
    desk.page.take_new(&asking(BOSS)).expect("open");
    let again = desk.page.join(Way::Inside, safari(), None, desk.made());
    assert!(matches!(again, Err(SignInError::Listed(2))), "{again:?}");
}

/// Break: count a page that asks by itself as used, and one left open stays signed in.
#[test]
fn a_sign_in_ends_a_day_after_its_last_use_and_after_seven_days() {
    let (desk, first) = Desk::with_two();
    for _ in 0..6 {
        desk.wind(SignedDuration::from_hours(23));
        assert!(desk.looks(&first.look, true));
    }
    desk.wind(SignedDuration::from_hours(23));
    assert!(desk.looks(&first.look, false));
    desk.wind(SignedDuration::from_hours(1));
    assert!(!desk.looks(&first.look, true), "a day without a use");

    let Stood::In { passes, .. } = desk.shows(&first.known.held(), desk.mail()) else {
        panic!("it is still a known one");
    };
    for _ in 0..7 {
        assert!(desk.looks(&passes.look, true));
        desk.wind(SignedDuration::from_hours(24) - SignedDuration::from_mins(1));
    }
    desk.wind(SignedDuration::from_mins(7));
    assert!(!desk.looks(&passes.look, true), "seven days");
    desk.wind(SignedDuration::from_hours(30 * 24));
    assert!(matches!(
        desk.shows(&passes.known.held(), desk.mail()),
        Stood::OneMore { .. }
    ));
}

/// Break: end the passes alone, and a lost phone with the owner's mail on it comes back with one proof.
#[test]
fn an_ended_browser_and_one_whose_proof_is_off_the_list_are_known_no_more() {
    let (desk, first) = Desk::with_two();
    let browser = desk
        .page
        .look(Way::Inside, &first.look, true)
        .expect("an answer")
        .expect("it is in");
    assert!(desk.page.holds(&browser).expect("an answer"));
    desk.page
        .end(&browser)
        .expect("ended")
        .kept
        .expect("written");
    assert!(!desk.page.holds(&browser).expect("an answer"));
    let Stood::OneMore { halfway, .. } = desk.shows(&first.known.held(), desk.passkey())
    else {
        panic!("it is known no more");
    };
    let holds = Holds {
        halfway: Some(halfway),
        known: None,
    };
    let Stood::In { passes, .. } = desk.shows(&holds, desk.mail()) else {
        panic!("two kinds are enough");
    };
    let off = desk.page.take_off(&asking(BOSS), 1).expect("off");
    assert_eq!(off.what.kind, kind("mail"));
    assert!(!desk.looks(&passes.look, true));
    let gone = desk
        .page
        .sign_in(Way::Inside, safari(), &Holds::default(), desk.mail());
    assert!(matches!(gone, Err(SignInError::Unlisted)), "{gone:?}");
    let list = desk.page.list(&asking(BOSS)).expect("the list");
    assert_eq!(
        list.proofs
            .iter()
            .map(|listed| listed.n)
            .collect::<Vec<_>>(),
        [2]
    );
    assert!(list.browsers.is_empty());
}

/// Breaks, each in turn: keep the closing in memory alone, and a restart opens the page; open it on a code typed before
/// the closing; or keep the first code at a second closing.
#[test]
fn a_closed_page_stays_closed_until_the_owner_types_its_code() {
    let (mut desk, first) = Desk::with_two();
    let earlier = desk.page.close().expect("closed").what;
    let closed = desk.page.close().expect("closed").what;
    assert_ne!(closed.code, earlier.code);
    assert!(!desk.looks(&first.look, true));
    desk.restart();
    assert_eq!(
        desk.page.closed().expect("an answer").as_ref(),
        Some(&closed)
    );
    desk.types(&earlier.code);
    let untyped = desk.page.reopen(&asking(BOSS));
    assert!(
        matches!(untyped, Err(SignInError::Door(DoorError::Untyped(_)))),
        "{untyped:?}"
    );
    desk.types(&closed.code);
    desk.page.reopen(&asking(BOSS)).expect("open");
    assert_eq!(desk.page.closed().expect("an answer"), None);
    let again = desk.page.reopen(&asking(BOSS));
    assert!(matches!(again, Err(SignInError::NotClosed)), "{again:?}");
}

/// Chats in which a manager closes the page while a code is looked up.
struct ClosesMeanwhile {
    office: Arc<Office>,
    page: Mutex<Option<Arc<SignIns>>>,
}

impl Chats for ClosesMeanwhile {
    fn typed(&self, member: &str) -> Result<Vec<Prompted>, Refusal> {
        if let Some(page) = self.page.lock().expect("the page").take() {
            page.close().expect("closed").kept.expect("written");
        }
        self.office.typed(member)
    }
}

/// Break: compare no closing before the page opens.
#[test]
fn a_page_closed_again_while_its_code_is_looked_up_stays_closed() {
    let (mut desk, _) = Desk::with_two();
    let first = desk.page.close().expect("closed").what;
    desk.types(&first.code);
    let chats = Arc::new(ClosesMeanwhile {
        office: desk.office.clone(),
        page: Mutex::default(),
    });
    desk.page = page(desk.file(), &desk.clock, &desk.office, chats.clone());
    *chats.page.lock().expect("the page") = Some(desk.page.clone());

    let opened = desk.page.reopen(&asking(BOSS));
    assert!(
        matches!(opened, Err(SignInError::ClosedAgain)),
        "{opened:?}"
    );
    let last = desk
        .page
        .closed()
        .expect("an answer")
        .expect("it is closed");
    assert_ne!(last.code, first.code);
}

/// Breaks, each in turn: write what ends before it holds; or never try again what was not written.
#[test]
fn what_ends_holds_at_once_and_is_written_once_the_file_can_be() {
    type End = fn(&SignIns, &Browser) -> Result<(), SignInError>;
    let ends: [End; 4] = [
        |page, browser| page.end(browser).expect("ended").kept,
        |page, _| page.end_all().expect("ended").kept,
        |page, _| page.take_off(&asking(BOSS), 1).expect("off").kept,
        |page, _| page.close().expect("closed").kept,
    ];
    for (at, end) in ends.into_iter().enumerate() {
        let (mut desk, passes) = Desk::with_two();
        let look = |desk: &Desk| {
            desk.page
                .look(Way::Inside, &passes.look, false)
                .expect("an answer")
        };
        let browser = look(&desk).expect("it is in");
        let (kept, seen) =
            desk.unwritable(|page| (end(page, &browser), page.holds(&browser)));
        assert!(
            matches!(kept, Err(SignInError::NotKept(_))),
            "{at}: {kept:?}"
        );
        assert!(!seen.expect("an answer"), "{at}: it holds without the file");

        assert_eq!(look(&desk), None, "{at}");
        let before = desk.page.list(&asking(BOSS)).expect("the list");
        desk.page.tend();
        desk.restart();
        assert_eq!(
            desk.page.list(&asking(BOSS)).expect("the list"),
            before,
            "{at}: after a restart"
        );
    }
}

/// Break: answer a look or a press with the error of the note.
#[test]
fn a_browser_looks_and_presses_though_its_last_use_can_not_be_written() {
    let (desk, passes) = Desk::with_two();
    for _ in 0..3 {
        desk.wind(SignedDuration::from_hours(23));
        let (looks, presses) = desk.unwritable(|page| {
            let looks = page.look(Way::Inside, &passes.look, true);
            (looks, page.press(Way::Inside, &passes.press))
        });
        assert!(looks.expect("an answer").is_some());
        assert!(presses.expect("an answer").is_some());
    }
}

/// Break: read a broken file as an empty one, and a page the owner closed is open.
#[test]
fn a_broken_file_signs_nobody_in_and_no_pass_stands_in_a_whole_one() {
    let (mut desk, passes) = Desk::with_two();
    let kept = fs::read_to_string(desk.file()).expect("the file");
    for pass in [passes.look.clone(), passes.press, passes.known] {
        assert!(!kept.contains(&String::from(pass)));
    }
    for text in ["{", &kept.replace("\"v\":1", "\"v\":2")] {
        fs::write(desk.file(), text).expect("the file");
        desk.restart();
        assert!(desk.page.look(Way::Inside, &passes.look, true).is_err());
        assert!(desk.page.closed().is_err());
        assert!(desk.page.close().is_err());
        assert_eq!(fs::read_to_string(desk.file()).expect("the file"), text);
    }
}

/// Break: forget the browser whose code was typed and that has not asked since, and it comes in after its proof is off the
/// list, or after everything ended.
#[test]
fn a_browser_whose_code_was_typed_comes_in_no_more_once_its_proof_is_off_or_all_ended() {
    let ends: [fn(&SignIns); 3] = [
        |page| {
            page.take_off(&asking(BOSS), 1)
                .expect("off")
                .kept
                .expect("written")
        },
        |page| page.end_all().expect("ended").kept.expect("written"),
        |page| page.close().expect("closed").kept.expect("written"),
    ];
    for end in ends {
        let desk = Desk::new();
        desk.page.take_new(&asking(BOSS)).expect("open");
        let brought = desk.brings(None, mail());
        desk.types(&brought.code);
        desk.page
            .enroll(&asking(BOSS), &brought.code)
            .expect("on the list");
        end(&desk.page);
        assert_eq!(
            desk.page
                .joins(Way::Inside, &brought.pass)
                .expect("an answer"),
            Joins::Gone
        );
    }
}

/// Breaks, each in turn: take a pass at the door that did not give it out, and one that leaks from the owner's own network
/// opens the page to the whole internet; or count a known browser or a first proof of one door at the other.
#[test]
fn what_a_browser_got_at_one_door_is_worth_nothing_at_the_other() {
    let (desk, home) = Desk::with_two();
    let sign_in = |way: Way, holds: &Holds, shown: Proven| {
        desk.page
            .sign_in(way, safari(), holds, shown)
            .expect("listed")
    };
    let known = home.known.held();
    let Stood::OneMore { halfway, .. } = sign_in(Way::Internet, &known, desk.mail())
    else {
        panic!("it is known at the other door alone");
    };
    let holds = Holds {
        halfway: Some(halfway),
        known: None,
    };
    let Stood::OneMore { .. } = sign_in(Way::Inside, &holds, desk.passkey()) else {
        panic!("its first proof was shown at the other door");
    };
    let Stood::In { passes: away, .. } =
        sign_in(Way::Internet, &holds, desk.passkey_at(Way::Internet))
    else {
        panic!("two kinds are enough");
    };
    let there =
        desk.page
            .sign_in(Way::Internet, safari(), &Holds::default(), desk.passkey());
    assert!(matches!(there, Err(SignInError::Passkey(_))), "{there:?}");
    for (own, other, passes) in [
        (Way::Inside, Way::Internet, home),
        (Way::Internet, Way::Inside, away),
    ] {
        for (way, counts) in [(own, true), (other, false)] {
            let look = desk.page.look(way, &passes.look, true).expect("an answer");
            let press = desk.page.press(way, &passes.press).expect("an answer");
            assert_eq!(
                (look.is_some(), press.is_some()),
                (counts, counts),
                "{own:?} at {way:?}"
            );
        }
    }
    let list = desk.page.list(&asking(BOSS)).expect("the list");
    let ways: Vec<Way> = list.browsers.iter().map(|here| here.way).collect();
    assert_eq!(ways, [Way::Inside, Way::Internet]);
}

/// Breaks, each in turn: look at the closing as a sign-in begins alone, and one that was on its way comes in after it; let
/// the page close to the owner's own network too, and nobody can sign in to see why; or take a file that does not read for an
/// open page.
#[test]
fn a_closed_page_answers_the_owner_s_own_network_alone() {
    let (mut desk, _) = Desk::with_two();
    let shut = |desk: &Desk| {
        let page = &desk.page;
        let pass = "a".repeat(64).try_into().expect("a pass");
        let refused = [
            page.answers(Way::Internet).err(),
            page.look(Way::Internet, &pass, true).err(),
            page.press(Way::Internet, &pass).err(),
            page.sign_in(Way::Internet, safari(), &Holds::default(), desk.mail())
                .err(),
        ];
        refused.map(|error| error.expect("no answer").to_string())
    };
    desk.page.answers(Way::Internet).expect("it is open");
    desk.page.close().expect("closed").kept.expect("written");
    assert_eq!(
        shut(&desk),
        [(); 4].map(|()| SignInError::Closed.to_string())
    );
    desk.page.answers(Way::Inside).expect("it answers there");
    assert!(matches!(
        desk.shows(&Holds::default(), desk.mail()),
        Stood::OneMore { .. }
    ));

    fs::write(desk.file(), "{").expect("the file");
    desk.restart();
    assert_eq!(shut(&desk).len(), 4);
}

/// Break: take new proofs from the internet, and a stranger puts a code before the owner to type.
#[test]
fn new_proofs_come_from_the_owner_s_own_network_alone() {
    let desk = Desk::new();
    desk.page.take_new(&asking(BOSS)).expect("open");
    let brought = desk.brings(None, mail());
    let refused = [
        desk.page.takes_new(Way::Internet).err(),
        desk.page.challenge(Way::Internet, &Purpose::Join).err(),
        desk.page.join(Way::Internet, safari(), None, mail()).err(),
        desk.page.joins(Way::Internet, &brought.pass).err(),
    ];
    for error in refused {
        assert!(matches!(error, Some(SignInError::NotJoining)), "{error:?}");
    }
}

/// Each sign-in of a known browser adds its proof to those before.
#[test]
fn a_sign_in_keeps_its_earlier_proofs() {
    let (desk, first) = Desk::with_two();
    let Stood::In { passes, .. } = desk.shows(&first.known.held(), desk.mail()) else {
        panic!("a known one shows one");
    };
    let list = desk.page.list(&asking(BOSS)).expect("the list");
    let [browser] = &list.browsers[..] else {
        panic!("one browser: {:?}", list.browsers);
    };
    assert_eq!(browser.showed, [kind("mail"), ProofKind::Passkey].into());
    desk.page
        .take_off(&asking(BOSS), 2)
        .expect("off")
        .kept
        .expect("written");
    assert!(!desk.looks(&passes.look, true));
    assert!(
        desk.page
            .press(Way::Inside, &passes.press)
            .expect("an answer")
            .is_none()
    );
    assert!(matches!(
        desk.shows(&passes.known.held(), desk.mail()),
        Stood::OneMore { .. }
    ));
}
