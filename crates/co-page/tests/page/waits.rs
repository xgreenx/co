//! `page.waits`: what it says of each thing that waits on the owner, and what it counts alone.

use std::{
    fs,
    sync::Arc,
};

use co_core::{
    Blocker,
    Build,
    Clock,
    Created,
    DecisionId,
    StaffLimits,
    Way,
    company::OWNER_WORD,
    daemon::Serves as _,
    details::{
        Details,
        His,
    },
};
use co_fixtures::{
    settings::settings,
    tasks::{
        assigned,
        linked,
        step,
    },
};
use co_github::Size;
use co_ledger::decisions::{
    Draft,
    Ends,
    Level,
    Reach,
};
use co_messages::{
    button::Act,
    messages::{
        mailroom::{
            History,
            Mailroom,
        },
        record::{
            Awaited,
            AwaitedEdited,
            AwaitedLater,
            Record,
        },
        room::Room,
    },
    msg::buttons::KeptButtons,
    word::{
        Came,
        Form,
        Word,
        Words,
    },
};
use co_page::waits::{
    Ended,
    OnOwner,
    Owned,
    OwnerWaits,
    WaitingAnswer,
    WaitingHold,
    WaitingItem,
};
use co_shown::Line;
use co_store::task::Step;
use jiff::Timestamp;

use crate::{
    button::{
        HEAD,
        Told,
    },
    day::{
        HIDDEN,
        Page,
        at,
        blocker,
        created,
        resolved,
    },
    decisions::cart,
    talk::Everybody,
};

/// A text that shows nothing of what turns it around, and carries its markup as it is.
const TURNED: &str = "Open <b>the\u{202e} shop</b>\u{200b}";
const PLAIN: &str = "Open <b>the shop</b>";

/// The second of the day at which the list is read.
pub(crate) const NOW: u32 = 600;

/// A clock that stands at [`NOW`].
struct Now;

impl Clock for Now {
    fn now(&self) -> Timestamp {
        at(NOW).into()
    }
}

/// Item `n` put off until the second `until`, or taken back.
pub(crate) fn later(n: u32, until: Option<u32>) -> Record {
    Record::AwaitedLater(AwaitedLater {
        n,
        at: at(NOW - 1),
        until: until.map(at),
        word: "W-0001".parse().expect("a word's number"),
    })
}

/// Whole details on T-0001, with `undo`.
pub(crate) fn details(undo: &str) -> Details {
    Details {
        task: Some("T-0001".parse().expect("a task")),
        step: "The menu is written.".into(),
        why: "Two menus are ready.".into(),
        act: vec!["Pick one".into(), "Tell the manager".into()],
        because: "It is shorter.".into(),
        choices: ["yes: the first opens", "no: both wait"]
            .map(|text| text.parse().expect("a choice"))
            .into(),
        takes: "one answer".into(),
        by: Some("Friday".into()),
        undo: undo.into(),
        holds: ["dev-1", "T-0001/Menu"]
            .map(|text| text.parse().expect("a hold"))
            .into(),
        his: None,
    }
}

/// Item `n` of T-0001, whose first answer ends the decision `id`.
fn ending(n: u32, id: DecisionId) -> Awaited {
    let mut ending = details("Paint it again.");
    ending.choices[0].replaces = Some(id);
    Awaited {
        details: Some(ending),
        ..item(n, "Paint the cart blue")
    }
}

/// The item `n` of the owner's list.
pub(crate) fn item(n: u32, what: &str) -> Awaited {
    Awaited {
        n,
        by: "local_manager".into(),
        at: at(n),
        what: what.into(),
        recommend: "yes".parse().expect("an answer"),
        link: None,
        run: None,
        details: None,
        button: None,
    }
}

/// An item that is written once more.
trait Anew {
    /// It written anew at the second `second`, asking `what`.
    fn anew(&self, second: u32, what: &str) -> Record;
}

impl Anew for Awaited {
    fn anew(&self, second: u32, what: &str) -> Record {
        Record::AwaitedEdited(AwaitedEdited {
            n: self.n,
            by: self.by.clone(),
            at: at(second),
            what: what.into(),
            recommend: self.recommend.clone(),
            details: details("Close it again."),
            button: None,
        })
    }
}

/// The question `what` to the owner, `id` in its task.
fn asked(id: &str, what: &str) -> Blocker {
    Blocker {
        id: id.into(),
        to: OWNER_WORD.into(),
        ..blocker(what, &[])
    }
}

impl Page {
    /// T-0005, which names no repository, and two decisions of it that hold for `acme/shop`: the first says `#71`,
    /// which the page hides there, and the second `#72`, which it shows. `draft` makes each from its number.
    fn shop_decisions(&self, draft: impl Fn(&str) -> Draft) -> Vec<DecisionId> {
        self.log(
            "T-0005",
            0,
            "local_manager",
            Created {
                title: "Paint".into(),
                repos: Vec::new(),
                differs: None,
            }
            .into(),
        );
        let shop = Level::Repository("acme/shop".parse().expect("a repository"));
        let drafts = ["#71", "#72"].map(|number| Draft {
            task: Some("T-0005".into()),
            reach: Reach::of(shop.clone(), Ends::Replaced).ok(),
            ..draft(number)
        });
        self.says(drafts)
    }

    /// What waits on the owner, with `items` on the list.
    fn waits(&self, items: Vec<Awaited>) -> OnOwner {
        let items = items.into_iter().map(Record::from).collect();
        self.waits_with(items, Some(Told::Nothing))
    }

    /// The same after `records`, with what GitHub tells of the buttons; none where the daemon takes no press.
    pub(crate) fn waits_with(&self, records: Vec<Record>, told: Option<Told>) -> OnOwner {
        self.owner_waits(records, told)
            .serve(())
            .expect("an answer")
    }

    /// The messages' log once it holds `records`.
    pub(crate) fn room(&self, records: Vec<Record>) -> Arc<Room> {
        self.room_in("messages", records)
    }

    /// The same in the folder `name`.
    fn room_in(&self, name: &str, records: Vec<Record>) -> Arc<Room> {
        let history = History {
            tasks: "0f1e2d".into(),
            log: Vec::new(),
        };
        let folder = self.home.path().join(name);
        let room = Room::of(Mailroom::start(&folder, &history, at(0)).expect("a start"));
        room.add(records).expect("the list");
        Arc::new(room)
    }

    /// The owner's words as their log holds them, for a company with the owner's list of `room`.
    fn words(&self, room: &Arc<Room>) -> Words {
        let settings = settings(StaffLimits::default());
        let folder = self.home.path().join("words");
        Words::open(
            &folder,
            Arc::new(Everybody(Arc::clone(room))),
            settings,
            Arc::new(Now),
        )
    }

    /// Has the owner answer `text` to `item` at [`NOW`].
    fn answer(&self, item: &Awaited, text: &str) {
        self.says_to(item.n, item, false, text);
    }

    /// The same with the form `form`, or as a question `back`.
    fn says_to(&self, form: u32, item: &Awaited, back: bool, text: &str) {
        let room = self.room_in(&format!("answered-{form}"), vec![item.clone().into()]);
        let words = self.words(&room);
        let mark = room
            .read(|mailroom| mailroom.item(item))
            .mark()
            .expect("a mark");
        let (item, text) = (item.n, text.to_owned());
        let word = match back {
            true => Word::AskBack { item, mark, text },
            false => Word::Answer { item, mark, text },
        };
        let form = Form {
            form: format!("{form:032x}").parse().expect("a form's number"),
            mark: words.ask(word.clone(), &[]).expect("a sentence").mark,
            files: Vec::new(),
            word,
        };
        let came = Came {
            browser: "browser",
            way: Way::Inside,
        };
        words.say(came, form).expect("a word");
    }

    /// The route over a list that holds `records`, with the answers the owner gave before.
    pub(crate) fn owner_waits(
        &self,
        records: Vec<Record>,
        told: Option<Told>,
    ) -> OwnerWaits {
        let room = self.room(records);
        let folder = self.home.path().join("messages");
        let buttons = told.map(|told| {
            let buttons =
                KeptButtons::of(told.pressing(&room, folder.with_extension("none")));
            buttons.read_due();
            Arc::new(buttons)
        });
        OwnerWaits {
            ledger: self.ledger(),
            words: Arc::new(self.words(&room)),
            room,
            buttons,
            staff: Arc::clone(&self.days.staff),
            screens: Arc::clone(&self.days.screens),
            clock: Arc::new(Now),
            build: Build::at(self.home.path().join("build")),
            sizes: self.sizes.clone(),
        }
    }
}

/// Break: a field of the details left out of the answer, or a text that keeps the mark that turns it.
#[test]
fn an_item_comes_whole_with_who_asks() {
    let page = Page::open();
    let whole = Awaited {
        details: Some(details("Close it again.")),
        link: Some(
            "https://github.com/acme/shop/pull/9"
                .parse()
                .expect("a link"),
        ),
        ..item(2, TURNED)
    };
    let waits = page.waits(vec![item(1, "Pick a name"), whole]);
    let [plain, whole] = waits.items.as_slice() else {
        panic!("two items: {:?}", waits.items);
    };
    assert_eq!(
        (plain.n, plain.what.as_str(), &plain.details),
        (1, "Pick a name", &None)
    );

    assert_eq!(
        (whole.n, whole.what.as_str(), whole.since),
        (2, PLAIN, at(2))
    );
    assert_eq!(whole.by.as_ref().map(|name| name.as_str()), Some("manager"));
    assert_eq!(whole.recommend.as_str(), "yes");
    let link = whole.link.as_ref().map(ToString::to_string);
    assert_eq!(link.as_deref(), Some("https://github.com/acme/shop/pull/9"));

    // The page's details read back as the type a manager's `co` writes.
    let shown = serde_json::to_string(&whole.details).expect("the details");
    let read: Option<Details> = serde_json::from_str(&shown).expect("the same shape");
    assert_eq!(read, Some(details("Close it again.")));
    assert_eq!((waits.hidden, waits.unread), (0, 0));
}

/// Breaks: leave out a request that the item's words or acts link, name one twice, or one that a reason alone links; or
/// say a size before GitHub told it, or of an earlier head.
#[test]
fn an_item_lists_each_request_it_asks_about_with_its_size() {
    let link = |number: u64| format!("https://github.com/acme/shop/pull/{number}");
    let asked = |details| Awaited {
        details: Some(details),
        link: Some(link(9).parse().expect("a link")),
        ..item(1, &format!("Merge {} and {}", link(9), link(10)))
    };
    let page = Page::open();
    let details = Details {
        why: format!("{} came first", link(12)),
        act: vec![format!("Then merge {}", link(11))],
        ..details("Close it again.")
    };
    let route = page.owner_waits(vec![asked(details).into()], None);
    let told = || {
        let waits = route.serve(()).expect("an answer");
        let requests = waits.items[0].requests.iter();
        requests
            .map(|one| (one.pr.number, one.size.map(|size| size.files)))
            .collect::<Vec<_>>()
    };
    assert_eq!(told(), [(9, None), (10, None), (11, None)]);
    let size = |files| Size {
        files,
        added: 1,
        removed: 0,
    };
    page.sizes.tells(&link(10), size(4));
    assert_eq!(told(), [(9, None), (10, Some(4)), (11, None)]);
    page.sizes.tells(&link(10), size(5));
    assert_eq!(told(), [(9, None), (10, Some(5)), (11, None)]);
}

/// The item's words name no request. Break: list what its button is about without asking whether the page may show it.
#[test]
fn an_item_lists_no_request_of_its_button_that_the_page_may_not_show() {
    let page = Page::open();
    let shown = "https://github.com/acme/shop/pull/9";
    let approves = |n, pr: &str| Awaited {
        button: Some(Act::Approve {
            pr: pr.parse().expect("a pull request"),
            head: HEAD.parse().expect("a commit"),
        }),
        ..item(n, "Approve the shop")
    };
    let items = [approves(1, shown), approves(2, HIDDEN)].map(Record::from);
    let waits = page.waits_with(items.into(), None);
    let listed = waits.items.iter().map(|item| {
        let requests = item.requests.iter().map(|one| one.pr.number);
        (item.n, requests.collect::<Vec<_>>())
    });
    assert_eq!(listed.collect::<Vec<_>>(), [(1, vec![9]), (2, Vec::new())]);
}

/// Breaks: leave out what an answer ends, or what that one kept for the owner; say of every answer that it does.
#[test]
fn an_answer_that_ends_a_decision_says_what_that_one_settled() {
    let page = Page::open();
    let keeping = Draft {
        keeps: Some("each new colour".into()),
        ..cart()
    };
    let recorded = page.says([cart(), keeping]);
    let waits = page.waits((1..).zip(&recorded).map(|(n, id)| ending(n, *id)).collect());
    assert_eq!(waits.items.len(), 2);
    let kept = [None, Some("each new colour")];
    for ((item, red), kept) in waits.items.iter().zip(recorded).zip(kept) {
        let choices = &item.details.as_ref().expect("the details").choices;
        let ends: Vec<_> = choices.iter().map(|choice| choice.ends.as_ref()).collect();
        let [Some(Ended::Decision { id, settles, keeps }), None] = ends[..] else {
            panic!("the first alone ends one: {ends:?}");
        };
        assert_eq!((*id, settles.as_str()), (red, "The cart is red."));
        assert_eq!(keeps.as_ref().map(Line::as_str), kept);
    }
}

/// Breaks: hold the item back with the decision, say what that one settled, or leave out the page's check of its
/// words.
#[test]
fn an_answer_that_ends_a_decision_the_page_may_not_show_stays_and_does_not_name_it() {
    let page = Page::open();
    let named = |settles: &str| Draft {
        settles: settles.into(),
        ..cart()
    };
    let secret = format!("Use npm_{}", "a1B2c3D4e5F6".repeat(3));
    let recorded_elsewhere = Draft {
        task: Some("T-0008".into()),
        ..cart()
    };
    let said = Draft {
        words: "The till of T-0008 is red.".into(),
        ..cart()
    };
    let held = page.says([
        named("The till of T-0008 is red."),
        named(&secret),
        recorded_elsewhere,
        said,
    ]);
    let nobodys = "P-0999".parse().expect("a decision");
    let items: Vec<Awaited> = held
        .into_iter()
        .chain([nobodys])
        .zip(1..)
        .map(|(id, n)| ending(n, id))
        .collect();
    let waits = page.waits(items);
    assert_eq!(waits.hidden, 0);
    let ends = |item: &WaitingItem| {
        item.details.as_ref().expect("the details").choices[0]
            .ends
            .clone()
    };
    assert_eq!(
        waits.items.iter().map(ends).collect::<Vec<_>>(),
        vec![Some(Ended::Earlier); 5]
    );
}

/// Without the projects no decision can be judged: each reads as an earlier one, and the list stands. Break: refuse
/// the answer.
#[test]
fn the_list_stands_when_the_projects_cannot_be_read() {
    let page = Page::open();
    let ids = page.says([cart()]);
    fs::remove_file(page.home.path().join("build").join("projects.toml"))
        .expect("the projects");
    let items = ids
        .into_iter()
        .map(|id| ending(1, id))
        .chain([item(2, "Pick a name")]);
    let waits = page.waits(items.collect());
    let ends: Vec<_> = waits
        .items
        .iter()
        .map(|item| {
            item.details
                .as_ref()
                .and_then(|details| details.choices.first()?.ends.clone())
        })
        .collect();
    assert_eq!(ends, [Some(Ended::Earlier), None]);
}

/// Breaks: leave out what a decision keeps; or show the words of one that names what the page never shows.
#[test]
fn an_item_says_what_makes_it_the_owners_to_decide() {
    let page = Page::open();
    let keeping = |keeps: &str| Draft {
        keeps: Some(keeps.into()),
        ..cart()
    };
    let kept = page.says([keeping("each new colour"), keeping("the till of T-0008")]);
    let decisions = kept.into_iter().map(His::Decision);
    let items = decisions
        .chain([
            His::Topic("prices".into()),
            His::Act("merge a contract".into()),
        ])
        .zip(1..)
        .map(|(his, n)| Awaited {
            details: Some(Details {
                his: Some(his),
                ..details("Close it again.")
            }),
            ..item(n, "Pick a name")
        });
    let waits = page.waits(items.collect());
    assert_eq!(waits.hidden, 0);
    let his: Vec<_> = waits
        .items
        .iter()
        .map(|item| item.details.as_ref().expect("the details").his.as_ref())
        .collect();
    let [
        Some(Owned::Decision { id: _, keeps }),
        Some(Owned::Earlier),
        Some(Owned::Topic(topic)),
        Some(Owned::Act(act)),
    ] = his[..]
    else {
        panic!("a decision, one unnamed, a topic and an act: {his:?}");
    };
    assert_eq!(
        (keeps.as_str(), topic.as_str(), act.as_str()),
        ("each new colour", "prices", "merge a contract")
    );
}

/// Break: judge the decision's lines by the repositories of its task alone.
#[test]
fn a_decision_for_a_repository_is_read_by_that_repositorys_requests() {
    let page = Page::open();
    let ids = page.shop_decisions(|number| Draft {
        settles: format!("The cart is as in {number}."),
        ..cart()
    });
    let items = (1..).zip(ids).map(|(n, id)| {
        let mut ending = ending(n, id);
        if let Some(details) = ending.details.as_mut() {
            details.task = Some("T-0005".parse().expect("a task"));
        }
        ending
    });
    let waits = page.waits(items.collect());
    let ends: Vec<_> = waits
        .items
        .iter()
        .map(|item| {
            item.details.as_ref().expect("the details").choices[0]
                .ends
                .clone()
        })
        .collect();
    assert_eq!(
        ends[0],
        Some(Ended::Earlier),
        "the page hides what it names"
    );
    assert!(matches!(ends[1], Some(Ended::Decision { .. })), "{ends:?}");
}

/// Break: judge what a decision keeps by the repositories of its task alone.
#[test]
fn what_a_decision_for_a_repository_keeps_is_read_by_that_repositorys_requests() {
    let page = Page::open();
    let ids = page.shop_decisions(|number| Draft {
        keeps: Some(format!("the till of {number}")),
        ..cart()
    });
    let items = ids.into_iter().zip(1..).map(|(id, n)| Awaited {
        details: Some(Details {
            his: Some(His::Decision(id)),
            task: Some("T-0005".parse().expect("a task")),
            ..details("Close it again.")
        }),
        ..item(n, "Pick a name")
    });
    let waits = page.waits(items.collect());
    let his: Vec<_> = waits
        .items
        .iter()
        .map(|item| item.details.as_ref().expect("the details").his.clone())
        .collect();
    assert_eq!(his[0], Some(Owned::Earlier), "the page hides what it keeps");
    assert!(matches!(his[1], Some(Owned::Decision { .. })), "{his:?}");
}

/// Break: leave the answer out, or read it from anything else than the log.
#[test]
fn an_answered_item_says_so_with_the_owners_words() {
    let page = Page::open();
    let (named, open) = (item(1, "Pick a name"), item(2, "Pick a colour"));
    page.answer(&named, "Yes.");
    let waits = page.waits(vec![named, open]);
    let [named, open] = waits.items.as_slice() else {
        panic!("two items: {:?}", waits.items);
    };
    let answered = named.answered.as_ref().expect("an answer");
    assert_eq!(answered.at, at(NOW));
    assert_eq!(answered.words.as_ref().map(Line::as_str), Some("Yes."));
    assert_eq!(
        (&named.wrote, &open.answered, &open.wrote),
        (&None, &None, &None)
    );
}

/// Breaks: count whatever the owner types as an answer; leave those words out; keep an answer that the owner's next
/// words take the place of; show the words from before an answer beside it, or let a question back undo that.
#[test]
fn words_that_are_none_of_its_answers_leave_an_item_open() {
    let asked = Awaited {
        details: Some(details("Close it again.")),
        ..item(1, "Pick a menu")
    };
    let why = "Did we print the second one?";
    let (answer, back) = (false, true);
    for (said, answered, wrote) in [
        (&[(answer, why)][..], None, Some(why)),
        (&[(back, why)], None, Some(why)),
        (&[(answer, "yes"), (answer, why)], None, Some(why)),
        (&[(answer, why), (answer, "no")], Some("no"), None),
        (&[(answer, "yes"), (back, why)], Some("yes"), Some(why)),
    ] {
        let page = Page::open();
        for (form, (back, text)) in (1..).zip(said) {
            page.says_to(form, &asked, *back, text);
        }
        let item = page.waits(vec![asked.clone()]).items.remove(0);
        let words = |said: Option<WaitingAnswer>| {
            said.and_then(|said| said.words)
                .map(|words| words.to_string())
        };
        assert_eq!(
            (
                words(item.answered).as_deref(),
                words(item.wrote).as_deref()
            ),
            (answered, wrote),
            "{said:?}"
        );
    }
}

/// Break: go by the mark alone, or by the moment alone.
#[test]
fn an_item_asked_again_is_open_again() {
    let asked = Awaited {
        details: Some(details("Close it again.")),
        ..item(1, "Pick a name")
    };
    let open = |second, what| {
        let page = Page::open();
        page.answer(&asked, "yes");
        let records = vec![asked.clone().into(), asked.anew(second, what)];
        let waits = page.waits_with(records, Some(Told::Nothing));
        waits.items[0].answered.is_none()
    };
    assert!(
        open(NOW + 1, "Pick a name"),
        "the same question, asked after the answer"
    );
    assert!(
        open(NOW, "Pick a longer name"),
        "another question in the second of the answer"
    );
    assert!(
        !open(NOW - 1, "Pick a name"),
        "the question as the owner answered it"
    );
}

/// Break: count it as hidden, which reads as waiting, or show the words.
#[test]
fn an_answer_shows_no_more_than_the_page_may() {
    let page = Page::open();
    let (hidden, plain) = (item(1, "Open T-0008"), item(2, "Pick a colour"));
    page.answer(&hidden, "yes");
    page.answer(&plain, "As in T-0008");
    let waits = page.waits(vec![hidden, plain]);
    let [plain] = waits.items.as_slice() else {
        panic!("one item: {:?}", waits.items);
    };
    assert_eq!(plain.wrote.as_ref().map(|wrote| &wrote.words), Some(&None));
    assert_eq!(waits.hidden, 0);
}

/// Break: count an item that is put off among those that wait, or leave one whose time has come among those put off.
#[test]
fn an_item_put_off_stands_apart_until_its_time_comes() {
    let page = Page::open();
    let names = [
        "Pick a name",
        "Pick a colour",
        "Pick a shop",
        "Pick a day",
        "Pick a menu",
        "Open T-0008",
    ];
    let mut records: Vec<Record> = (1..)
        .zip(names)
        .map(|(n, what)| item(n, what).into())
        .collect();
    records.extend([
        later(1, Some(NOW + 60)),
        later(2, Some(NOW + 30)),
        later(3, Some(NOW)),
        later(4, Some(NOW + 60)),
        later(4, None),
        later(6, Some(NOW + 60)),
    ]);
    let waits = page.waits_with(records, Some(Told::Nothing));
    let waiting: Vec<u32> = waits.items.iter().map(|item| item.n).collect();
    let put_off: Vec<_> = waits
        .later
        .iter()
        .map(|later| (later.item.n, later.until))
        .collect();
    assert_eq!(waiting, [3, 4, 5]);
    assert_eq!(put_off, [(2, at(NOW + 30)), (1, at(NOW + 60))]);
    assert_eq!((waits.hidden, waits.later_hidden), (0, 1));
}

/// Break: list each blocker of a task, or those of a closed one.
#[test]
fn an_open_blocker_to_the_owner_says_who_raised_it() {
    let page = Page::open();
    page.log("T-0001", 1, "local_dev", asked("B1", "Which name?").into());
    page.log("T-0001", 2, "local_dev", asked("B2", TURNED).into());
    page.log(
        "T-0001",
        3,
        "local_dev",
        blocker("Which colour?", &[]).into(),
    );
    page.log("T-0001", 4, "local_manager", resolved("Shop"));
    let detailed = Blocker {
        recommend: "yes".into(),
        details: Some(details("Close it again.")),
        ..asked("B3", "Which menu?")
    };
    page.log("T-0001", 5, "local_gone", detailed.into());
    page.log("T-0002", 0, "local_manager", created());
    page.log(
        "T-0002",
        1,
        "local_manager",
        asked("B1", "Too late?").into(),
    );
    page.log("T-0002", 2, "local_manager", step(Step::Done, ""));

    let waits = page.waits(Vec::new());
    let told = waits.blockers.iter().map(|raised| {
        let by = raised.by.as_ref().map(|name| name.as_str());
        let recommend = raised.recommend.as_ref().map(Line::as_str);
        (
            raised.blocker.id.as_str(),
            raised.what.as_str(),
            by,
            recommend,
        )
    });
    assert_eq!(
        told.collect::<Vec<_>>(),
        [
            ("B2", PLAIN, Some("dev-1"), None),
            ("B3", "Which menu?", None, Some("yes"))
        ]
    );
    let details = waits.blockers[1].details.as_ref().expect("details");
    assert!(
        matches!(details.holds.as_slice(), [WaitingHold::Member(name), _] if name.as_str() == "dev-1")
    );
    assert_eq!(waits.hidden, 0);
}

/// A blocker asks about a merge as an item does. Breaks: leave out a request that its words or acts link; list one that a
/// reason alone links; or say no size.
#[test]
fn a_blocker_lists_each_request_it_asks_about_with_its_size() {
    let link = |number: u64| format!("https://github.com/acme/shop/pull/{number}");
    let page = Page::open();
    let raised = Blocker {
        details: Some(Details {
            why: format!("{} came first", link(12)),
            act: vec![format!("Then merge {}", link(11))],
            ..details("Close it again.")
        }),
        ..asked("B1", &format!("Merge {}?", link(10)))
    };
    page.log("T-0001", 1, "local_dev", raised.into());
    let size = Size {
        files: 4,
        added: 1,
        removed: 0,
    };
    page.sizes.tells(&link(10), size);
    let waits = page.waits(Vec::new());
    let requests = waits.blockers[0].requests.iter();
    let told: Vec<_> = requests
        .map(|one| (one.pr.number, one.size.map(|size| size.files)))
        .collect();
    assert_eq!(told, [(10, Some(4)), (11, None)]);
}

/// Each item and blocker below names what the page never shows in one field, or holds a text it may not show. Break:
/// judge a field alone, or leave one out of the judge; or leave the record out of the count.
#[test]
fn what_the_page_may_not_show_is_counted_without_a_word() {
    let page = Page::open();
    page.log("T-0004", 0, "local_manager", created());
    let held = |hold: &str| Awaited {
        details: Some(Details {
            holds: vec![hold.parse().expect("a hold")],
            ..details("Close it again.")
        }),
        ..item(0, "Pick a name")
    };
    let of_task = Awaited {
        details: Some(Details {
            task: Some("T-0008".parse().expect("a task")),
            ..details("Close it again.")
        }),
        ..item(0, "Pick a name")
    };
    let undone = Awaited {
        details: Some(details("As in T-00\u{200b}08.")),
        ..item(0, "Pick a name")
    };
    let link = Awaited {
        link: Some(
            "https://github.com/acme/shop/pull/71"
                .parse()
                .expect("a link"),
        ),
        ..item(0, "Pick a name")
    };
    // A bare number is a pull request of the linked repository, and of any where no task that reads says
    // which.
    let of_other = Created {
        title: "Menu".into(),
        repos: vec!["acme/menu".into()],
        differs: None,
    };
    page.log("T-0002", 0, "local_manager", of_other.into());
    let numbered = Awaited {
        link: Some(
            "https://github.com/acme/shop/pull/9"
                .parse()
                .expect("a link"),
        ),
        details: Some(Details {
            task: Some("T-0002".parse().expect("a task")),
            ..details("Close it again.")
        }),
        ..item(0, "Merge after #71")
    };
    let bare = item(0, "Merge after #71");
    let of_unread = |task: &str| Awaited {
        details: Some(Details {
            task: Some(task.parse().expect("a task")),
            ..details("Close it again.")
        }),
        ..item(0, "Merge after #71")
    };
    page.line("T-0005", "no event");
    let secret = item(0, &format!("Use npm_{}", "a1B2c3D4e5F6".repeat(3)));
    let hidden = [
        held("T-0008/Till"),
        held("T-0004/Prices"),
        of_task,
        undone,
        link,
        numbered,
        bare,
        of_unread("T-0005"),
        of_unread("T-0999"),
        secret,
    ];
    let items = hidden
        .into_iter()
        .zip(2..)
        .map(|(item, n)| Awaited { n, ..item });
    let items: Vec<Awaited> = [item(1, "Pick a colour")]
        .into_iter()
        .chain(items)
        .collect();

    page.log("T-0001", 1, "local_dev", asked("B1", "After #71?").into());
    page.log(
        "T-0004",
        1,
        "local_dev",
        asked("B1", "Which Prices?").into(),
    );
    page.log("T-0008", 1, "local_dev", asked("B1", "Which till?").into());
    page.log("T-0001", 2, "local_dev", asked("B2", "Which till?").into());

    let waits = page.waits(items);
    assert_eq!(
        waits.items.iter().map(|item| item.n).collect::<Vec<_>>(),
        [1]
    );
    let told: Vec<&str> = waits
        .blockers
        .iter()
        .map(|raised| raised.what.as_str())
        .collect();
    assert_eq!(told, ["Which till?"]);
    assert_eq!(waits.hidden, 10 + 3);
}

/// Break: show the name, which is the listed task's.
#[test]
fn what_a_member_named_after_a_listed_task_asks_is_counted_alone() {
    let page = Page::open();
    page.log(
        "T-0001",
        1,
        "local_manager",
        assigned("developer", "local_fix", "t8-fix"),
    );
    page.log("T-0001", 2, "local_fix", asked("B1", "Which name?").into());
    let waits = page.waits(Vec::new());
    assert_eq!((waits.blockers, waits.hidden), (Vec::new(), 1));
}

/// Break: count none, and the owner takes a number for whole that is not; or count the listed task.
#[test]
fn a_task_whose_log_does_not_read_is_counted() {
    let page = Page::open();
    page.log(
        "T-0001",
        1,
        "local_dev",
        linked("https://github.com/acme/shop/pull/9"),
    );
    for task in ["T-0005", "T-0008"] {
        page.line(task, "no event");
    }
    assert_eq!(page.waits(Vec::new()).unread, 1);
}
