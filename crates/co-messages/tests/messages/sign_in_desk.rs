//! The sign-in at the owner's page through the daemon's routes, and what the managers hear of it.

use std::{
    fs,
    sync::Arc,
};

use co_core::{
    Clock as _,
    EachWay,
    Refusal,
    Way,
    daemon::{
        Caller,
        Handler,
        Reply,
        Route,
    },
};
use co_fixtures::clock::Hands;
use co_messages::{
    answer::{
        Asking,
        Identify,
    },
    door::{
        BringRoute,
        Brings,
        BroughtBy,
        CloseRoute,
        Company,
        DoorNews,
        EnrollRoute,
        EntryCode,
        Errand,
        Holds,
        Joined,
        Joins,
        JoinsRoute,
        Look,
        LookRoute,
        Made,
        Pass,
        Passkeys,
        ProveRoute,
        ProvenWith,
        Proves,
        ReopenRoute,
        SignInDesk,
        SignIns,
        SignOut,
        SignOutRoute,
        SignedInRoute,
        SignedOut,
        SignsOut,
        StartRoute,
        Stood,
        TakeNewRoute,
        TakeOffRoute,
        Through,
    },
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        room::Room,
    },
};
use co_shown::{
    Line,
    SignIn,
    SiteName,
};
use serde_json::value::to_raw_value;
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
    provider::{
        Page,
        back,
        says,
    },
    signed_in::safari,
};

/// Names the session whose process asks: 1 the manager's, any other the developer's.
struct ByPid;

impl Identify for ByPid {
    fn asking(&self, caller: &Caller) -> Result<Asking, Refusal> {
        Ok(asking(if caller.pid == 1 { BOSS } else { DEV }))
    }
}

struct Desk {
    handlers: Vec<Arc<dyn Handler>>,
    office: Arc<Office>,
    clock: Arc<Hands>,
    room: Arc<Room>,
    folders: [TempDir; 2],
}

impl Desk {
    /// What the managers were told, oldest first.
    fn told(&self) -> Vec<String> {
        self.room.texts(BOSS).expect("the log reads")
    }

    /// One that asks a new browser for two kinds of proofs, over a provider that vouches for one account.
    fn open() -> Desk {
        let folder = tempfile::tempdir().expect("a folder");
        let clock =
            Arc::new(Hands::at("2026-12-18T12:00:00Z".parse().expect("a moment")));
        let office = Arc::new(Office::default());
        let history = History {
            tasks: "9a8b7c".into(),
            log: Vec::new(),
        };
        let mailroom = Mailroom::start(
            &folder.path().join("messages"),
            &history,
            clock.now().into(),
        );
        let room = Arc::new(Room::of(mailroom.expect("a mailroom")));
        let asks = SignIn {
            new: 2,
            known: 1,
            providers: Default::default(),
            internet: None,
        };
        let hosts = EachWay {
            inside: PAGE.parse::<SiteName>().expect("a host"),
            internet: Some(AWAY.parse().expect("a host")),
        };
        let passkeys = hosts
            .try_map(|host| Passkeys::new(host, clock.clone()))
            .expect("random bytes");
        let company = Company {
            staff: office.clone(),
            chats: office.clone(),
            clock: clock.clone(),
        };
        let news = DoorNews {
            room: Arc::clone(&room),
            staff: office.clone(),
            clock: clock.clone(),
        };
        let Page { providers, secrets } = Page::told(&says());
        let page =
            SignIns::open(folder.path().join(SignIns::FILE), asks, passkeys, company);
        let identify: Arc<dyn Identify> = Arc::new(ByPid);
        Desk {
            handlers: SignInDesk::of(Arc::new(page), providers, news).handlers(&identify),
            office,
            clock,
            room,
            folders: [folder, secrets],
        }
    }

    /// The answer of `R` to `ask`, from the process `pid`, as the socket carries both.
    fn asks<R: Route>(&self, pid: i32, ask: &R::Ask) -> Result<R::Answer, String> {
        let handler = self
            .handlers
            .iter()
            .find(|handler| handler.routes().contains(&R::NAME));
        let ask = to_raw_value(ask).expect("an ask");
        let caller = Caller {
            pid,
            pid_version: 1,
        };
        let reply = handler.expect("a handler").handle(&caller, R::NAME, &ask);
        match serde_json::from_str(&serde_json::to_string(&reply).expect("a reply"))
            .expect("the route's answer")
        {
            Reply::Answer(answer) => Ok(answer),
            Reply::Refused(why) => Err(why),
        }
    }

    /// The answer of `R` to a browser that came by `way`.
    fn browser<A, R: Route<Ask = Through<A>>>(
        &self,
        way: Way,
        ask: A,
    ) -> Result<R::Answer, String> {
        self.asks::<R>(2, &Through { way, ask })
    }

    fn brings(&self, pass: Option<Pass>, with: BroughtBy) -> Joined {
        let knock = safari();
        self.browser::<_, BringRoute>(Way::Inside, Brings { knock, pass, with })
            .expect("it is taken")
    }

    fn proves(&self, holds: Holds, with: ProvenWith) -> Stood {
        let knock = safari();
        self.browser::<_, ProveRoute>(Way::Inside, Proves { knock, holds, with })
            .expect("it is on the list")
    }

    fn types(&self, code: &EntryCode) {
        self.office
            .said(BOSS, &code.to_string(), true, self.clock.now());
    }
}

/// Breaks: ask the provider for a proof while nobody opened the page for new ones; log what an account is called; sign a
/// browser in and tell nobody.
#[test]
fn the_owner_joins_two_proofs_signs_in_with_them_and_the_managers_hear_of_both() {
    let desk = Desk::open();
    let early = desk.browser::<_, StartRoute>(Way::Inside, Errand::Join);
    assert!(early.is_err_and(|why| why.contains("ten minutes")));
    assert!(
        desk.asks::<TakeNewRoute>(2, &()).is_err(),
        "a developer is no manager"
    );

    desk.asks::<TakeNewRoute>(1, &()).expect("open");
    let start = desk
        .browser::<_, StartRoute>(Way::Inside, Errand::Join)
        .expect("a start");
    assert_eq!(
        start
            .providers
            .iter()
            .map(|button| button.name.as_str())
            .collect::<Vec<_>>(),
        ["Mail"]
    );
    let first = desk.brings(None, BroughtBy::Account(back(Errand::Join)));
    assert_eq!(
        first.brought[0].called.as_ref().map(Line::as_str),
        Some("ada@mail.example")
    );
    let phone = Phone::making();
    let made = Made {
        passkey: phone.passkey(),
        told: phone.told(&start.challenge),
    };
    let both = desk.brings(Some(first.pass), BroughtBy::Passkey(made));
    desk.types(&both.code);
    let enrolled = desk
        .asks::<EnrollRoute>(1, &both.code)
        .expect("on the list");
    assert_eq!(
        enrolled.added[0].1.as_ref().map(Line::as_str),
        Some("ada@mail.example")
    );
    let joins = desk
        .browser::<_, JoinsRoute>(Way::Inside, both.pass)
        .expect("an answer");
    assert!(matches!(joins, Joins::In { .. }), "{joins:?}");

    let Stood::OneMore { halfway, .. } =
        desk.proves(Holds::default(), ProvenWith::Account(back(Errand::SignIn)))
    else {
        panic!("one kind is not enough");
    };
    let holds = Holds {
        halfway: Some(halfway),
        known: None,
    };
    let start = desk
        .browser::<_, StartRoute>(Way::Inside, Errand::SignIn)
        .expect("a start");
    let stood = desk.proves(
        holds,
        ProvenWith::Passkey(Phone::new().signs(&start.challenge)),
    );
    let Stood::In { passes, .. } = stood else {
        panic!("two kinds are enough: {stood:?}");
    };
    for (pass, name) in [
        (passes.look, Some(label("Safari, iPhone"))),
        (passes.press, None),
    ] {
        let look = Look { pass, uses: true };
        assert_eq!(
            desk.browser::<_, LookRoute>(Way::Inside, look)
                .expect("an answer"),
            name
        );
    }

    let told = desk.told();
    let browser = "a browser that says it is Safari, iPhone at 100.64.0.7";
    for (text, says) in told.iter().zip([
        "me opened the page for new proofs until".to_owned(),
        format!(
            "me put the account at mail (1), a passkey (2) on the owner's list, on the code they typed, for {browser}."
        ),
        format!("{browser} showed the account at mail and no second proof yet."),
        format!("{browser} signed in with the account at mail and a passkey."),
    ]) {
        assert!(text.starts_with(&format!("The owner's page: {says}")), "{text}");
    }
    assert_eq!(told.len(), 4, "{told:?}");
}

/// Break: tell of each browser that stops halfway, and whoever has one of the owner's accounts wakes the managers as often
/// as they like.
#[test]
fn whoever_shows_one_proof_again_and_again_is_told_of_five_times() {
    let desk = Desk::open();
    desk.asks::<TakeNewRoute>(1, &()).expect("open");
    let joined = desk.brings(None, BroughtBy::Account(back(Errand::Join)));
    desk.types(&joined.code);
    desk.asks::<EnrollRoute>(1, &joined.code)
        .expect("on the list");
    let before = desk.told().len();
    for _ in 0..7 {
        desk.proves(Holds::default(), ProvenWith::Account(back(Errand::SignIn)));
    }
    assert_eq!(desk.told().len() - before, 5);
}

/// Break: close the page for whoever asks, signed in or not.
#[test]
fn a_browser_that_is_signed_in_closes_the_page_and_the_managers_hear_the_code() {
    let desk = Desk::open();
    desk.asks::<TakeNewRoute>(1, &()).expect("open");
    let joined = desk.brings(None, BroughtBy::Account(back(Errand::Join)));
    desk.types(&joined.code);
    desk.asks::<EnrollRoute>(1, &joined.code)
        .expect("on the list");
    let Joins::In { passes } = desk
        .browser::<_, JoinsRoute>(Way::Inside, joined.pass)
        .expect("an answer")
    else {
        panic!("its code was typed");
    };
    let closes = |pass: Pass| {
        let ends = SignsOut::Page;
        desk.browser::<_, SignOutRoute>(Way::Inside, SignOut { pass, ends })
            .expect("an answer")
    };
    assert_eq!(closes(passes.press), SignedOut::Nothing);
    assert!(
        desk.asks::<SignedInRoute>(1, &())
            .expect("the list")
            .closed
            .is_none()
    );
    assert_eq!(closes(passes.look), SignedOut::Written);
    let list = desk.asks::<SignedInRoute>(1, &()).expect("the list");
    assert!(list.browsers.is_empty());
    let code = list.closed.expect("it is closed").code.to_string();
    assert!(desk.told().last().is_some_and(|text| text.contains(&code)));
    assert!(
        desk.asks::<SignedInRoute>(2, &()).is_err(),
        "a developer reads no list"
    );
}

/// Breaks, each in turn: let the browser believe that a restart keeps it; or tell the managers nothing of the file.
#[test]
fn a_page_closed_without_its_file_answers_nobody_and_the_managers_hear_of_both() {
    let desk = Desk::open();
    desk.asks::<TakeNewRoute>(1, &()).expect("open");
    let joined = desk.brings(None, BroughtBy::Account(back(Errand::Join)));
    desk.types(&joined.code);
    desk.asks::<EnrollRoute>(1, &joined.code)
        .expect("on the list");
    let joins = desk.browser::<_, JoinsRoute>(Way::Inside, joined.pass);
    let Joins::In { passes } = joins.expect("an answer") else {
        panic!("its code was typed");
    };
    let file = desk.folders[0].path().join(SignIns::FILE);
    fs::remove_file(&file).expect("the file");
    // A folder in the file's place takes no write.
    fs::create_dir(&file).expect("a folder");

    let out = SignOut {
        pass: passes.look,
        ends: SignsOut::Page,
    };
    let did = desk
        .browser::<_, SignOutRoute>(Way::Inside, out)
        .expect("an answer");
    assert_eq!(did, SignedOut::Unwritten);
    let list = desk.asks::<SignedInRoute>(1, &()).expect("the list");
    let code = list.closed.expect("it is closed").code.to_string();
    let told = desk.told();
    let [.., closed, unwritten] = &told[..] else {
        panic!("the managers hear of both: {told:?}");
    };
    assert!(closed.contains(&code), "{closed}");
    assert!(
        unwritten.contains("a restart of the daemon undoes it"),
        "{unwritten}"
    );
    assert!(
        desk.asks::<CloseRoute>(1, &()).is_err(),
        "a manager reads why"
    );
}

/// Breaks: take a proof off for whoever asks; close the page for them; open it again for them, once the owner typed its
/// code into their conversation.
#[test]
fn a_member_who_is_no_manager_changes_nothing_of_who_signs_in() {
    let desk = Desk::open();
    desk.asks::<TakeNewRoute>(1, &()).expect("open");
    let joined = desk.brings(None, BroughtBy::Account(back(Errand::Join)));
    desk.types(&joined.code);
    let enrolled = desk
        .asks::<EnrollRoute>(1, &joined.code)
        .expect("on the list");
    let proof = enrolled.added[0].0.n;

    assert!(desk.asks::<TakeOffRoute>(2, &proof).is_err());
    assert!(desk.asks::<CloseRoute>(2, &()).is_err());
    let list = desk.asks::<SignedInRoute>(1, &()).expect("the list");
    assert_eq!(
        list.proofs.iter().map(|kept| kept.n).collect::<Vec<_>>(),
        [proof]
    );
    assert!(list.closed.is_none());

    let code = desk.asks::<CloseRoute>(1, &()).expect("closed").code;
    desk.office
        .said(DEV, &code.to_string(), true, desk.clock.now());
    assert!(desk.asks::<ReopenRoute>(2, &()).is_err());
    let list = desk.asks::<SignedInRoute>(1, &()).expect("the list");
    assert!(list.closed.is_some());
}
