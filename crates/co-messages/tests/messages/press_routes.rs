//! A press as the daemon takes it: whose pass starts something, and what a browser leaves behind whose sign-in ended.

use std::{
    collections::BTreeSet,
    fs,
    sync::Arc,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    At,
    Refusal,
    TaskId,
    Way,
    company::OWNER_WORD,
    daemon::Serves as _,
};
use co_docker::{
    OwnersMachine,
    Stands,
    Wish,
};
use co_fixtures::tasks::AT;
use co_github::Seen;
use co_ledger::decisions::RowName;
use co_messages::{
    button::{
        Mark,
        Press,
        Sent,
        Stand,
        list::ListStand,
    },
    door::{
        Encoded,
        Let,
        Pass,
        Signed,
        Through,
    },
    messages::{
        mailroom::Mailroom,
        record::{
            ByItself,
            MergeLine,
            PrHold,
            Record,
            Sent as Message,
            Wake,
        },
    },
    msg::{
        buttons::KeptButtons,
        press::{
            routes::{
                Became,
                Challenges,
                FromBrowser,
                KeepsSeen,
                Measured,
                OwnersDisk,
                Presses,
                Unanswered,
            },
            words_alone::WordsAlone,
        },
    },
    queue::SelfMergeSwitch,
    word::{
        Asked,
        FileRoom,
        FileRooms,
        Form,
        Word,
        Worded,
    },
};
use co_store::{
    roster::{
        FOLDER as STAFF,
        Roster,
    },
    store::CURRENT,
};
use jiff::SignedDuration;

use crate::{
    messages::sent as message,
    passkey::Phone,
    press::{
        BOSS,
        done,
        hold,
    },
    press_list::{
        Page,
        pages,
        runs,
    },
    signed_in::Desk,
    traffic::{
        HIDDEN,
        Screened,
    },
    word::Press as _,
    word_mail::{
        Post,
        line,
        pause,
    },
};

/// How long a list has to end.
const PATIENCE: Duration = Duration::from_secs(10);

/// The owner's list, and the door before it.
struct Office {
    page: Page,
    desk: Desk,
    post: Post,
    screened: Arc<Screened>,
}

/// A disk that frees for one mark alone.
pub(crate) struct Disk;

impl Disk {
    fn mark() -> Mark {
        Mark::of(&"read").expect("a mark")
    }
}

impl OwnersDisk for Disk {
    fn free(&self, marks: &[Mark]) -> Result<At, Refusal> {
        match marks == [Disk::mark()] {
            true => Ok(AT.parse().expect("a moment")),
            false => Err(Refusal::new("an older look")),
        }
    }

    fn measure(&self) -> Result<(), Refusal> {
        Ok(())
    }
}

/// Marks of one task, as far as the first moment alone.
pub(crate) struct Marked;

impl KeepsSeen for Marked {
    fn seen(
        &self,
        task: &TaskId,
        row: Option<&RowName>,
        place: &str,
    ) -> Result<(), Refusal> {
        match (
            task.as_str(),
            row.map(ToString::to_string).as_deref(),
            place,
        ) {
            ("T-0001", None, "first") | ("T-0001", Some("Oven"), "second") => Ok(()),
            _ => Err(Refusal::new("no such place")),
        }
    }
}

/// A machine that can be held, and not let go.
struct Docker;

impl OwnersMachine for Docker {
    fn stands(&self) -> Stands {
        unreachable!("no press asks how it stands")
    }

    fn wish(&self, wish: Wish) -> Result<(), Refusal> {
        match wish {
            Wish::Hold => Ok(()),
            Wish::Done => Err(Refusal::new("the keeper has ended")),
        }
    }
}

impl Office {
    fn new() -> Office {
        Office {
            page: Page::new(),
            desk: Desk::with_two().0,
            post: Post::new(),
            screened: Arc::new(Screened::sample()),
        }
    }

    fn presses(&self) -> Presses {
        Presses {
            door: Some(Arc::clone(&self.desk.page)),
            pressing: self.page.pressing.clone(),
            buttons: Arc::new(KeptButtons::of(self.page.pressing.clone())),
            words: Arc::clone(&self.post.mail),
            seen: Arc::new(Marked),
            judges: self.screened.judges(),
            disk: Arc::new(Disk),
            docker: Some(Arc::new(Docker)),
        }
    }

    /// What the daemon answers a browser that holds `pass` and sends `sent`.
    fn takes(&self, pass: &Pass, sent: Sent) -> Option<Became> {
        self.takes_from(Way::Inside, pass, sent, None)
    }

    /// The same for one that comes by `way`, with what the owner's passkey signed.
    fn takes_from(
        &self,
        way: Way,
        pass: &Pass,
        sent: Sent,
        signed: Option<Signed>,
    ) -> Option<Became> {
        let pass = pass.clone();
        let ask = FromBrowser { pass, sent, signed };
        self.presses()
            .serve(Through { way, ask })
            .expect("an answer")
    }

    /// What the daemon asks the passkey of a browser to sign for `sent`.
    fn asks(&self, way: Way, pass: &Pass, sent: &Sent) -> Option<Encoded> {
        let ask = FromBrowser {
            pass: pass.clone(),
            sent: sent.clone(),
            signed: None,
        };
        Challenges(Arc::clone(&self.desk.page))
            .serve(Through { way, ask })
            .expect("an answer")
    }

    /// What the owner's passkey signs for `sent`, for a browser on the internet.
    fn signs(&self, pass: &Pass, sent: &Sent) -> Signed {
        Phone::at(Way::Internet)
            .signs(&self.asks(Way::Internet, pass, sent).expect("a challenge"))
    }

    /// What `sent` is refused for, from a browser on the internet.
    fn refuses(&self, pass: &Pass, sent: Sent, signed: Option<Signed>) -> String {
        match self.takes_from(Way::Internet, pass, sent, signed) {
            Some(Became::Word(Worded::Refused(why))) => why,
            other => panic!("it is taken: {other:?}"),
        }
    }

    /// The browser that presses with `pass` presses the items 1 and 2 together.
    fn presses_two(&self, pass: &Pass) {
        let became = self.takes(pass, Sent::PressList(self.page.press(&[1, 2])));
        assert!(
            matches!(&became, Some(Became::List(list)) if list.items.len() == 2),
            "{became:?}"
        );
        assert_eq!(self.page.world.await_started(1), pages(&[1]));
    }
}

/// Break: take the pass that the browser looks with, and whoever reads its cookie presses for the owner.
#[test]
fn only_the_pass_for_presses_starts_an_act() {
    let office = Office::new();
    let Let { look, press, known } = office.desk.inside("Safari");
    let made_up = "a".repeat(64).try_into().expect("a pass");
    for pass in [look, known, made_up] {
        assert_eq!(office.takes(&pass, Sent::Press(office.page.alone(1))), None);
        let list = Sent::PressList(office.page.press(&[1, 2]));
        assert_eq!(office.takes(&pass, list), None);
    }
    assert!(matches!(office.page.stand(1), Stand::Ready(_)));
    assert_eq!(office.page.started(), pages(&[]));

    let became = office.takes(&press, Sent::Press(office.page.alone(1)));
    assert!(
        matches!(became, Some(Became::One(Stand::Pressed { .. }))),
        "{became:?}"
    );
    assert_eq!(office.page.world.await_started(1), pages(&[1]));
}

/// Breaks, each in turn: take a click over the internet for an act that needs the passkey; or take what the passkey signed
/// for another button, or for a sign-in at the other address.
#[test]
fn over_the_internet_an_act_that_needs_the_passkey_takes_its_word_for_exactly_it() {
    let office = Office::new();
    let press = office.desk.lets(Way::Internet, "Safari").press;
    let one = |item| Sent::Press(office.page.alone(item));
    let unsigned = "your passkey didn't confirm this press. Press again";
    assert_eq!(
        office.refuses(&press, one(1), None),
        "item 1 needs your passkey"
    );
    let other = office.signs(&press, &one(2));
    assert_eq!(office.refuses(&press, one(1), Some(other)), unsigned);
    let elsewhere = Phone::at(Way::Inside).signs(
        &office
            .asks(Way::Internet, &press, &one(1))
            .expect("a challenge"),
    );
    assert_eq!(office.refuses(&press, one(1), Some(elsewhere)), unsigned);
    assert_eq!(office.page.started(), pages(&[]));

    let sent = one(1);
    let signed = office.signs(&press, &sent);
    let became =
        office.takes_from(Way::Internet, &press, sent.clone(), Some(signed.clone()));
    assert!(
        matches!(became, Some(Became::One(Stand::Pressed { .. }))),
        "{became:?}"
    );
    assert_eq!(office.page.world.await_started(1), pages(&[1]));
    assert_eq!(office.refuses(&press, sent, Some(signed)), unsigned);
}

/// Breaks, each in turn: ask for the passkey at home, or for an act that the settings leave to a click.
#[test]
fn at_home_and_for_a_plain_act_a_click_is_enough() {
    let office = Office::new();
    office.page.is_a_click(2);
    let home = office.desk.inside("Safari").press;
    let away = office.desk.lets(Way::Internet, "Safari").press;
    for (way, pass, item) in [(Way::Inside, home, 1), (Way::Internet, away, 2)] {
        let sent = Sent::Press(office.page.alone(item));
        assert_eq!(
            office.asks(way, &pass, &sent).is_some(),
            way == Way::Internet
        );
        let became = office.takes_from(way, &pass, sent, None);
        assert!(
            matches!(became, Some(Became::One(Stand::Pressed { .. }))),
            "{became:?}"
        );
    }
    let started = office.page.world.await_started(2);
    assert_eq!(
        BTreeSet::from_iter(started),
        BTreeSet::from_iter(pages(&[1, 2]))
    );
}

/// Breaks, each in turn: ask for the passkey once more at each item of a list; or let the click on a list carry an item
/// that needs it.
#[test]
fn a_list_takes_the_passkey_once_and_a_click_on_one_stops_where_it_is_needed() {
    let runs_to = |office: &Office, end: fn(&ListStand) -> bool| {
        let there = |mailroom: &Mailroom| {
            mailroom
                .lists()
                .all(|kept| end(&kept.list.stand))
                .then_some(())
        };
        let deadline = Instant::now() + PATIENCE;
        office
            .page
            .pressing
            .room
            .wait(deadline, there)
            .expect("the list gets there");
    };
    let office = Office::new();
    let press = office.desk.lets(Way::Internet, "Safari").press;
    let list = Sent::PressList(office.page.press(&[1, 2, 3]));
    let signed = office.signs(&press, &list);
    let became = office.takes_from(Way::Internet, &press, list, Some(signed));
    assert!(matches!(became, Some(Became::List(_))), "{became:?}");
    runs_to(&office, |stand| matches!(stand, ListStand::Ended { .. }));
    assert_eq!(office.page.started(), pages(&[1, 2, 3]));

    let office = Office::new();
    office.page.is_a_click(1);
    let press = office.desk.lets(Way::Internet, "Safari").press;
    let list = Sent::PressList(office.page.press(&[1, 2]));
    office.takes_from(Way::Internet, &press, list, None);
    runs_to(&office, |stand| {
        matches!(stand, ListStand::Stopped { item: 2, .. })
    });
    assert_eq!(office.page.started(), pages(&[1]));
    let go_on = Sent::GoOn {
        list: office.page.list().list,
        press: office.page.alone(2),
    };
    assert_eq!(
        office.refuses(&press, go_on.clone(), None),
        "item 2 needs your passkey"
    );
    let signed = office.signs(&press, &go_on);
    office.takes_from(Way::Internet, &press, go_on, Some(signed));
    assert_eq!(office.page.world.await_started(2), pages(&[1, 2]));
}

/// Breaks, each in turn: go on without a look at the sign-in, and a list outlives its browser; tell browsers apart by
/// their names alone, and one that signs in later under the same name keeps the list going; or skip an act whose start
/// still runs, and the news of its end is lost.
#[test]
fn a_daemon_that_starts_runs_the_list_of_a_browser_that_is_still_in() {
    for out in [false, true] {
        let office = Office::new();
        let press = office.desk.inside("Safari").press;
        office.page.starts(1, runs(false));
        office.presses_two(&press);
        if out {
            let door = &office.desk.page;
            let browser = door
                .press(Way::Inside, &press)
                .expect("an answer")
                .expect("it is in");
            door.end(&browser).expect("ended").kept.expect("written");
            office.desk.wind(SignedDuration::from_mins(1));
            office.desk.inside("Safari");
        }
        office.page.reads(1, done());
        office.presses().tend();
        let deadline = Instant::now() + PATIENCE;
        let ends = |mailroom: &Mailroom| {
            mailroom
                .lists()
                .all(|kept| kept.list.is_ended())
                .then_some(())
        };
        office
            .page
            .pressing
            .room
            .wait(deadline, ends)
            .expect("the list ends");
        let started: &[u32] = if out { &[1] } else { &[1, 2] };
        assert_eq!(office.page.started(), pages(started), "out: {out}");
    }
}

/// Break: leave the sign-ins out of the daemon's regular round, and a restart opens a page that nobody asked anything
/// since it closed.
#[test]
fn the_daemons_round_writes_a_closing_that_found_no_file() {
    let mut office = Office::new();
    let closed = office
        .desk
        .unwritable(|page| page.close().expect("closed").kept);
    closed.expect_err("its folder is away");
    office.presses().tend();
    office.desk.restart();
    assert!(office.desk.page.closed().expect("an answer").is_some());
}

/// Break: look at the sign-in as a list starts alone, and what was pressed together runs to its end on a page that the
/// owner closed after the first of it.
#[test]
fn a_list_goes_no_further_once_the_page_is_closed() {
    let office = Office::new();
    let press = office.desk.inside("Safari").press;
    let door = Arc::clone(&office.desk.page);
    office.page.world.during(move || {
        door.close().expect("closed").kept.expect("written");
    });
    office.takes(&press, Sent::PressList(office.page.press(&[1, 2, 3])));
    let ends = |mailroom: &Mailroom| {
        mailroom
            .lists()
            .all(|kept| kept.list.is_ended())
            .then_some(())
    };
    let deadline = Instant::now() + PATIENCE;
    office
        .page
        .pressing
        .room
        .wait(deadline, ends)
        .expect("the list ends");
    assert_eq!(office.page.started(), pages(&[1]));
}

/// Break: answer the daemon's refusal in place of the reason, and the owner reads that nothing answered.
#[test]
fn a_press_that_is_not_taken_says_why() {
    let office = Office::new();
    let press = office.desk.inside("Safari").press;
    let mut old = office.page.alone(1);
    old.mark = office.page.alone(2).mark;
    let became = office
        .takes(&press, Sent::Press(old))
        .expect("the pass is good");
    let wire = serde_json::to_string(&became).expect("its JSON");
    assert_eq!(
        wire,
        r#"{"refused":"item 1 has changed since you opened it. Close it and open it again"}"#
    );
    assert_eq!(
        serde_json::from_str::<Became>(&wire).expect("it reads"),
        became
    );
    assert_eq!(office.page.started(), pages(&[]));
}

/// Breaks, each in turn: answer a refused press, or a list, with the texts as they stand in the log.
#[test]
fn a_press_is_answered_without_what_the_page_never_shows() {
    let office = Office::new();
    let pass = office.desk.inside("Safari").press;
    let Record::PrHeld(held) = hold(&pages(&[4])[0]) else {
        panic!("a hold")
    };
    let reason = format!("It waits for {HIDDEN}.");
    let alone = office.page.alone(4);
    let room = &office.page.pressing.room;
    room.add(vec![Record::PrHeld(PrHold { reason, ..held })])
        .expect("the hold");
    let became = office.takes(&pass, Sent::Press(alone));
    let Some(Became::Word(Worded::Refused(why))) = became else {
        panic!("a member holds it: {became:?}")
    };
    assert_eq!(
        why,
        "The reason is hidden on this page. The manager can see it."
    );

    let why = format!("{HIDDEN} is in the way.");
    office.page.starts(1, Seen::NotDone { why });
    office.presses_two(&pass);
    let stops = |mailroom: &Mailroom| {
        let mut lists = mailroom.lists();
        lists
            .find(|kept| matches!(kept.list.stand, ListStand::Stopped { .. }))
            .map(|_| ())
    };
    room.wait(Instant::now() + PATIENCE, stops)
        .expect("the list stops");
    let sent = Sent::Skip {
        list: office.page.list().list,
        item: 1,
    };
    let answer = office.presses().serve(Through {
        way: Way::Inside,
        ask: FromBrowser {
            pass,
            sent,
            signed: None,
        },
    });
    assert!(matches!(answer, Err(Unanswered::Unshown)), "{answer:?}");
    assert_eq!(office.page.world.await_started(2), pages(&[1, 2]));
}

/// Breaks, each in turn: answer with a word's sentence as it is, and the number of an earlier word reads out what it
/// named; or refuse a word where the judge does not read, and the owner can't stop the work.
#[test]
fn a_word_is_taken_and_its_sentence_shown_only_where_the_page_may() {
    let office = Office::new();
    let pass = office.desk.inside("Safari").press;
    let words = &office.post.mail.words;
    let task = HIDDEN.parse().expect("a task");
    let said = words
        .press("Safari", 1, Word::Free { task, on: true })
        .expect("a word");
    let undo = Word::Undo { word: said.id };
    let Some(Became::Word(Worded::Ask(asked))) = office.takes(
        &pass,
        Sent::Ask {
            word: undo,
            files: Vec::new(),
        },
    ) else {
        panic!("no sentence")
    };
    assert_eq!(
        asked.sentence,
        "The sentence is hidden on this page. The manager can see it."
    );

    let typed = line("me", &format!("what of {HIDDEN}?"));
    office.screened.now(None);
    for (number, word) in [(2, typed), (3, line("me", "is the oven off?"))] {
        let asked = words.ask(word.clone(), &[]).expect("a sentence");
        let became = office.takes(&pass, asked.form(number, word));
        let Some(Became::Word(Worded::Said { id, sentence, .. })) = became else {
            panic!("not said: {became:?}")
        };
        assert_eq!(
            sentence,
            "The sentence is hidden on this page. The manager can see it."
        );
        assert_eq!(words.get(id).expect("the word").sentence, asked.sentence);
    }
}

/// What the page sends on an item.
trait Answered {
    /// `word` with the form `n` and the mark of its sentence, as the page sends it once the sentence was read.
    fn form(&self, n: u8, word: Word) -> Sent;
}

impl Answered for Asked {
    fn form(&self, n: u8, word: Word) -> Sent {
        Sent::Word(Form {
            form: format!("{n:032x}").parse().expect("a form's number"),
            word,
            files: Vec::new(),
            mark: self.mark.clone(),
        })
    }
}

/// Breaks: take a word from the pass that looks, or answer it before its message is out.
#[test]
fn a_word_goes_out_from_the_pass_for_presses_alone() {
    let office = Office::new();
    let Let { look, press, .. } = office.desk.inside("Safari");
    let word = line("me", "is the oven off?");
    let ask = Sent::Ask {
        word: word.clone(),
        files: Vec::new(),
    };
    assert_eq!(office.takes(&look, ask.clone()), None);
    let Some(Became::Word(Worded::Ask(asked))) = office.takes(&press, ask) else {
        panic!("no sentence")
    };
    assert_eq!(asked.sentence, "To me: is the oven off?");
    assert_eq!(office.takes(&look, asked.form(1, word.clone())), None);
    assert_eq!(office.post.mail.words.all().expect("the words"), []);

    let said = office.takes(&press, asked.form(1, word.clone()));
    let Some(Became::Word(Worded::Said { id, undoable, .. })) = &said else {
        panic!("not said: {said:?}")
    };
    assert!(!undoable);
    assert_eq!(office.post.messages(*id).len(), 2);
    let kept = office.post.mail.words.all().expect("the words");
    assert_eq!(
        kept.iter()
            .map(|said| said.browser.as_str())
            .collect::<Vec<_>>(),
        ["Safari"]
    );
    // The network dropped the answer, and the page sends the same form again.
    assert_eq!(office.takes(&press, asked.form(1, word)), said);
    assert_eq!(office.post.messages(*id).len(), 2);
}

/// Breaks: hand a press over a copy on to what starts acts, or take a word there from the pass that looks.
#[test]
fn a_copy_takes_the_owner_s_words_and_starts_nothing() {
    let office = Office::new();
    let Let { look, press, .. } = office.desk.inside("Safari");
    let copy = WordsAlone {
        door: Arc::clone(&office.desk.page),
        words: Arc::clone(&office.post.mail),
        seen: Arc::new(Marked),
        judges: office.screened.judges(),
    };
    let takes = |pass: &Pass, sent| {
        let pass = pass.clone();
        let ask = FromBrowser {
            pass,
            sent,
            signed: None,
        };
        copy.serve(Through {
            way: Way::Inside,
            ask,
        })
        .expect("an answer")
    };

    let word = line("me", "is the oven off?");
    let ask = Sent::Ask {
        word: word.clone(),
        files: Vec::new(),
    };
    assert_eq!(takes(&look, ask.clone()), None);
    let Some(Became::Word(Worded::Ask(asked))) = takes(&press, ask) else {
        panic!("no sentence")
    };
    let said = takes(&press, asked.form(1, word));
    let Some(Became::Word(Worded::Said { id, .. })) = said else {
        panic!("not said: {said:?}")
    };
    assert_eq!(office.post.messages(id).len(), 2);

    let free = Sent::FreeDisk {
        marks: vec![Disk::mark()],
    };
    let one = Press {
        item: 1,
        mark: office.page.press(&[1]).items.remove(0).mark,
        again: false,
    };
    let list = 1;
    let presses = [
        Sent::Press(one.clone()),
        Sent::PressList(office.page.press(&[1, 2])),
        Sent::GoOn { list, press: one },
        Sent::Skip { list, item: 1 },
        Sent::TakeBack { item: 1 },
        Sent::End { list },
        free,
        Sent::MeasureDisk,
        Sent::Docker { wish: Wish::Hold },
        Sent::SelfMerge {
            switch: SelfMergeSwitch::On,
        },
    ];
    for sent in presses {
        let became = takes(&press, sent.clone());
        assert!(
            matches!(&became, Some(Became::Word(Worded::Refused(why))) if why.starts_with("This is a test copy")),
            "{sent:?}: {became:?}"
        );
    }
    assert!(office.page.started().is_empty());
}

/// Breaks: mark what the owner read by the pass that looks, or not over a copy.
#[test]
fn what_the_owner_read_is_marked_by_a_browser_that_signed_in() {
    let office = Office::new();
    let Let { look, press, .. } = office.desk.inside("Safari");
    let copy = WordsAlone {
        door: Arc::clone(&office.desk.page),
        words: Arc::clone(&office.post.mail),
        seen: Arc::new(Marked),
        judges: office.screened.judges(),
    };
    let read = |row: Option<&str>, place: &str| Sent::Seen {
        task: "T-0001".parse().expect("a task"),
        row: row.map(|row| row.parse().expect("a row")),
        place: place.to_owned(),
    };
    let on_copy = |pass: &Pass, sent| {
        let pass = pass.clone();
        let ask = FromBrowser {
            pass,
            sent,
            signed: None,
        };
        copy.serve(Through {
            way: Way::Inside,
            ask,
        })
        .expect("an answer")
    };
    for (pass, row, place, marked) in [
        (&look, None, "first", None),
        (&press, None, "first", Some(true)),
        (&press, None, "second", Some(false)),
        (&press, Some("Oven"), "second", Some(true)),
    ] {
        for became in [
            office.takes(pass, read(row, place)),
            on_copy(pass, read(row, place)),
        ] {
            let told = became.map(|became| match became {
                Became::Seen { seen } => seen.as_str() == "T-0001",
                Became::Word(Worded::Refused(why)) => why != "no such place",
                other => panic!("{other:?}"),
            });
            assert_eq!(told, marked, "{place}");
        }
    }
}

/// Break: send only as a word comes in, and one whose message failed waits for the next word or a restart.
#[test]
fn a_word_that_did_not_go_out_goes_with_the_next_look() {
    let office = Office::new();
    let word = line("me", "is the oven off?");
    let words = &office.post.mail.words;
    let said = words.press("Safari", 1, word).expect("it is written");
    assert_eq!(office.post.messages(said.id), []);
    for _ in 0..2 {
        office.presses().tend();
        assert_eq!(office.post.messages(said.id).len(), 2);
    }
}

/// Breaks: say that all work stops before the staff log holds the stop; or take a log that does not read for an answer.
#[test]
fn a_stop_from_the_page_stands_in_the_staff_log_before_the_page_says_so() {
    let office = Office::new();
    let press = office.desk.inside("Safari").press;
    let words = &office.post.mail.words;
    let pressed = |number, word: Word| {
        let asked = words.ask(word.clone(), &[]).expect("a sentence");
        office.takes(&press, asked.form(number, word))
    };
    let log = office.post.tasks.root().join(STAFF).join(CURRENT);
    let held =
        || Roster::of(office.post.tasks.store()).map(|roster| roster.hold.is_some());

    fs::create_dir_all(log.parent().expect("a folder")).expect("the staff's folder");
    fs::write(&log, "{}\n{}\n").expect("a log that does not read");
    let became = pressed(1, Word::Stop);
    let Some(Became::Word(Worded::Refused(why))) = &became else {
        panic!("not refused: {became:?}")
    };
    assert!(why.contains("not done yet"), "{why}");

    fs::write(&log, "").expect("a log that reads again");
    office.presses().tend();
    assert!(held().expect("the staff log"));

    let became = pressed(2, Word::GoOn);
    assert!(
        matches!(became, Some(Became::Word(Worded::Said { .. }))),
        "{became:?}"
    );
    assert!(!held().expect("the staff log"));

    let became = pressed(3, Word::Stop);
    assert!(
        matches!(became, Some(Became::Word(Worded::Said { .. }))),
        "{became:?}"
    );
    assert!(held().expect("the staff log"));
}

/// Breaks: answer the word without its change, and the page says "paused" of a task that goes on; or tell nobody.
#[test]
fn a_pause_stands_in_the_task_before_the_page_says_so() {
    let office = Office::new();
    let press = office.desk.inside("Safari").press;
    let asked = office
        .post
        .mail
        .words
        .ask(pause(), &[])
        .expect("a sentence");
    let said = office.takes(&press, asked.form(1, pause()));
    let Some(Became::Word(Worded::Said {
        id, undoable: true, ..
    })) = said
    else {
        panic!("not said: {said:?}")
    };
    assert!(office.post.task().paused.is_some());
    let notices = office.post.messages(id);
    assert_eq!(
        notices.iter().map(|sent| sent.notice).collect::<Vec<_>>(),
        [true]
    );
}

/// Break: only send the word that the last daemon left, and its sentence goes out while nothing has changed.
#[test]
fn a_word_the_last_daemon_did_not_carry_out_is_done_with_the_next_look() {
    let office = Office::new();
    let said = office
        .post
        .mail
        .words
        .press("Safari", 1, pause())
        .expect("a word");
    assert!(office.post.task().paused.is_none());
    for _ in 0..2 {
        office.presses().tend();
        assert!(office.post.task().paused.is_some());
        assert_eq!(office.post.messages(said.id).len(), 1);
    }
}

/// Breaks: answer "said" to a word that changed nothing; or leave the reason out of what the managers read.
#[test]
fn a_word_that_changes_nothing_is_refused_and_the_managers_hear_why() {
    let office = Office::new();
    let words = &office.post.mail.words;
    let first = words.press("Safari", 1, pause()).expect("a word");
    office.presses().tend();
    let go_on = Word::Pause {
        task: "T-0001".parse().expect("a task"),
        on: false,
    };
    words.press("Safari", 2, go_on).expect("a word");
    office.presses().tend();

    let press = office.desk.inside("Safari").press;
    let undo = Word::Undo { word: first.id };
    let asked = words.ask(undo.clone(), &[]).expect("a sentence");
    let became = office.takes(&press, asked.form(3, undo));
    let Some(Became::Word(Worded::Refused(why))) = became else {
        panic!("not refused: {became:?}")
    };
    let kept = words.all().expect("the words");
    let last = kept.last().expect("a word");
    let heard = office.post.messages(last.id);
    assert_eq!(heard.len(), 1);
    assert!(
        heard[0]
            .text
            .ends_with(&format!("That changed nothing: {why}.")),
        "{}",
        heard[0].text
    );
}

/// Break: stop at the first word that fails, and every later one waits behind it for ever.
#[test]
fn a_word_that_cannot_be_done_yet_holds_up_no_other() {
    let office = Office::new();
    let words = &office.post.mail.words;
    let unread = Word::Pause {
        task: "T-0404".parse().expect("a task"),
        on: true,
    };
    let waits = words.press("Safari", 1, unread).expect("a word");
    let after = words
        .press("Safari", 2, line("me", "hello"))
        .expect("a word");
    assert!(office.post.mail.deliver().is_err());
    assert_eq!(office.post.messages(waits.id), []);
    assert_eq!(office.post.messages(after.id).len(), 2);
}

/// Break: lose the reason, or say it as an error of the server's: the owner reads neither.
#[test]
fn a_refused_word_says_why_and_repeats_nothing_typed() {
    let office = Office::new();
    let press = office.desk.inside("Safari").press;
    let word = line("me", &"a".repeat(4_001));
    let became = office.takes(
        &press,
        Sent::Ask {
            word,
            files: Vec::new(),
        },
    );
    let why = "your text is too long: 4001 characters, 4000 fit".to_owned();
    assert_eq!(became, Some(Became::Word(Worded::Refused(why))));
}

/// Breaks: begin for a pass that no browser holds; or keep the reason for a refusal from the page.
#[test]
fn the_disk_is_freed_for_the_owner_s_browser_alone_and_a_refusal_says_why() {
    let office = Office::new();
    let Let { look, press, .. } = office.desk.inside("Safari");
    let free = |mark: Mark| Sent::FreeDisk { marks: vec![mark] };
    let freeing = AT.parse().expect("a moment");
    assert_eq!(
        office.takes(&press, free(Disk::mark())),
        Some(Became::Freeing { freeing })
    );
    let why = Became::Word(Worded::Refused("an older look".to_owned()));
    let older = Mark::of(&"before").expect("a mark");
    assert_eq!(office.takes(&press, free(older)), Some(why));
    assert_eq!(office.takes(&look, free(Disk::mark())), None);
}

/// Break: begin for a pass that looks alone.
#[test]
fn the_disk_is_measured_for_the_owner_s_browser_alone() {
    let office = Office::new();
    let Let { look, press, .. } = office.desk.inside("Safari");
    let measuring = Became::Measuring {
        measuring: Measured::Disk,
    };
    let line = serde_json::to_string(&measuring).expect("its line");
    assert_eq!(line, r#"{"measuring":"disk"}"#, "the page reads this field");
    assert_eq!(office.takes(&press, Sent::MeasureDisk), Some(measuring));
    assert_eq!(office.takes(&look, Sent::MeasureDisk), None);
}

/// Breaks: hold it for a pass that no browser holds; or keep the reason for a refusal from the page.
#[test]
fn docker_s_machine_is_held_for_the_owner_s_browser_alone() {
    let office = Office::new();
    let Let { look, press, .. } = office.desk.inside("Safari");
    let wish = |wish: Wish| Sent::Docker { wish };
    let held = Became::Docker { docker: Wish::Hold };
    let line = serde_json::to_string(&held).expect("its line");
    assert_eq!(line, r#"{"docker":"hold"}"#, "the page reads this field");
    assert_eq!(office.takes(&press, wish(Wish::Hold)), Some(held));
    let why = Became::Word(Worded::Refused("the keeper has ended".to_owned()));
    assert_eq!(office.takes(&press, wish(Wish::Done)), Some(why));
    assert_eq!(office.takes(&look, wish(Wish::Hold)), None);
}

/// Breaks: let a click alone turn it on from the internet; ask for the passkey to end it; keep no word of who ended it; or
/// leave the managers no word of the line that rang nobody.
#[test]
fn merging_by_itself_takes_the_passkey_to_begin_and_a_click_to_end() {
    let office = Office::new();
    let home = office.desk.inside("Safari");
    let press = office.desk.lets(Way::Internet, "Safari").press;
    let sent = |switch| Sent::SelfMerge { switch };
    let last = || {
        office
            .page
            .pressing
            .room
            .read(|mailroom| mailroom.last_self_merge().cloned())
    };
    let became = |to| Some(Became::SelfMerge { self_merge: to });
    let on = sent(SelfMergeSwitch::On);

    assert_eq!(office.takes(&home.look, on.clone()), None);
    let why = office.refuses(&press, on.clone(), None);
    assert_eq!(why, "turning it on needs your passkey");
    assert_eq!(last(), None);
    let signed = office.signs(&press, &on);
    assert_eq!(
        office.takes_from(Way::Internet, &press, on.clone(), Some(signed)),
        became(SelfMergeSwitch::On)
    );
    let begun = last().expect("a switch");
    assert_eq!(
        (begun.to, begun.switch.by.as_str()),
        (SelfMergeSwitch::On, OWNER_WORD)
    );
    assert_eq!(office.takes(&home.press, on), became(SelfMergeSwitch::On));
    assert_eq!(last(), Some(begun), "it stands since the first");

    let quiet = Message {
        wake: Some(Wake::Ride),
        ..message(900_001, 0, "local_developer", &[BOSS])
    };
    let line = MergeLine {
        id: quiet.id,
        by: quiet.sender.clone(),
        pr: "https://github.com/ada/company/pull/9"
            .parse()
            .expect("a pull request"),
        sha: "abc".to_owned(),
        tested_on: None,
        joint: false,
        unnamed: None,
        by_itself: Some(ByItself { after: Vec::new() }),
        what: None,
    };
    let room = &office.page.pressing.room;
    room.add(vec![Record::Sent(quiet), Record::MergeLine(line)])
        .expect("a line");
    let off = sent(SelfMergeSwitch::Off);
    assert_eq!(office.asks(Way::Internet, &press, &off), None);
    let ended = office.takes_from(Way::Internet, &press, off, None);
    assert_eq!(ended, became(SelfMergeSwitch::Off));
    let told = room
        .read(|mailroom| mailroom.inbox(BOSS).unread().last().cloned())
        .expect("a message");
    let list = "- https://github.com/ada/company/pull/9 at abc, by M-900001";
    assert!(told.prompts() && told.text.ends_with(list), "{}", told.text);
    let ended = last().expect("a switch");
    assert_eq!(
        (ended.to, ended.switch.by.as_str()),
        (SelfMergeSwitch::Off, OWNER_WORD)
    );
    let line = serde_json::to_string(&became(SelfMergeSwitch::Off)).expect("its line");
    assert_eq!(line, r#"{"self_merge":"off"}"#, "the page reads this field");
}

/// Break: rename a field or a kind, and a page that stands open says nothing any more.
#[test]
fn a_word_and_its_answers_have_the_page_s_shape() {
    let mark = "0f".repeat(32);
    let number = "1".repeat(32);
    let word = r#"{"says":"line","to":"me","text":"hello"}"#;
    for sent in [
        format!(r#"{{"send":"ask","word":{word}}}"#),
        format!(r#"{{"send":"free_disk","marks":["{mark}"]}}"#),
        r#"{"send":"measure_disk"}"#.to_owned(),
        r#"{"send":"docker","wish":"hold"}"#.to_owned(),
        r#"{"send":"self_merge","switch":"on"}"#.to_owned(),
        format!(r#"{{"send":"word","form":"{number}","word":{word},"mark":"{mark}"}}"#),
    ] {
        let read: Sent = serde_json::from_str(&sent).expect("a word");
        assert_eq!(serde_json::to_string(&read).expect("its line"), sent);
    }
    for became in [
        format!(r#"{{"ask":{{"sentence":"To me: hello","mark":"{mark}"}}}}"#),
        r#"{"said":{"id":"W-0001","sentence":"To me: hello","undoable":false}}"#
            .to_owned(),
        r#"{"refused":"the text is empty"}"#.to_owned(),
    ] {
        let read: Became = serde_json::from_str(&became).expect("an answer");
        assert!(matches!(read, Became::Word(_)), "{read:?}");
        assert_eq!(serde_json::to_string(&read).expect("its line"), became);
    }
}

/// Breaks: judge the pass that looks, and whoever reads the cookie fills the disk; take a pass at the other door than its
/// own; or let a browser send whose sign-in ended.
#[test]
fn only_the_pass_for_presses_sends_files() {
    let office = Office::new();
    let Let { look, press, .. } = office.desk.inside("Safari");
    let rooms = FileRooms {
        door: Some(Arc::clone(&office.desk.page)),
        words: Arc::clone(&office.post.mail.words),
    };
    let asks = |rooms: &FileRooms, way: Way, pass: &Pass| {
        let ask = pass.clone();
        rooms.serve(Through { way, ask }).expect("an answer")
    };
    let made_up = "a".repeat(64).try_into().expect("a pass");
    for (way, pass) in [
        (Way::Inside, &look),
        (Way::Inside, &made_up),
        (Way::Internet, &press),
    ] {
        assert_eq!(asks(&rooms, way, pass), FileRoom::Stranger);
    }
    assert_eq!(asks(&rooms, Way::Inside, &press), FileRoom::Free);
    office.desk.wind(SignedDuration::from_hours(25));
    assert_eq!(asks(&rooms, Way::Inside, &press), FileRoom::Stranger);
    let nowhere = FileRooms {
        door: None,
        ..rooms
    };
    let pass = office.desk.inside("Safari").press;
    assert_eq!(asks(&nowhere, Way::Inside, &pass), FileRoom::Stranger);
}
