//! `page.talk`: what stands in the talk of a task, in which order and parts, and what it keeps off the page.

use std::{
    collections::BTreeSet,
    slice,
    sync::{
        Arc,
        Mutex,
        mpsc,
    },
};

use co_core::{
    Body,
    Build,
    DecisionId,
    DifferenceId,
    Finished,
    Instead,
    Late,
    MemberName,
    PrRow,
    Presence,
    PullRequestRef,
    Refusal,
    RowOpened,
    RowsDesigned,
    StaffLimits,
    StaffRow,
    TaskId,
    TimePart,
    Told,
    Way,
    WordId,
    company::OWNER,
    daemon::Serves as _,
};
use co_fixtures::{
    clock::Hands,
    settings::settings,
    tasks::{
        assigned,
        pull,
    },
};
use co_ledger::{
    Signature,
    decisions::{
        Difference,
        Draft,
        Ends,
        Fits,
        Kept,
        KeptLedger,
        Ledger,
        Level,
        Message,
        On,
        OwnerAsked,
        Place,
        Placed,
        Reach,
        RowName,
        Spoken,
        Tie,
        WordGiven,
    },
};
use co_messages::{
    awaited::Item,
    button::Mark,
    doubles::{
        OpenPrs,
        Unasked,
    },
    files::{
        Attached,
        FileKind,
        Sum,
    },
    members::KeptStaff,
    messages::{
        mailroom::{
            Mailroom,
            Runners,
        },
        questions::{
            Asked,
            Ended,
            How,
            PutToOwner,
            Question,
        },
        record::{
            Awaited,
            AwaitedDone,
            Ending,
            MessageId,
            Parked,
            Record,
            Sent,
            Until,
        },
        room::{
            Part,
            Room,
        },
    },
    msg::{
        decisions::LogEnd,
        question::{
            Decides,
            Deciding,
            OwnersAnswer,
            Questioning,
        },
    },
    question::About,
    send::Sending,
    word::{
        Came,
        CommentReader,
        Company,
        Form,
        NoPiece,
        Word,
        WordMail,
        Worded,
        Words,
        WorkNotices,
    },
};
use co_page::{
    place::PartOf,
    talk::{
        Ask,
        ByOlder,
        End,
        Entry,
        LateRow,
        NoWork,
        OlderStands,
        Reads,
        Settled,
        Stands,
        TalkRoute,
        TaskTalk,
        What,
        Why,
        WordReader,
    },
    waits::{
        OwnerWaits,
        WaitingItem,
    },
};
use co_shown::Line;
use co_store::{
    log::LogRow as _,
    store::{
        ReadStore,
        Store,
    },
};

use crate::{
    day::{
        Page,
        at,
    },
    decisions::{
        cart,
        company,
        no_word,
    },
    members::{
        Staff,
        row,
    },
    tasks::plan,
    waits::{
        details,
        item,
    },
};

const DEV: &str = "local_dev";

/// The item 1 of the owner's list, a question on T-0001.
pub(crate) fn question() -> Awaited {
    Awaited {
        details: Some(details("Paint it again.")),
        ..item(1, "Which colour?")
    }
}

/// A company that has every member, kind of worker and task a word names, and the owner's list of its room.
pub(crate) struct Everybody(pub(crate) Arc<Room>);

/// The work on the one row of the company's first task.
const MENU: &str = "developer/work/T-0001/Menu";

impl Company for Everybody {
    fn item(&self, n: u32) -> Option<Item> {
        self.0
            .read(|mailroom| mailroom.items().find(|item| item.n == n))
    }

    fn member(&self, _: &MemberName) -> Result<bool, Refusal> {
        Ok(true)
    }

    fn role(&self, _: &MemberName) -> Result<bool, Refusal> {
        Ok(true)
    }

    fn open(&self, _: &TaskId) -> Result<bool, Refusal> {
        Ok(true)
    }

    fn known(&self, _: &TaskId) -> Result<bool, Refusal> {
        Ok(true)
    }

    /// A comment about a row goes to it, and the managers are asked about a whole task.
    fn goes_to(
        &self,
        _: &TaskId,
        row: Option<&RowName>,
    ) -> Result<CommentReader, Refusal> {
        Ok(match row {
            Some(_) => CommentReader::Piece {
                action: MENU.parse().expect("an action"),
                lead: None,
            },
            None => CommentReader::Member {
                lead: None,
                why: NoPiece::Epic,
            },
        })
    }

    fn files(&self) -> Result<BTreeSet<Sum>, Refusal> {
        Ok(self.0.read(|mailroom| mailroom.files().clone()))
    }
}

/// No test here answers a question of a task.
struct Unwritten;

impl Decides for Unwritten {
    fn decide(&self, _: &OwnersAnswer<'_>) -> Result<DecisionId, Refusal> {
        Err(Refusal::new("no ledger"))
    }
}

/// The owner's words, their messages, the tasks' files and the route over them.
pub(crate) struct Said {
    pub(crate) page: Page,
    pub(crate) mail: WordMail,
    at_work: Staff,
}

pub(crate) fn task(id: &str) -> TaskId {
    id.parse().expect("a task")
}

/// The time of every test here: behind what the tasks' files say, and before each answer, whose moment [`Said::on`] gives.
fn now() -> Hands {
    Hands::at("2026-12-31T12:00:00Z".parse().expect("a moment"))
}

/// The line of an `intake.md` that quotes the owner's `words` of the moment `said`.
fn saying(said: &str, words: &str) -> String {
    format!("- **{OWNER}, {said}, chat**: \"{words}\"\n")
}

impl Said {
    pub(crate) fn open() -> Said {
        let page = Page::open();
        page.log(
            "T-0001",
            1,
            "local_manager",
            assigned("developer", DEV, "dev-1"),
        );
        let settings = settings(StaffLimits::default());
        let room = page.room(Vec::new());
        let words = Arc::new(Words::open(
            &page.home.path().join("words"),
            Arc::new(Everybody(Arc::clone(&room))),
            settings.clone(),
            Arc::new(now()),
        ));
        let store = Arc::new(Store::folder(page.home.path().join("tasks")));
        let questions = Questioning {
            sending: Sending {
                room: Arc::clone(&room),
                staff: page.days.staff.clone(),
                secrets: Arc::new(settings.clone()),
                settlements: Arc::new(OpenPrs),
                hearing: Arc::new(Unasked),
                clock: Arc::new(now()),
                settings: settings.clone(),
            },
            store: Arc::clone(store.reading()),
            deciding: Arc::new(Deciding::by(Arc::new(Unwritten), Arc::clone(&words))),
            ledger: Arc::new(KeptLedger::of(Arc::clone(store.reading()))),
            build: Build::compiled(),
        };
        let mail = WordMail {
            store: Arc::clone(&store),
            words,
            room: Arc::clone(&room),
            staff: page.days.staff.clone(),
            settings,
            notices: WorkNotices {
                room,
                staff: page.days.staff.clone(),
                clock: Arc::new(now()),
                turn: Mutex::default(),
            },
            questions,
            clock: Arc::new(now()),
            wakes: mpsc::sync_channel(1).0,
        };
        Said {
            page,
            mail,
            at_work: Staff::default(),
        }
    }

    /// Writes `word` down as the word `n` from a browser of its own, without sending it.
    pub(crate) fn say(&self, n: u32, word: Word) -> WordId {
        let form = Form {
            form: format!("{n:032x}").parse().expect("a form's number"),
            mark: self
                .mail
                .words
                .ask(word.clone(), &[])
                .expect("a sentence")
                .mark,
            files: Vec::new(),
            word,
        };
        let came = Came {
            browser: &format!("browser {n}"),
            way: Way::Inside,
        };
        self.mail.words.say(came, form).expect("a word");
        WordId::after(n - 1)
    }

    /// The list's item `n`, as the page tells it.
    fn item(&self, n: u32) -> WaitingItem {
        let route = OwnerWaits {
            ledger: self.page.ledger(),
            room: Arc::clone(&self.mail.room),
            words: Arc::clone(&self.mail.words),
            buttons: None,
            staff: Arc::clone(&self.page.days.staff),
            screens: Arc::clone(&self.page.days.screens),
            clock: Arc::new(now()),
            build: Build::compiled(),
            sizes: self.page.sizes.clone(),
        };
        let items = route.serve(()).expect("what waits").items;
        items
            .into_iter()
            .find(|item| item.n == n)
            .expect("the item")
    }

    pub(crate) fn mark(&self, n: u32) -> Mark {
        self.item(n).mark
    }

    /// Has dev-1 ask `item` on T-0001, straight on the owner's list.
    pub(crate) fn asks(&self, item: Awaited) {
        self.asks_at(None, item);
    }

    /// The same about the row `row`.
    pub(crate) fn asks_at(&self, row: Option<&str>, item: Awaited) {
        self.asks_about(None, row, item);
    }

    /// The same about `difference`.
    fn asks_about(
        &self,
        difference: Option<DifferenceId>,
        row: Option<&str>,
        item: Awaited,
    ) {
        let question = Question {
            difference,
            id: "Q-0001".parse().expect("a question"),
            at: item.at,
            asker: DEV.into(),
            about: About {
                task: task("T-0001"),
                row: row.map(|row| row.parse().expect("a row")),
            },
            what: item.what.clone(),
            why: "Two menus are ready.".into(),
            choices: Vec::new(),
            recommend: None,
            because: String::new(),
            blocks: false,
            needs: Vec::new(),
            told: Vec::new(),
        };
        let ask = self.on("M-0001".parse().expect("an id"), "owner", &item.what);
        let put = PutToOwner {
            id: question.id,
            by: DEV.into(),
            at: item.at,
            item: item.n,
            advice: String::new(),
        };
        let asked = Asked {
            question,
            to: "owner".into(),
            ask: ask.id,
        };
        let ask = Sent {
            to: Vec::new(),
            reply: None,
            notice: true,
            ..ask
        };
        let records = vec![
            Record::QuestionAsked(asked),
            Record::Sent(ask),
            Record::Awaited(item),
            Record::QuestionPutToOwner(put),
        ];
        self.mail.room.add(records).expect("a question");
    }

    /// Writes a line to dev-1 down as the word `n`.
    fn write(&self, n: u32, text: &str) -> WordId {
        self.say(
            n,
            Word::Line {
                to: "dev-1".parse().expect("a name"),
                text: text.to_owned(),
            },
        )
    }

    /// Answers `item`, a message of the word `word`, as the developer.
    pub(crate) fn answer(&self, word: WordId, item: MessageId, text: &str) {
        self.sends(Sent {
            answer: true,
            address: "owner".to_owned(),
            ..self.on(item, &word.to_string(), text)
        });
    }

    fn sends(&self, sent: Sent) {
        self.mail
            .room
            .add(vec![Record::Sent(sent)])
            .expect("a message");
    }

    /// The developer's message to `to` that passes `item` on.
    fn on(&self, item: MessageId, to: &str, text: &str) -> Sent {
        Sent {
            id: self.mail.room.read(Mailroom::next_id),
            at: "2027-01-01T00:00:00+00:00".parse().expect("a moment"),
            sender: DEV.to_owned(),
            name: "dev-1".to_owned(),
            to: vec![to.to_owned()],
            address: to.to_owned(),
            text: text.to_owned(),
            meeting: None,
            notice: false,
            no_deadline: false,
            answer: false,
            reply: Some(item),
            moved_from: None,
            asks_back: false,
            acts: Vec::new(),
            files: Vec::new(),
            follows: None,
            offer: false,
            wake: None,
            about: None,
            from: None,
            teller: None,
        }
    }

    /// What dev-1 has not read, in the order it came.
    fn unread(&self) -> Vec<MessageId> {
        let unread = |mailroom: &Mailroom| {
            mailroom.inbox(DEV).unread().map(|sent| sent.id).collect()
        };
        self.mail.room.read(unread)
    }

    /// The route that answers a talk.
    pub(crate) fn route(&self) -> TaskTalk<Staff> {
        let build = self.page.home.path().join("build");
        std::fs::write(build.join("projects.toml"), "shop = [\"acme/shop\"]\n")
            .expect("the projects");
        let store = Arc::new(ReadStore::folder(self.page.home.path().join("tasks")));
        TaskTalk {
            // Read anew for each route: a test's lines stand in no journal, which a kept index follows.
            staff: Arc::new(KeptStaff::of(Arc::clone(&store))),
            store,
            ledger: self.page.ledger(),
            words: Arc::clone(&self.mail.words),
            room: Arc::clone(&self.mail.room),
            at_work: self.at_work.clone(),
            screens: Arc::clone(&self.page.days.screens),
            build: Build::at(build),
            clock: Arc::new(now()),
        }
    }

    fn talk(&self, ask: Ask) -> Result<PartOf<Entry>, Refusal> {
        self.route().serve(ask).map(|talk| talk.part)
    }

    /// The newest part of the talk of `task`.
    pub(crate) fn of(&self, task: &str) -> PartOf<Entry> {
        let task = Some(task.parse().expect("a task"));
        self.talk(Ask {
            task,
            row: None,
            before: None,
            said: None,
        })
        .expect("a talk")
    }

    /// What older words settle in the talk of T-0001.
    fn by_older(&self) -> Vec<ByOlder> {
        let said = self.of("T-0001").entries.into_iter();
        let settled = said.filter_map(|entry| match entry.what {
            What::Said { settled, .. } => Some(settled),
            _ => None,
        });
        settled.flatten().flat_map(|one| one.by_older).collect()
    }

    /// The one difference that older words settle there.
    fn one_by_older(&self) -> ByOlder {
        let [one] = &self.by_older()[..] else {
            panic!("one difference")
        };
        one.clone()
    }

    /// A company whose order P-0001 is done otherwise by the older P-0002, which holds as far as `reach`; `given` is the word that
    /// says so.
    fn with_older(reach: Reach, given: WordGiven) -> Said {
        let said = Said::open();
        let lines = [
            saying("2026-12-17T09:30Z", "Yes, red."),
            saying("2026-12-16T09:30Z", "Dark red will do."),
        ];
        said.page.write("T-0001", "intake.md", &lines.concat());
        said.page.says([
            cart(),
            Draft {
                source: ".tasks/T-0001/intake.md:2".parse().expect("a source"),
                reach: Some(reach),
                ..dark()
            },
        ]);
        said.page.word(given);
        said
    }

    /// The same, for a difference on `rows` of T-0001 and an older decision that holds for its row `older` until that is done.
    fn on_rows(rows: &[&str], older: &str) -> Said {
        let level = Level::Task {
            task: task("T-0001"),
            rows: vec![older.parse().expect("a row")],
        };
        let rows = rows.iter().map(|row| format!("T-0001/{row}"));
        let rows: Vec<_> = rows.map(|row| row.parse().expect("a row")).collect();
        let mut given = goes_by(first_difference(), "P-0002", false);
        for one in &mut given.otherwise {
            one.rows.clone_from(&rows);
        }
        Said::with_older(Reach::of(level, Ends::Rows).expect("a reach"), given)
    }

    /// The second person says whether P-0002 settles the first difference, or why they doubt it.
    fn seconds(&self, doubt: Option<&str>) {
        self.page.fits(&Fits {
            difference: first_difference(),
            decision: "P-0002".parse().expect("a decision"),
            doubt: doubt.map(str::to_owned),
            by: "dry-manager".to_owned(),
            at: no_word().at,
        });
    }

    /// The newest part of the general talk.
    fn general(&self) -> PartOf<Entry> {
        self.talk(Ask::default()).expect("a talk")
    }
}

/// An entry that the owner wrote.
trait OfTheOwner {
    /// Its text and the ids of its decisions.
    fn heard(&self) -> (&str, Vec<String>);
}

impl OfTheOwner for Entry {
    fn heard(&self) -> (&str, Vec<String>) {
        let (What::Word { text, settled, .. } | What::Said { text, settled, .. }) =
            &self.what
        else {
            panic!("the owner said {self:?}")
        };
        (
            text.as_str(),
            settled
                .iter()
                .map(|settled| settled.id.to_string())
                .collect(),
        )
    }
}

/// A part of a talk that the owner alone wrote.
trait Texts {
    /// The text of each entry.
    fn texts(&self) -> Vec<&str>;
}

impl Texts for PartOf<Entry> {
    fn texts(&self) -> Vec<&str> {
        self.entries.iter().map(|entry| entry.heard().0).collect()
    }
}

fn asked(member: &str) -> WordReader {
    WordReader {
        member: Some(member.parse().expect("a name")),
        asked: true,
        read: false,
        until: None,
    }
}

/// Break: leave the followers of the list untold, so an open page shows the item as open until something else happens.
#[test]
fn what_the_owner_says_to_an_item_moves_the_list() {
    let said = Said::open();
    said.mail
        .room
        .add(vec![Record::Awaited(question())])
        .expect("an item of the list");
    let (item, mark, text) = (1, said.mark(1), "Blue".to_owned());
    let words = [
        Word::AskBack {
            item,
            mark: mark.clone(),
            text: text.clone(),
        },
        Word::Answer { item, mark, text },
    ];
    for (n, word) in (1..).zip(words) {
        let form = Form {
            form: format!("{n:032x}").parse().expect("a form's number"),
            mark: said
                .mail
                .words
                .ask(word.clone(), &[])
                .expect("a sentence")
                .mark,
            files: Vec::new(),
            word,
        };
        let came = Came {
            browser: "browser",
            way: Way::Inside,
        };
        let answer = said.mail.say(came, &form);
        assert!(matches!(answer, Worded::Said { .. }), "{answer:?}");
        assert_eq!(said.mail.room.moves(Part::Answers), n);
    }
}

/// Break: leave the question out of the item that the page marks, or say of none that it is one.
#[test]
fn what_the_page_marks_can_be_answered_and_asked_back() {
    let words = [
        ("yes", false, "yes: the first opens"),
        (
            "Blue, but only on Monday.",
            false,
            "Blue, but only on Monday.",
        ),
        ("Which blue?", true, "Which blue?"),
    ];
    for (text, back, heard) in words {
        let ends = text == "yes";
        for asked in [true, false] {
            let said = Said::open();
            match asked {
                true => said.asks(question()),
                false => said
                    .mail
                    .room
                    .add(vec![Record::Awaited(question())])
                    .expect("an item of the list"),
            }
            let shown = said.item(1);
            assert_eq!(
                shown.question, asked,
                "the page says whether the answer ends it"
            );
            let (item, mark, text) = (1, shown.mark, text.to_owned());
            let word = match back {
                true => Word::AskBack { item, mark, text },
                false => Word::Answer { item, mark, text },
            };
            let form = Form {
                form: format!("{:032x}", 1).parse().expect("a form's number"),
                mark: said
                    .mail
                    .words
                    .ask(word.clone(), &[])
                    .expect("the page's own mark")
                    .mark,
                files: Vec::new(),
                word,
            };
            let came = Came {
                browser: "browser",
                way: Way::Inside,
            };
            let answer = said.mail.say(came, &form);
            assert!(
                matches!(answer, Worded::Said { .. }),
                "{heard}, {asked}: {answer:?}"
            );
            let told: Vec<String> = said.mail.room.read(|mailroom| {
                let unread = mailroom.inbox(DEV).unread();
                unread.map(|sent| sent.text.clone()).collect()
            });
            // Whoever asked hears it. An item without a question gives its answer to who waits for it, and all else to
            // the manager alone.
            match asked {
                true => assert!(
                    told.iter().any(|text| text.contains(heard)),
                    "{heard}: {told:?}"
                ),
                false => assert_eq!(told.is_empty(), !ends, "{heard}: {told:?}"),
            }
        }
    }
}

/// Break: put a decision at a saying of another day that holds its words, at the first of its day before the one of its
/// moment, or leave out one that no saying holds.
#[test]
fn a_decision_stands_at_the_words_of_its_moment_or_brings_them() {
    let said = Said::open();
    let lines = [
        "# T-0001\n".to_owned(),
        saying("2026-12-16T08:00Z", "Yes, red."),
        saying("2026-12-16T09:00Z", "Tin wheels."),
        saying("2026-12-17T08:00Z", "Yes, red."),
        saying("2026-12-17T09:30Z", "Yes,  red. And big."),
        saying("2026-12-18", "Ring the bell."),
    ];
    said.page.write("T-0001", "intake.md", &lines.concat());
    let elsewhere = |said: &str, settles: &str| Draft {
        said: said.parse().expect("a time"),
        words: "Tin\nwheels.".into(),
        settles: settles.into(),
        ..cart()
    };
    let other = Draft {
        task: Some("T-0008".into()),
        ..cart()
    };
    said.page.says([
        cart(),
        elsewhere("2026-12-17T10:00Z", "The wheels are of tin."),
        elsewhere("2026-12-17T10:00Z", "The cart has wheels."),
        other,
    ]);

    let talk = said.of("T-0001");

    let heard: Vec<_> = talk.entries.iter().map(OfTheOwner::heard).collect();
    let none = Vec::<String>::new;
    assert_eq!(
        heard,
        [
            ("Ring the bell.", none()),
            (
                "Tin\nwheels.",
                vec!["P-0002".to_owned(), "P-0003".to_owned()]
            ),
            ("Yes,  red. And big.", vec!["P-0001".to_owned()]),
            ("Yes, red.", none()),
            ("Tin wheels.", none()),
            ("Yes, red.", none()),
        ]
    );
    let when: Vec<_> = talk.entries[..2]
        .iter()
        .map(|entry| (entry.day.to_string(), entry.at.map(|at| at.to_string())))
        .collect();
    assert_eq!(
        when,
        [
            ("2026-12-18".to_owned(), None),
            (
                "2026-12-17".to_owned(),
                Some("2026-12-17T10:00:00+00:00".to_owned())
            ),
        ]
    );
    assert_eq!((talk.next, talk.hidden), (None, 0));
}

/// Breaks: leave out a sentence that got no work, or why; or show one that a further decision takes as one without work.
#[test]
fn a_decision_names_the_sentences_that_get_no_work() {
    let said = Said::open();
    let intake = saying("2026-12-17T09:30Z", "Yes, red. Thanks. And big.");
    said.page.write("T-0001", "intake.md", &intake);
    said.page.says([cart()]);
    let placed = [
        ("Yes, red.", Place::Settled),
        ("Thanks.", Place::NoWish),
        ("And big.", Place::Follows),
    ];
    let places = placed.map(|(sentence, place)| Placed {
        sentence: sentence.to_owned(),
        place,
        left: vec![sentence.to_owned()],
    });
    said.page.word(WordGiven {
        places: places.into(),
        ..no_word()
    });

    let talk = said.of("T-0001");

    let Some(What::Said { settled, .. }) = talk.entries.last().map(|entry| &entry.what)
    else {
        panic!("a saying")
    };
    let [Settled { without_work, .. }] = &settled[..] else {
        panic!("one decision")
    };
    let without: Vec<_> = without_work
        .iter()
        .map(|one| (one.text.as_str(), one.why))
        .collect();
    assert_eq!(
        without,
        [("Yes, red.", NoWork::Settled), ("Thanks.", NoWork::NoWish)]
    );
}

fn first_difference() -> DifferenceId {
    "P-0001/d1".parse().expect("a difference")
}

/// What the owner said a day before [`cart`].
fn dark() -> Draft {
    Draft {
        said: "2026-12-16T09:30Z".parse().expect("a time"),
        words: "Dark red will do.".to_owned(),
        ..cart()
    }
}

/// The word that `id` goes by what the decision `by` says; `not_built` for a sentence that gets no work.
fn goes_by(id: DifferenceId, by: &str, not_built: bool) -> WordGiven {
    WordGiven {
        places: vec![Placed {
            sentence: "Yes, red.".to_owned(),
            place: match not_built {
                true => Place::NotBuilt(id),
                false => Place::NoWish,
            },
            left: vec!["Yes, red.".to_owned()],
        }],
        otherwise: vec![Difference {
            id,
            on: On::Sentence("Yes, red.".to_owned()),
            instead: Instead {
                proposed: "dark red".to_owned(),
                why: "the light one is out".to_owned(),
            },
            rows: Vec::new(),
            not_built,
            finding: None,
            by: Some(
                format!("{by}=Dark red will do; fits: the same cart")
                    .parse()
                    .expect("one"),
            ),
        }],
        ..no_word()
    }
}

/// Breaks: leave out of a task's chat what older words settled, either of both texts, the question before the older one or who
/// confirmed it; go on showing it once its sentence has another place; or show the words without a question that the page keeps.
#[test]
fn a_decision_shows_what_older_words_settle() {
    let said = Said::open();
    let intake = saying("2026-12-17T09:30Z", "Yes, red.");
    said.page.write("T-0001", "intake.md", &intake);
    let older = |asked_for: Option<&str>| Draft {
        question: Some(OwnerAsked {
            item: None,
            task: asked_for.map(|task| task.parse().expect("a task")),
            text: "May it be dark?".to_owned(),
            kept: Vec::new(),
        }),
        ..dark()
    };
    said.page.says([cart(), older(None)]);
    let id = first_difference();
    said.page.word(goes_by(id, "P-0002", true));
    said.seconds(None);

    let one = said.one_by_older();
    assert_eq!(
        [&one.newer, &one.instead, &one.words, &one.fits].map(|line| line.as_str()),
        ["Yes, red.", "dark red", "Dark red will do", "the same cart"]
    );
    let question = one.question.as_ref().map(|line| line.as_str());
    assert_eq!(question, Some("May it be dark?"));
    assert!(one.by.is_some() && one.doubt.is_none());

    said.page.word(WordGiven {
        otherwise: Vec::new(),
        ..goes_by(id, "P-0002", false)
    });
    assert_eq!(said.by_older(), [], "its sentence has another place");
    said.page.says([older(Some("T-0008"))]);
    let of_other = "P-0001/d2".parse().expect("a difference");
    said.page.word(goes_by(of_other, "P-0003", true));
    assert_eq!(said.by_older(), [], "the page names no such task");
}

/// Break: tell how it stands by whether the page shows a doubt.
#[test]
fn a_doubt_that_the_page_may_not_show_is_no_confirmation() {
    let said = Said::with_older(company(), goes_by(first_difference(), "P-0002", true));
    assert_eq!(said.one_by_older().stands, Some(OlderStands::Unconfirmed));

    said.seconds(Some("that was for T-0008"));

    let one = said.one_by_older();
    assert!(one.by.is_some() && one.doubt.is_none(), "{one:?}");
    assert_eq!(one.stands, Some(OlderStands::Unsettled));
}

/// Break: go on by what the second person said once the older decision is over.
#[test]
fn a_replaced_older_decision_settles_nothing_any_more() {
    let said = Said::with_older(company(), goes_by(first_difference(), "P-0002", true));
    said.seconds(None);
    assert_eq!(said.one_by_older().stands, Some(OlderStands::Settled));

    said.page.says([Draft {
        said: "2026-12-18T09:30Z".parse().expect("a time"),
        words: "No dark red.".to_owned(),
        supersedes: Some("P-0002".parse().expect("a decision")),
        reach: Some(company()),
        ..cart()
    }]);

    assert_eq!(said.one_by_older().stands, Some(OlderStands::Unsettled));
}

/// Breaks: say that the owner is asked before they are, or after they answered; or take a no for a yes.
#[test]
fn a_doubted_difference_stands_as_the_owner_answers() {
    for (words, stands) in [("yes", OlderStands::Agreed), ("no", OlderStands::Refused)] {
        let id = first_difference();
        let said = Said::with_older(company(), goes_by(id, "P-0002", true));
        said.seconds(Some("that was another cart"));
        assert_eq!(said.one_by_older().stands, Some(OlderStands::Unsettled));
        said.asks_about(Some(id), None, question());
        assert_eq!(said.one_by_older().stands, Some(OlderStands::Waits));

        let ended = Ended {
            id: "Q-0001".parse().expect("a question"),
            by: "W-0001".to_owned(),
            at: at(30),
            how: How::Answered {
                words: words.to_owned(),
                struck: Vec::new(),
            },
            item: None,
        };
        let ended = vec![Record::QuestionEnded(ended)];
        said.mail.room.add(ended).expect("an answer");

        let one = said.one_by_older();
        assert!(one.doubt.is_some(), "{one:?}");
        assert_eq!(one.stands, Some(stands), "{words}");
    }
}

/// Breaks: hold an older decision for one row against the whole order once the row is done; end it with that row for what was settled; or
/// say how a difference stands while a plan does not read.
#[test]
fn a_difference_on_a_row_stands_by_that_row_also_once_it_is_done() {
    let said = Said::on_rows(&["Cart"], "Cart");
    said.seconds(None);

    for state in ["open", "done"] {
        let cart = format!("Cart | dev-1 | {state}");
        let rows = plan(&[&cart, "Till | dev-1 | open"]);
        said.page.write("T-0001", "plan.md", &rows);
        let stands = said.one_by_older().stands;
        assert_eq!(stands, Some(OlderStands::Settled), "{state}");
    }

    let path = said.page.home.path().join("tasks/T-0001/plan.md");
    std::fs::remove_file(&path).expect("a plan");
    std::os::unix::fs::symlink("plan.md", path).expect("a link to itself");
    assert_eq!(said.one_by_older().stands, None);
}

/// Breaks: hold an older decision against a row that is done while an open one waits for it, or once none does.
#[test]
fn a_difference_stands_by_its_open_rows_while_one_is_left() {
    let said = Said::on_rows(&["Cart", "Till"], "Till");
    said.seconds(None);

    for (cart, till, stands) in [
        ("done", "open", OlderStands::Settled),
        ("open", "done", OlderStands::Unsettled),
        ("done", "done", OlderStands::Settled),
    ] {
        let rows = [("Cart", cart), ("Till", till)];
        let rows = rows.map(|(row, state)| format!("{row} | dev-1 | {state}"));
        let rows = plan(&[&rows[0], &rows[1]]);
        said.page.write("T-0001", "plan.md", &rows);
        assert_eq!(said.one_by_older().stands, Some(stands), "{rows}");
    }
}

/// Break: show a decision that was replaced as one that holds, or one whose replacement the page may not show.
#[test]
fn a_replaced_decision_names_the_one_that_replaced_it() {
    let said = Said::open();
    said.page.write(
        "T-0001",
        "intake.md",
        &saying("2026-12-17T09:30Z", "Yes, red."),
    );
    let again = |supersedes: &str, words: &str| Draft {
        supersedes: Some(supersedes.parse().expect("a decision")),
        words: words.into(),
        said: "2026-12-18T09:30Z".parse().expect("a time"),
        ..cart()
    };
    said.page.says([cart()]);
    said.page.says([again("P-0001", "No, blue.")]);

    let settled = |talk: PartOf<Entry>| {
        let Some(What::Said { settled, .. }) =
            talk.entries.last().map(|entry| entry.what.clone())
        else {
            panic!("a saying")
        };
        settled
    };
    let [
        Settled {
            id, replaced_by, ..
        },
    ] = &settled(said.of("T-0001"))[..]
    else {
        panic!("one decision")
    };
    assert_eq!(
        (id.to_string().as_str(), replaced_by.map(|id| id.number())),
        ("P-0001", Some(2))
    );

    said.page.says([again("P-0002", "As T-0008 does.")]);
    let talk = said.of("T-0001");
    assert_eq!((talk.texts(), talk.hidden), (vec!["Yes, red."], 2));
    let [Settled { replaced_by, .. }] = &settled(talk)[..] else {
        panic!("one decision")
    };
    assert_eq!(replaced_by.map(|id| id.number()), Some(2));
}

/// Break: judge the task alone, judge the words without their line, cut a name out of a saying, or show the words that a
/// held decision stands on.
#[test]
fn a_saying_that_names_a_held_task_or_a_person_is_counted_alone() {
    let said = Said::open();
    let lines = [
        saying("2026-12-17T08:00Z", "Do as T-0008 does. Then rest."),
        saying("2026-12-17T08:01Z", "Asked by @some_body. Say yes."),
        saying("2026-12-17T08:02Z, on T-0008", "Go on."),
        saying("2026-12-17T09:30Z", "Yes, red."),
        saying("2026-12-17T09:40Z", "Go on."),
    ];
    said.page.write("T-0001", "intake.md", &lines.concat());
    said.page.says([Draft {
        settles: "The cart is red, as in T-0008.".into(),
        ..cart()
    }]);
    let talk = said.of("T-0001");
    assert_eq!((talk.texts(), talk.hidden), (vec!["Go on."], 4));
}

/// Breaks: answer the whole talk, or the comments without what came back; leave the row off a comment, and the whole talk
/// does not say where it stands; or answer a row of no task with the general talk.
#[test]
fn the_talk_at_a_row_is_its_comments_and_their_answers() {
    let said = Said::open();
    let comment = |n, row: Option<&str>, text: &str| {
        said.say(
            n,
            Word::About {
                task: task("T-0001"),
                row: row.map(|row| row.parse().expect("a row")),
                text: text.to_owned(),
            },
        )
    };
    comment(1, None, "how far is it?");
    let oven = comment(2, Some("Oven"), "is it off?");
    comment(3, Some("Door"), "is it shut?");
    said.answer(oven, "M-0002".parse().expect("an id"), "It is.");
    let at_oven = |task| Ask {
        task,
        row: Some("Oven".parse().expect("a row")),
        before: None,
        said: None,
    };
    let talk = said.talk(at_oven(Some(task("T-0001")))).expect("a talk");
    let [came, asked] = &talk.entries[..] else {
        panic!("a comment and its answer: {talk:?}")
    };
    assert!(
        matches!(&came.what, What::Answer { to, .. } if *to == oven),
        "{came:?}"
    );
    let What::Word { id, row, .. } = &asked.what else {
        panic!("a comment: {asked:?}")
    };
    assert_eq!(
        (*id, row.as_ref().map(ToString::to_string)),
        (oven, Some("Oven".to_owned()))
    );
    assert_eq!(said.of("T-0001").entries.len(), 4);
    said.talk(at_oven(None)).expect_err("a row of no task");
}

/// The end of `row`, given up where `dropped` says why.
pub(crate) fn finished(row: &str, dropped: Option<&str>) -> Body {
    let finished = Finished {
        row: row.to_owned(),
        dropped: dropped.map(str::to_owned),
        ..Finished::default()
    };
    finished.into()
}

impl Page {
    /// dev-1's request at `url`, for `rows`, merged at `second`.
    pub(crate) fn merged_for(&self, second: u32, url: &str, rows: [&str; 2]) {
        let [row, beside] = rows.map(str::to_owned);
        let named = PrRow {
            url: pull(url).into(),
            row,
            beside: vec![beside],
        };
        self.merges("T-0001", second, url);
        self.log("T-0001", second, DEV, named.into());
    }
}

/// Breaks: leave a question, the owner's answer to it, a note, a late answer, a merge or the end out of the row's talk; show
/// there what another row or the whole task has; or leave an entry's row out of the whole talk.
#[test]
fn the_talk_at_a_row_has_all_that_is_its_own() {
    let said = Said::open();
    let page = &said.page;
    let url = |number: u32| format!("https://github.com/acme/shop/pull/{number}");
    page.merges("T-0001", 50, &url(1));
    page.merged_for(60, &url(2), ["Oven", "Door"]);
    let told = |second, row: Option<&str>, late: Option<&str>| {
        let told = Told {
            text: format!("Note {second}."),
            files: Vec::new(),
            row: row.map(str::to_owned),
            late: late.map(|row| Late {
                row: row.to_owned(),
                part: TimePart::Work,
            }),
        };
        page.log("T-0001", second, DEV, told.into());
    };
    told(72, Some("Oven"), None);
    told(73, None, Some("Oven"));
    told(74, Some("Door"), None);
    told(75, None, None);
    page.log("T-0001", 80, DEV, finished("Oven", None));
    page.log("T-0001", 81, DEV, finished("Lamp", Some("no need")));
    said.asks_at(Some("Oven"), question());
    assert_eq!(said.item(1).row, Some("Oven".parse().expect("a row")));
    let blue = Word::Answer {
        item: 1,
        mark: said.mark(1),
        text: "Blue.".into(),
    };
    said.say(1, blue);

    let at = |row: Option<&str>| {
        let ask = Ask {
            task: Some(task("T-0001")),
            row: row.map(|row| row.parse().expect("a row")),
            ..Ask::default()
        };
        let mut short: Vec<String> = Vec::new();
        for Entry { what, .. } in said.talk(ask).expect("a talk").entries {
            let links = |prs: Vec<PullRequestRef>| {
                let numbers = prs.iter().map(|pr| format!("#{}", pr.number));
                numbers.collect::<Vec<_>>().join(" ")
            };
            let name =
                |row: Option<RowName>| row.map_or("-".into(), |row| row.to_string());
            short.push(match what {
                What::Word { text, row, .. } => {
                    format!("{} {}", name(row), text.as_str())
                }
                What::Note { text, row, .. } => {
                    format!("{} {}", name(row), text.expect("its text").as_str())
                }
                What::Question { n, row, .. } => format!("{} item {n}", name(row)),
                What::Merged { prs } => format!("merged {}", links(prs)),
                What::Ended { row, end, prs, .. } => {
                    format!("{row} {end:?} {}", links(prs))
                }
                What::Said { .. } | What::Answer { .. } => panic!("nobody said {what:?}"),
            });
        }
        short.sort();
        short
    };
    let oven = [
        "Oven Blue.",
        "Oven Done #2",
        "Oven Note 72.",
        "Oven Note 73.",
        "Oven item 1",
        "merged #2",
    ];
    assert_eq!(at(Some("Oven")), oven);
    assert_eq!(at(Some("Door")), ["Door Note 74.", "merged #2"]);
    assert_eq!(at(Some("Lamp")), ["Lamp Dropped "]);
    let others = ["- Note 75.", "Door Note 74.", "Lamp Dropped "];
    assert_eq!(
        at(None),
        [&others[..], &oven[..5], &["merged #1 #2"]].concat()
    );
}

/// A row has one end: that by which it stands ended now. Breaks: show the end of a row that is open again; move the end when
/// it is said twice; show the end of a row that the page never names; or call a row given up whose work goes on in others.
#[test]
fn a_row_that_is_open_again_has_no_end() {
    let said = Said::open();
    let page = &said.page;
    let ends = || {
        let talk = said.of("T-0001");
        let ends = talk.entries.into_iter().map(|entry| match entry.what {
            What::Ended { row, end, .. } => (row.to_string(), end, entry.at),
            what => panic!("an end: {what:?}"),
        });
        ends.collect::<Vec<_>>()
    };
    page.log("T-0001", 10, DEV, finished("Oven", None));
    page.log("T-0001", 20, DEV, finished("Oven", None));
    assert_eq!(ends(), [("Oven".to_owned(), End::Done, Some(at(10)))]);
    let open = RowOpened { row: "Oven".into() };
    page.log("T-0001", 30, DEV, open.into());
    assert_eq!(ends(), []);
    page.log("T-0001", 40, DEV, finished("Oven", Some("no need")));
    page.log("T-0001", 50, DEV, finished("T-0008-lamp", None));
    assert_eq!(ends(), [("Oven".to_owned(), End::Dropped, Some(at(40)))]);
    assert_eq!(said.of("T-0001").hidden, 1);

    let design = RowsDesigned {
        rows: vec!["Door".into(), "Lamp".into()],
        of: "Oven".into(),
        url: pull("https://github.com/acme/shop/pull/3"),
        commit: "c".repeat(40).parse().expect("a commit"),
    };
    page.log("T-0001", 60, DEV, design.into());
    let What::Ended { end, into, .. } = said.of("T-0001").entries.remove(0).what else {
        panic!("an end")
    };
    let into: Vec<String> = into.iter().map(ToString::to_string).collect();
    assert_eq!(
        (end, &into[..]),
        (End::Split, &["Door", "Lamp"].map(str::to_owned)[..])
    );
}

/// Break: name the parts of a part too, and the old end of a row changes once one of its parts is split.
#[test]
fn a_split_row_names_its_own_parts_alone() {
    let said = Said::open();
    let page = &said.page;
    let split = |second, of: &str, rows: [&str; 2], request: u32| {
        let url = format!("https://github.com/acme/shop/pull/{request}");
        let design = RowsDesigned {
            rows: rows.map(str::to_owned).into(),
            of: of.into(),
            url: pull(&url),
            commit: "c".repeat(40).parse().expect("a commit"),
        };
        page.log("T-0001", second, DEV, finished(of, Some("split")));
        page.log("T-0001", second + 1, DEV, design.into());
    };
    split(10, "Oven", ["Door", "Lamp"], 3);
    split(20, "Lamp", ["Bulb", "Cord"], 4);
    let ends = said.of("T-0001").entries.into_iter();
    let ends = ends.filter_map(|entry| match entry.what {
        What::Ended { row, into, .. } => Some((
            row.to_string(),
            into.iter().map(ToString::to_string).collect::<Vec<_>>(),
        )),
        _ => None,
    });
    let of =
        |row: &str, parts: [&str; 2]| (row.to_owned(), parts.map(str::to_owned).to_vec());
    assert_eq!(
        ends.collect::<Vec<_>>(),
        [of("Lamp", ["Bulb", "Cord"]), of("Oven", ["Door", "Lamp"])]
    );
}

/// Break: say that the page may not show the task, or ask nothing about it.
#[test]
fn a_held_task_is_refused_like_none() {
    let said = Said::open();
    let refused = |id: &str| {
        let ask = Ask {
            task: Some(task(id)),
            row: None,
            before: None,
            said: None,
        };
        said.talk(ask)
            .expect_err("no such task")
            .to_string()
            .replace(id, "T-0000")
    };
    assert_eq!(refused("T-0008"), refused("T-0009"));
}

/// Break: answer the oldest ones, start the next part at the last entry shown, or leave `next` at one when nothing is
/// left.
#[test]
fn a_long_talk_comes_in_parts_the_newest_first() {
    let said = Said::open();
    let lines: String = (0..=TalkRoute::MOST)
        .map(|n| saying("2026-12-17T09:30Z", &format!("line {n}")))
        .collect();
    said.page.write("T-0001", "intake.md", &lines);
    let first = said.of("T-0001");
    assert_eq!(first.entries.len(), TalkRoute::MOST);
    assert_eq!(first.texts()[0], format!("line {}", TalkRoute::MOST));
    let place = first.next.expect("a next part").to_string();
    let rest = said.talk(Ask {
        task: Some(task("T-0001")),
        row: None,
        before: Some(place.parse().expect("a place")),
        said: None,
    });
    let rest = rest.expect("a talk");
    assert_eq!((rest.texts(), &rest.next), (vec!["line 0"], &None));
}

/// The message `n` of the owner's in the manager's chat, half a minute after the one before.
fn message(n: usize, text: &str) -> Message {
    let (minute, second) = (n / 2, n % 2 * 30);
    Message {
        id: format!("0a1b2c3d-0000-4000-8000-{n:012}")
            .parse()
            .expect("an id"),
        session: "5e6f7a8b-9c0d-4e1f-8a2b-3c4d5e6f7a8b".to_owned(),
        at: format!("2026-12-17T09:{minute:02}:{second:02}+00:00")
            .parse()
            .expect("a moment"),
        text: text.to_owned(),
        kept: Vec::new(),
    }
}

impl Said {
    /// Keeps `messages` in the decisions log and records a decision of T-0001 on each that cites its first sentence from `source`.
    fn hears(&self, messages: &[Message], source: &str) {
        self.page.says(messages.iter().map(|message| {
            Draft {
                source: source.parse().expect("a source"),
                said: message.at.into(),
                words: message
                    .text
                    .split_inclusive('.')
                    .next()
                    .expect("a sentence")
                    .to_owned(),
                message: Some(message.id.clone()),
                question: None,
                ..cart()
            }
        }));
        let log = self.page.home.path().join("tasks/decisions/events.jsonl");
        let mut text = std::fs::read_to_string(&log).expect("the log");
        let ledger: Ledger = text.parse().expect("the log");
        for line in messages.iter().filter_map(|message| ledger.keep(message)) {
            text += &format!("{}\n", line.line().expect("a line"));
        }
        std::fs::write(log, text).expect("the log");
    }

    /// The part of the talk of T-0001 that holds the saying `id`.
    fn around(&self, id: &str) -> Result<PartOf<Entry>, Refusal> {
        self.talk(Ask {
            task: Some(task("T-0001")),
            said: Some(id.parse().expect("an id of a saying")),
            ..Ask::default()
        })
    }
}

/// Breaks: show the copied line beside the message, or the cited part alone; leave out the id that a link names; or take another
/// line with the same words for its copy.
#[test]
fn a_message_stands_whole_in_place_of_its_copy() {
    let said = Said::open();
    said.page.write(
        "T-0001",
        "intake.md",
        &[
            saying("2026-12-17T09:00Z", "Paint it red."),
            saying("2026-12-17T08:00Z", "Paint it red."),
        ]
        .concat(),
    );
    let heard = message(0, "Paint it red. By Monday.");
    said.hears(slice::from_ref(&heard), ".tasks/T-0001/intake.md:1");
    let talk = said.of("T-0001");
    let [entry, other] = &talk.entries[..] else {
        panic!("two entries in {talk:?}")
    };
    assert_eq!(other.heard(), ("Paint it red.", Vec::new()));
    let What::Said {
        message,
        text,
        settled,
    } = &entry.what
    else {
        panic!("a message in {entry:?}")
    };
    assert_eq!(
        (message.as_ref(), text.as_str()),
        (Some(&heard.id), "Paint it red. By Monday.")
    );
    assert_eq!(settled.len(), 1);
}

/// Breaks: open a link to the message of a copied decision nowhere before the log keeps the message, or show as whole what is a
/// copy.
#[test]
fn a_link_to_a_message_that_is_not_kept_opens_its_copy() {
    let said = Said::open();
    said.page.write(
        "T-0001",
        "intake.md",
        &saying("2026-12-17T09:00Z", "Paint it red."),
    );
    let heard = message(0, "Paint it red. By Monday.");
    said.page.says([Draft {
        source: ".tasks/T-0001/intake.md:1".parse().expect("a source"),
        said: heard.at.into(),
        words: "Paint it red.".to_owned(),
        message: None,
        ..cart()
    }]);
    let log = said.page.home.path().join("tasks/decisions/events.jsonl");
    let mut text = std::fs::read_to_string(&log).expect("the log");
    let ledger: Ledger = text.parse().expect("the log");
    let signature = Signature {
        by: "manager",
        at: heard.at,
    };
    let copied = ledger.copied()[0].id;
    let tie = Tie::of(&heard, &["Paint it red.".to_owned()]);
    let line = ledger.tie(copied, tie, signature).expect("a copy");
    text += &format!("{}\n", line.line().expect("a line"));
    std::fs::write(log, text).expect("the log");

    let part = said.around(&heard.id.to_string()).expect("its copy");
    assert_eq!(part.texts(), ["Paint it red."]);
}

/// Breaks: start the part at the saying, so that nothing said after it shows; answer the newest part in place of an unknown id;
/// show the text of one that the page may not show; or mark for the owner what a message says of a task that stays with its
/// members.
#[test]
fn a_link_opens_the_part_around_its_saying() {
    let said = Said::open();
    let mut messages: Vec<Message> = (0..TalkRoute::MOST * 2)
        .map(|n| message(n, &format!("Line {n}.")))
        .collect();
    messages[10].text = "Line 10. T-0008 is ready.".to_owned();
    messages[12].text = "Line 12. The tea is hot.".to_owned();
    messages[12].kept = vec![Kept {
        task: task("T-0009"),
        words: "The tea is hot.".to_owned(),
    }];
    said.hears(&messages, "chat:1");
    let around = |n: usize| said.around(&messages[n].id.to_string()).expect("a part");

    let part = around(30);
    let at = part
        .texts()
        .iter()
        .position(|text| *text == "Line 30.")
        .expect("the saying");
    assert_eq!(
        (at, part.entries.len()),
        (TalkRoute::MOST / 2, TalkRoute::MOST)
    );
    assert_eq!(around(99).texts()[0], "Line 99.");

    let hidden = around(10);
    let texts = hidden.texts();
    let lacks = |n: &usize| {
        !texts
            .iter()
            .any(|text| text.starts_with(&format!("Line {n}.")))
    };
    let missing: Vec<usize> = (0..30).filter(lacks).collect();
    // The page's list names a task that the one speaks of, and the decision on the other.
    assert_eq!((missing, hidden.hidden), (vec![10, 11], 2), "{texts:?}");
    assert!(texts.contains(&"Line 12. The tea is hot."), "{texts:?}");

    let word = said.write(1, "is the oven off?");
    for unknown in [
        message(TalkRoute::MOST * 2 + 1, "").id.to_string(),
        word.to_string(),
    ] {
        let refused = said
            .around(&unknown)
            .expect_err("another talk's")
            .to_string();
        assert!(refused.contains(&unknown), "{refused}");
    }
}

/// Breaks: refuse the link of a word that another talk holds, where a decision of this task was recorded from it.
#[test]
fn a_link_opens_a_word_of_another_talk_by_its_decision() {
    let said = Said::open();
    let word = said.write(1, "Yes, red.");
    assert_eq!(said.general().entries.len(), 1);
    said.page.write(
        "T-0001",
        "intake.md",
        &saying("2026-12-17T09:30Z", "Yes, red."),
    );
    said.page.says([Draft {
        source: word.into(),
        word: Some(Spoken {
            id: word,
            sentence: "To dev-1: Yes, red.".into(),
            way: Way::Inside,
        }),
        ..cart()
    }]);
    let part = said.around(&word.to_string()).expect("its decision");
    assert!(part.texts().contains(&"Yes, red."), "{part:?}");
}

/// Break: answer the copy as read once the member read its own message, leave the answer out, or show no more what a parked ask
/// waits for.
#[test]
fn a_word_shows_who_got_it_who_read_it_and_what_came_back() {
    let said = Said::open();
    let id = said.write(1, "is the oven off?");
    let word = || {
        let talk = said.general();
        let Some(What::Word {
            id, text, readers, ..
        }) = talk.entries.last().map(|entry| entry.what.clone())
        else {
            panic!("a word in {talk:?}")
        };
        (id, text.as_str().to_owned(), readers)
    };
    assert_eq!(word(), (id, "is the oven off?".to_owned(), Vec::new()));

    said.mail.deliver().expect("it goes");
    let manager = word().2.pop().expect("the manager's copy");
    assert!(!manager.asked && !manager.read, "{manager:?}");
    assert_eq!(word().2, [asked("dev-1"), manager.clone()]);

    let item = said.unread()[0];
    said.mail
        .room
        .mark_read(DEV, &[item], at(30))
        .expect("a read");
    assert_eq!(
        word().2,
        [
            WordReader {
                read: true,
                ..asked("dev-1")
            },
            manager
        ]
    );

    let until = |until: Until| {
        let parked = Parked {
            id: item,
            by: DEV.to_owned(),
            at: at(40),
            until,
            reason: "It bakes.".into(),
        };
        said.mail.room.add(vec![parked.into()]).expect("a park");
        word().2[0]
            .until
            .as_ref()
            .map(|line| line.as_str().to_owned())
    };
    assert_eq!(
        until("run 128".parse().expect("a run")).as_deref(),
        Some("run 128")
    );
    let past = "2099-01-01T00:00:00+00:00".to_owned();
    assert_eq!(until(past.try_into().expect("a line of the log")), None);

    said.answer(id, item, "It is.\nAnd it is clean.");
    let talk = said.general();
    let What::Answer { to, by, text, .. } = &talk.entries[0].what else {
        panic!("an answer in {talk:?}")
    };
    assert_eq!(
        (*to, by.as_ref().map(MemberName::as_str)),
        (id, Some("dev-1"))
    );
    let text = text.as_ref().map(|text| text.as_str());
    assert_eq!(text, Some("It is.\nAnd it is clean."));
}

/// Break: show the member who passed an ask on as the one who holds it.
#[test]
fn an_ask_that_was_passed_on_shows_who_holds_it_now() {
    let said = Said::open();
    said.page.log(
        "T-0001",
        1,
        "local_manager",
        assigned("reviewer", "local_two", "rev-2"),
    );
    said.write(1, "is the oven off?");
    said.mail.deliver().expect("it goes");
    let ask = said.unread()[0];
    said.mail
        .room
        .mark_read(DEV, &[ask], at(30))
        .expect("a read");
    said.sends(said.on(ask, "local_two", "Is it?"));

    let talk = said.general();
    let What::Word { readers, .. } = &talk.entries[0].what else {
        panic!("a word in {talk:?}")
    };
    assert_eq!(readers[0], asked("rev-2"));
}

/// A word says who has it until the answer is there: the furthest of those it asks, not the manager with the copy, and at
/// work only while the turn lasts in which the member read it. Breaks: leave out the turn's start, and a member in a later
/// turn is still at work on it; show it once it is answered.
#[test]
fn a_word_says_how_far_it_is_until_it_is_answered() {
    let mut said = Said::open();
    said.page.log(
        "T-0001",
        1,
        "local_manager",
        assigned("reviewer", "local_two", "rev-2"),
    );
    let id = said.write(1, "is the oven off?");
    let stands = |said: &Said| {
        let talk = said.general();
        let Some(What::Word { stands, .. }) =
            talk.entries.last().map(|entry| entry.what.clone())
        else {
            panic!("a word in {talk:?}")
        };
        stands
    };
    let name = |name: &str| Some(name.parse::<MemberName>().expect("a name"));
    assert!(matches!(stands(&said), Some(Stands::Unsent { .. })));

    said.mail.deliver().expect("it goes");
    let sent = |member: &str| matches!(stands(&said), Some(Stands::Sent { to, .. }) if to == name(member));
    assert!(sent("dev-1"));

    let ask = said.unread()[0];
    said.mail
        .room
        .mark_read(DEV, &[ask], at(30))
        .expect("a read");
    let working = |since: u32| StaffRow {
        session: DEV.into(),
        state: Presence::Working,
        since: Some(at(since)),
        ..row("dev-1", "developer")
    };
    let screen = said.page.days.screens.screen().expect("a judge");
    let (by, role) = (name("dev-1"), Line::of("developer", &screen, &[]).ok());
    let since = at(30);
    let taken = Stands::Taken {
        by: by.clone(),
        role: role.clone(),
        since: Some(since),
    };
    said.at_work = Staff(vec![working(30)]);
    assert_eq!(stands(&said), Some(Stands::Writing { by, role, since }));
    said.at_work = Staff(vec![working(31)]);
    assert_eq!(stands(&said), Some(taken.clone()));
    said.at_work.0[0].state = Presence::Idle;
    said.at_work.0[0].since = Some(at(20));
    assert_eq!(stands(&said), Some(taken));

    said.sends(said.on(ask, "local_two", "Is it?"));
    assert!(
        matches!(stands(&said), Some(Stands::Sent { to, .. }) if to == name("rev-2"))
    );

    said.answer(id, ask, "It is.");
    assert_eq!(stands(&said), None);
}

/// Break: drop an answer the page may not show, and the owner waits for one that came, or show one to a held word.
#[test]
fn what_the_page_never_shows_is_counted_or_empty() {
    let said = Said::open();
    let held = said.write(1, "go on with T-0008");
    let shown = said.write(2, "go on");
    said.mail.deliver().expect("it goes");
    let items = said.unread();
    said.answer(shown, items[1], "after T-0008");
    said.answer(held, items[0], "Done.");
    let talk = said.general();
    assert_eq!((talk.entries.len(), talk.hidden), (2, 2));
    assert!(
        matches!(&talk.entries[0].what, What::Answer { to, text: None, .. } if *to == shown)
    );
}

/// Breaks: leave the files out of the answer; judge a file's name by nothing; or show the files of a text that is held.
#[test]
fn an_answer_and_a_note_show_their_files_as_they_show_their_text() {
    let said = Said::open();
    let word = said.write(1, "how does it look?");
    said.mail.deliver().expect("it goes");
    let item = said.unread()[0];
    let file = |name: &str| Attached {
        sum: "a".repeat(64).parse().expect("a sum"),
        name: name.to_owned().into(),
        kind: FileKind::Png,
        size: 8,
    };
    let sends = |text: &str| {
        said.sends(Sent {
            answer: true,
            address: "owner".to_owned(),
            files: vec![file("oven.png"), file("T-0008.png")],
            ..said.on(item, &word.to_string(), text)
        });
        match said.general().entries.remove(0).what {
            What::Answer { files, .. } => files,
            what => panic!("an answer: {what:?}"),
        }
    };
    assert_eq!(sends("Like this."), [file("oven.png")]);
    assert_eq!(sends("Like this, after T-0008."), []);
    let notes = |second, text: &str| {
        let told = Told {
            text: text.into(),
            files: vec![file("oven.png"), file("T-0008.png")],
            row: None,
            late: None,
        };
        said.page.log("T-0001", second, "local_dev", told.into());
        match said.of("T-0001").entries.remove(0).what {
            What::Note { files, .. } => files,
            what => panic!("a note: {what:?}"),
        }
    };
    assert_eq!(notes(50, "The oven is in."), [file("oven.png")]);
    assert_eq!(notes(51, "The oven is in, after T-0008."), []);
}

/// A note's answer to why a row's time ran out names its row as the page names every other. Break: hand the row's name on
/// as written, so one that names what the page never shows stands in the talk.
#[test]
fn a_late_note_names_its_row_only_where_the_page_may_show_it() {
    let said = Said::open();
    let late = |second, row: &str| {
        let told = Told {
            text: "Reviews came late.".into(),
            files: Vec::new(),
            row: None,
            late: Some(Late {
                row: row.to_owned(),
                part: TimePart::Reviews,
            }),
        };
        said.page.log("T-0001", second, "local_dev", told.into());
        match said.of("T-0001").entries.remove(0).what {
            What::Note { late, text, .. } => (
                late.map(|LateRow { row, part }| (row.to_string(), part)),
                text.is_some(),
            ),
            what => panic!("a note: {what:?}"),
        }
    };
    assert_eq!(
        late(50, "Oven"),
        (Some(("Oven".to_owned(), TimePart::Reviews)), true)
    );
    assert_eq!(late(51, "T-0008-lamp"), (None, true));
}

/// Break: put a word in the general talk that is about a task or changes one, answers an item of one or asks back about it, on
/// the list or off it, or takes such a word back, or leave the decision on it at a saying with the same words.
#[test]
fn a_word_stands_in_the_talk_of_its_task_with_its_decision() {
    let said = Said::open();
    let pause = Word::Pause {
        task: task("T-0001"),
        on: true,
    };
    let paused = said.say(1, pause);
    said.say(2, Word::Undo { word: paused });
    let typed = said.write(3, "Yes, red.");
    said.mail
        .room
        .add(vec![Record::Awaited(question())])
        .expect("an item of the list");
    let mark = said.mark(1);
    let back = Word::AskBack {
        item: 1,
        mark: mark.clone(),
        text: "Which blue?".into(),
    };
    said.say(4, back);
    let blue = Word::Answer {
        item: 1,
        mark,
        text: "Blue.".into(),
    };
    said.say(5, blue);
    let about = Word::About {
        task: task("T-0001"),
        row: None,
        text: "Is it dry?".into(),
    };
    said.say(6, about);
    said.page.write(
        "T-0001",
        "intake.md",
        &saying("2026-12-17T09:30Z", "Yes, red."),
    );
    said.page.says([Draft {
        word: Some(Spoken {
            id: typed,
            sentence: "To dev-1: Yes, red.".into(),
            way: Way::Inside,
        }),
        ..cart()
    }]);

    let ids = |talk: &PartOf<Entry>| -> Vec<u32> {
        let word = |entry: &Entry| match &entry.what {
            What::Word { id, .. } => Some(id.number()),
            What::Said { .. }
            | What::Answer { .. }
            | What::Note { .. }
            | What::Question { .. }
            | What::Merged { .. }
            | What::Ended { .. } => None,
        };
        talk.entries.iter().filter_map(word).collect()
    };
    assert_eq!(ids(&said.of("T-0001")), [6, 5, 4, 2, 1]);
    let done = AwaitedDone {
        n: 1,
        at: at(30),
        ending: Ending::Removed("local_manager".into()),
    };
    said.mail
        .room
        .add(vec![Record::AwaitedDone(done)])
        .expect("the item's end");
    assert_eq!(ids(&said.of("T-0001")), [6, 5, 4, 2, 1], "off the list");
    let general = said.general();
    assert_eq!(ids(&general), [3]);
    assert_eq!(
        general.entries[0].heard(),
        ("Yes, red.", vec!["P-0001".to_owned()])
    );
}

/// Breaks: look for the mail of a piece by its whole key, and a comment that nobody read counts as read; name who reads it from
/// another source than what sends it; keep the old reader's name after a hand-over; offer the lead a comment that somebody
/// has; or leave a press out of the chat of its row.
#[test]
fn a_comment_at_a_piece_says_who_will_read_it_and_who_has() {
    let said = Said::open();
    said.page.log(
        "T-0001",
        1,
        "local_manager",
        assigned("developer", "local_two", "dev-2"),
    );
    let row: RowName = "Menu".parse().expect("a row");
    let about = Word::About {
        task: task("T-0001"),
        row: Some(row.clone()),
        text: "Is it dry?".into(),
    };
    said.say(1, about.clone());
    said.mail.deliver().expect("it goes");
    let looks = || {
        let ask = Ask {
            task: Some(task("T-0001")),
            row: Some(row.clone()),
            ..Ask::default()
        };
        let talk = said.route().serve(ask).expect("a talk");
        let What::Word {
            stands,
            browser,
            to_lead,
            ..
        } = &talk.part.entries[0].what
        else {
            panic!("a word in {talk:?}")
        };
        assert!(browser.is_some());
        (talk.goes_to, stands.clone(), *to_lead)
    };
    let runs = |member: Option<&str>| {
        let mut runners = Runners::default();
        if let Some(member) = member {
            runners.runs(MENU.parse().expect("an action"), member);
        }
        let staff = LogEnd {
            file: "staff/events.jsonl".into(),
            end: 0,
        };
        said.mail.room.run(runners, Some(staff));
    };
    let screen = said.page.days.screens.screen().expect("a judge");
    let piece = |by: Option<&str>| {
        Some(Reads::Piece {
            key: Line::of(MENU, &screen, &[]).ok(),
            by: by.map(|by| by.parse().expect("a name")),
            works: by.is_some(),
        })
    };
    runs(None);
    let (goes_to, stands, to_lead) = looks();
    assert!(to_lead, "nobody has read it");
    assert_eq!(goes_to, piece(None));
    assert!(
        matches!(stands, Some(Stands::Sent { to: None, .. })),
        "{stands:?}"
    );

    runs(Some(DEV));
    assert_eq!(looks().0, piece(Some("dev-1")));
    runs(Some("local_two"));
    let ask = said.mail.room.read(|mailroom| {
        let unread = mailroom.inbox("local_two").unread();
        unread.map(|sent| sent.id).collect::<Vec<_>>()
    });
    said.mail
        .room
        .mark_read("local_two", &ask, at(30))
        .expect("a read");
    let (goes_to, stands, to_lead) = looks();
    assert!(!to_lead, "dev-2 has read it");
    assert_eq!(goes_to, piece(Some("dev-2")));
    assert!(
        matches!(&stands, Some(Stands::Taken { by: Some(by), .. }) if by.as_str() == "dev-2"),
        "{stands:?}"
    );

    runs(None);
    let word = said.say(2, about);
    said.say(3, Word::ToLead { word });
    said.mail.deliver().expect("it goes");
    let at = |row: Option<&RowName>| {
        let ask = Ask {
            task: Some(task("T-0001")),
            row: row.cloned(),
            ..Ask::default()
        };
        said.route().serve(ask).expect("a talk").part.entries
    };
    for entries in [at(Some(&row)), at(None)] {
        let [pressed, comment, ..] = &entries[..] else {
            panic!("a press and its comment: {entries:?}")
        };
        assert!(
            matches!(&pressed.what, What::Word { row: Some(at), .. } if *at == row),
            "{pressed:?}"
        );
        let What::Word {
            stands, to_lead, ..
        } = &comment.what
        else {
            panic!("a word: {comment:?}")
        };
        assert!(!to_lead, "it is handed on");
        assert!(matches!(stands, Some(Stands::Sent { .. })), "{stands:?}");
    }

    let whole = said.route().serve(Ask {
        task: Some(task("T-0001")),
        ..Ask::default()
    });
    let managers = Reads::Member {
        lead: None,
        why: Why::Epic,
    };
    assert_eq!(whole.expect("a talk").goes_to, Some(managers));
}
