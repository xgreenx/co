//! A question that a manager puts to the owner, through its served routes and the owner's words: it goes on the owner's
//! list, the owner's answer or decision ends it and wakes who needs it, and the answer goes on record once.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    fs,
    slice,
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicBool,
            Ordering,
        },
        mpsc::{
            self,
            Receiver,
        },
    },
};

use co_core::{
    Build,
    Config,
    DecisionId,
    DifferenceId,
    Instead,
    Limit,
    MemberName,
    Never,
    PointId,
    QuestionId,
    Refusal,
    StaffLimits,
    TaskId,
    WordId,
    company::OWNER,
    details::{
        Belongs,
        Choice,
        Draft,
        His,
        Hold,
    },
};
use co_fixtures::{
    settings::{
        configured,
        settings,
    },
    tasks::{
        HEAD,
        TaskFolder,
        URL,
        session,
        step,
    },
};
use co_ledger::decisions::{
    self,
    Decision,
    Difference,
    DifferenceState,
    Ends,
    KeptLedger,
    Ledger,
    Level,
    On,
    Place as SentencePlace,
    Placed,
    Reach,
    RowName,
    Wanted,
    WordGiven,
};
use co_messages::{
    awaited::{
        Add,
        AddRoute,
        DoneRoute,
        Edit,
        EditRoute,
        Item,
        Join,
        JoinRoute,
        Link,
        Others,
    },
    button::Act,
    files::{
        Files,
        Sum,
    },
    messages::{
        questions::{
            Asked,
            Question,
        },
        record::{
            Awaited,
            Ending,
            Record,
            Sent,
            Wake,
        },
        room::Room,
    },
    msg::question::{
        Decides,
        Deciding,
        OwnersAnswer,
        Questioning,
    },
    question::{
        About,
        Answered,
        Asking,
        Change,
        ChangeRoute,
        Differ,
        DifferRoute,
        RaisedRoute,
        Reply,
        StatesRoute,
        Whom,
    },
    send::Sending,
    word::{
        Company,
        Form,
        Said,
        Word,
        WordMail,
        Worded,
        Words,
        WorkNotices,
    },
};
use co_store::{
    log::LogRow as _,
    raised::{
        self,
        Raised,
        TellsQuestions,
    },
    settings::Settings,
    spec::FeatureName,
    task::{
        Step,
        Tasks as _,
    },
};
use jiff::SignedDuration;

use crate::{
    question::{
        ARCHITECT,
        DEVELOPER,
        Kitchen,
        LEAD,
        MANAGER,
        PEER,
        answer,
        up,
        whom,
    },
    resolve::Desk,
    word::{
        Arrive as _,
        Press as _,
        inside,
        sent,
    },
};

const SAFARI: &str = "this Mac, Safari";
/// Another question than the developer's.
const TURNED: &str = "Does the menu stay hidden?";

/// Puts each answer in a list, unless it is shut.
#[derive(Default)]
pub(crate) struct Book {
    shut: AtomicBool,
    /// The word, what it settles and the row it holds for.
    kept: Mutex<Vec<(WordId, String, Option<RowName>)>>,
    replaced: Mutex<Vec<DecisionId>>,
}

impl Decides for Book {
    fn decide(&self, answer: &OwnersAnswer<'_>) -> Result<DecisionId, Refusal> {
        if self.shut.load(Ordering::Relaxed) {
            return Err(Refusal::new("the ledger is shut"));
        }
        let mut kept = self.kept.lock().expect("the book");
        self.replaced
            .lock()
            .expect("the book")
            .extend(answer.replaces);
        kept.push((
            answer.said.id,
            answer.settles.to_owned(),
            answer.about.row.clone(),
        ));
        Ok(DecisionId::after(0))
    }
}

/// The answers on the questions of `folder`'s tasks, whose decisions `decides` makes.
pub(crate) fn questioning(
    sending: Sending,
    folder: &TaskFolder,
    decides: Arc<dyn Decides>,
    words: Arc<Words>,
) -> Questioning {
    Questioning {
        sending,
        store: Arc::clone(folder.shared().reading()),
        deciding: Arc::new(Deciding::by(decides, words)),
        ledger: Arc::new(KeptLedger::of(Arc::clone(folder.shared().reading()))),
        build: Build::compiled(),
    }
}

/// A company whose list is the room's.
pub(crate) struct Listed(pub(crate) Arc<Room>);

impl Company for Listed {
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

    fn files(&self) -> Result<BTreeSet<Sum>, Refusal> {
        Ok(self.0.read(|mailroom| mailroom.files().clone()))
    }
}

/// The kitchen's questions with the owner at the page.
struct Office {
    kitchen: Kitchen,
    book: Arc<Book>,
    mail: WordMail,
    /// What the mail wakes.
    woken: Receiver<()>,
}

impl Office {
    fn new() -> Office {
        let mut kitchen = Kitchen::new();
        let book = Arc::<Book>::default();
        let sending = kitchen.questioning.sending.clone();
        kitchen.questioning = questioning(
            sending.clone(),
            &kitchen.folder,
            book.clone(),
            Arc::clone(&kitchen.words),
        );
        let (wakes, woken) = mpsc::sync_channel(1);
        let mail = WordMail {
            store: Arc::clone(kitchen.folder.shared()),
            words: Arc::clone(&kitchen.words),
            room: Arc::clone(&sending.room),
            staff: Arc::clone(&sending.staff),
            settings: sending.settings.clone(),
            notices: WorkNotices {
                room: Arc::clone(&sending.room),
                staff: Arc::clone(&sending.staff),
                clock: sending.clock.clone(),
                turn: Mutex::default(),
            },
            questions: kitchen.questioning.clone(),
            clock: sending.clock,
            wakes,
        };
        Office {
            kitchen,
            book,
            mail,
            woken,
        }
    }

    /// The developer's question, with the manager.
    fn with_the_manager(&self) -> QuestionId {
        let id = self.kitchen.asked();
        self.kitchen.act(LEAD, id, up("Wait.")).expect("it goes up");
        id
    }

    /// The developer's question on the owner's list.
    fn with_the_owner(&self) -> (QuestionId, Item) {
        let id = self.with_the_manager();
        let put = self
            .kitchen
            .act(MANAGER, id, to_owner_unlike(self.numbers()));
        let Ok(Answered::Passed(placed)) = put else {
            panic!("it is not with the owner: {put:?}");
        };
        let item = self.items().pop().expect("an item");
        assert_eq!((placed.to.as_str(), placed.item), ("owner", Some(item.n)));
        (id, item)
    }

    fn items(&self) -> Vec<Item> {
        self.kitchen
            .desk
            .room
            .read(|mailroom| mailroom.items().collect())
    }

    /// The numbers of the items on the list.
    fn numbers(&self) -> Vec<u32> {
        self.items().iter().map(|item| item.n).collect()
    }

    /// Writes `word` down and lets the daemon go on with it.
    fn say(&self, form: u8, word: Word) -> Said {
        let said = self
            .mail
            .words
            .press(SAFARI, form, word)
            .expect("the word is written");
        self.mail.deliver().expect("it goes");
        said
    }

    fn answers(&self, form: u8, item: &Item, text: &str) -> Said {
        let mark = item.mark().expect("a mark");
        let text = text.to_owned();
        self.say(
            form,
            Word::Answer {
                item: item.n,
                mark,
                text,
            },
        )
    }

    /// Answers `item` with a file and no text.
    fn sends_a_file(&self, form: u8, item: &Item) -> Said {
        let files =
            vec![Files::beside(self.kitchen.said.path()).picked("menu.txt", b"Drinks")];
        let word = Word::Answer {
            item: item.n,
            mark: item.mark().expect("a mark"),
            text: String::new(),
        };
        let mark = self
            .mail
            .words
            .ask(word.clone(), &files)
            .expect("a sentence")
            .mark;
        let sent = Form {
            files,
            ..sent(form, mark, word)
        };
        let said = self
            .mail
            .words
            .say(inside(SAFARI), sent)
            .expect("the word is written");
        self.mail.deliver().expect("it goes");
        said
    }

    /// The item `n` with its question turned round, as a manager writes it anew.
    fn turned(&self, n: u32) -> Item {
        let edit = Edit {
            n,
            what: Some(TURNED.to_owned()),
            recommend: None,
            details: Draft::default(),
            row: None,
            button: None,
            no_button: false,
        };
        let sending = self.kitchen.questioning.sending.clone();
        Desk::ask::<EditRoute, _>(sending, MANAGER, &edit).expect("an edit")
    }

    /// Puts an item without a question on the list, for a manager who read `unlike`.
    fn adds(
        &self,
        what: &str,
        link: Option<&str>,
        unlike: &[u32],
    ) -> Result<Item, String> {
        let choices = self.kitchen.question().choices;
        let add = Add {
            what: what.to_owned(),
            recommend: "no".parse().expect("an answer"),
            link: link.map(|pr| Link::PullRequest(pr.parse().expect("a PR"))),
            details: Draft {
                task: Some(Belongs::None),
                why: Some("The guests ask.".to_owned()),
                act: Some(vec!["Press your answer.".to_owned()]),
                because: Some("It reads better.".to_owned()),
                choices: Some(choices),
                takes: Some("one press".to_owned()),
                ..beside()
            },
            row: None,
            button: None,
            unlike: unlike.to_vec(),
        };
        Desk::ask::<AddRoute, _>(self.kitchen.questioning.clone(), MANAGER, &add)
    }

    /// Has `who` hear the answer to item `n`, and `others` of the task too.
    fn joins(&self, who: &'static str, n: u32, others: &[&str]) -> Result<Item, String> {
        let task = self.kitchen.task.clone();
        let others = (!others.is_empty()).then(|| Others {
            task,
            whom: whom(others),
        });
        Desk::ask::<JoinRoute, _>(
            self.kitchen.questioning.clone(),
            who,
            &Join { n, others },
        )
    }

    /// The last message `member` has not read.
    fn last(&self, member: &str) -> Sent {
        self.kitchen.unread(member).pop().expect("a message")
    }

    fn kept(&self) -> Vec<(WordId, String, Option<RowName>)> {
        self.book.kept.lock().expect("the book").clone()
    }

    /// Records a decision for `task`, said `ago` before now.
    fn decided(&self, task: &TaskId, ago: SignedDuration) -> DecisionId {
        self.took(task, task.level(None), Ends::Task, ago)
    }

    /// Records a decision on `level` until `ends` that the owner took in `task`, `ago`.
    fn took(
        &self,
        task: &TaskId,
        level: Level,
        ends: Ends,
        ago: SignedDuration,
    ) -> DecisionId {
        self.keeps(task, Reach::of(level, ends).expect("a reach"), ago, None)
    }

    /// Records one that keeps `keeps` for the owner.
    fn keeps(
        &self,
        task: &TaskId,
        reach: Reach,
        ago: SignedDuration,
        keeps: Option<&str>,
    ) -> DecisionId {
        let said = self
            .kitchen
            .desk
            .sending
            .clock
            .now()
            .checked_sub(ago)
            .expect("a moment");
        let approvals = Config::load(&Build::compiled())
            .expect("the settings")
            .approvals;
        let written = self.kitchen.folder.shared().write(|write| {
            let draft = decisions::Draft {
                said: co_core::At::from(said).into(),
                words: "Not before the printer is here.".to_owned(),
                settles: "The menu waits for the printer.".to_owned(),
                task: Some(task.to_string()),
                source: "chat:1".parse().expect("a source"),
                supersedes: None,
                owes_word: false,
                reach: Some(reach.clone()),
                word: None,
                message: None,
                question: None,
                keeps: keeps.map(str::to_owned),
                wanted: None,
            };
            let ledger = Ledger::of(write).expect("a ledger");
            let checked = draft.checked(&approvals, &*write)?;
            let (decision, line) = ledger.add(checked, said.into())?;
            write.add_rows(&[line], "decision").expect("it is written");
            Ok::<_, Refusal>(decision.id)
        });
        written.expect("it is recorded")
    }
}

/// The member `name` is off.
fn off(name: &str) -> Settings {
    settings(StaffLimits {
        limits: vec![Limit {
            member: name.parse().expect("a name"),
            never: Never::Anything,
            reason: "on leave".to_owned(),
        }],
        ..StaffLimits::default()
    })
}

/// What a decision on a task can hold for.
trait Levels {
    /// All of it, until it ends.
    fn whole(&self) -> Reach;

    /// All of it, or its row `row` alone.
    fn level(&self, row: Option<&str>) -> Level;
}

impl Levels for TaskId {
    fn whole(&self) -> Reach {
        Reach::of(self.level(None), Ends::Task).expect("a reach")
    }

    fn level(&self, row: Option<&str>) -> Level {
        Level::Task {
            task: self.clone(),
            rows: row
                .map(|row| row.parse().expect("a row"))
                .into_iter()
                .collect(),
        }
    }
}

/// What the owner needs beside a question.
pub(crate) fn beside() -> Draft {
    Draft {
        step: Some("The menu is written.".to_owned()),
        by: Some("no hurry".to_owned()),
        undo: Some("Take the menu down.".to_owned()),
        ..Draft::default()
    }
}

/// The manager's pass to the owner, with what the question does not say.
fn to_owner() -> Reply {
    to_owner_unlike(Vec::new())
}

/// The same from a manager who read the items `unlike`.
fn to_owner_unlike(unlike: Vec<u32>) -> Reply {
    Reply::Up {
        advice: "The printer comes tomorrow.".to_owned(),
        details: Box::new(beside()),
        recommend: None,
        unlike,
    }
}

/// Breaks: log the item without the details it lacks; leave the ask in the manager's queue; let a team lead put one to
/// the owner.
#[test]
fn a_manager_puts_a_question_on_the_owners_list_whole_or_not_at_all() {
    let office = Office::new();
    let id = office.with_the_manager();
    let refused = office
        .kitchen
        .act(MANAGER, id, up("Wait."))
        .expect_err("details are missing");
    for option in ["--step", "--by", "--undo"] {
        assert!(refused.contains(option), "{refused}");
    }
    assert!(
        !refused.contains("--why"),
        "the question says it: {refused}"
    );
    assert_eq!(office.items(), []);
    assert_eq!(office.kitchen.queued(MANAGER).len(), 1);

    office
        .kitchen
        .act(MANAGER, id, to_owner())
        .expect("it is whole");
    let item = office.items().pop().expect("an item");
    let details = item.details.expect("its details");
    assert_eq!(item.what, "Does the menu go live?");
    assert_eq!(item.recommend.as_str(), "no");
    assert_eq!(details.why, "The printer is late, and the guests ask.");
    assert_eq!(details.because, "The printer comes tomorrow.");
    assert_eq!(details.choices.len(), 2);
    assert!(
        matches!(details.holds.as_slice(), [Hold::Member(_)]),
        "{:?}",
        details.holds
    );
    assert_eq!(office.kitchen.queued(MANAGER), []);
    assert_eq!(office.kitchen.open(), [id], "its task waits for the owner");

    let second = office.kitchen.asked();
    let refused = office
        .kitchen
        .act(LEAD, second, to_owner())
        .expect_err("no manager");
    assert!(refused.contains("only a manager"), "{refused}");
}

/// Breaks: wake the asker alone; wake the manager; leave the item on the list; record the decision with each pass.
#[test]
fn the_owners_press_ends_a_question_wakes_who_needs_it_and_is_recorded_once() {
    let office = Office::new();
    let mut question = office.kitchen.question();
    question.needs = whom(&["role:architect"]);
    let id = office
        .kitchen
        .ask(DEVELOPER, &question)
        .expect("a question")
        .id;
    office
        .kitchen
        .act(MANAGER, id, to_owner())
        .expect("a manager may take it at once");
    let item = office.items().pop().expect("an item");

    let said = office.answers(1, &item, "yes");
    for member in [DEVELOPER, ARCHITECT] {
        let told = office.last(member);
        assert_eq!(
            (told.sender.as_str(), told.name.as_str()),
            (&*said.id.to_string(), "owner")
        );
        assert!(told.answer && !told.notice, "{told:?}");
        assert!(
            told.text.contains("yes: The menu goes live."),
            "{}",
            told.text
        );
        assert!(told.text.contains("The printer is late"), "{}", told.text);
    }
    for member in [MANAGER, LEAD] {
        let told = office.last(member);
        assert!(told.notice && told.wake == Some(Wake::Ride), "{told:?}");
    }
    assert_eq!(office.items(), []);
    assert_eq!(office.kitchen.open(), []);
    let kept = [(said.id, "The menu goes live.".to_owned(), None)];
    assert_eq!(office.kept(), kept);
    let before = office.kitchen.unread(DEVELOPER).len();
    office.mail.deliver().expect("nothing is left");
    assert_eq!(office.kept(), kept);
    assert_eq!(office.kitchen.unread(DEVELOPER).len(), before);
}

/// Break: say nothing of who needs the answer and is off.
#[test]
fn the_managers_read_who_needs_an_answer_and_is_off() {
    let mut office = Office::new();
    office.mail.questions.sending.settings = off("dry-architect");
    let mut question = office.kitchen.question();
    question.needs = whom(&["role:architect"]);
    let id = office
        .kitchen
        .ask(DEVELOPER, &question)
        .expect("a question")
        .id;
    office
        .kitchen
        .act(MANAGER, id, to_owner())
        .expect("it goes up");
    let before = office.kitchen.unread(ARCHITECT).len();

    office.answers(1, &office.items().pop().expect("an item"), "yes");
    let line = "\nFrom co: this answer did not go to dry-architect: no message goes to a member who is off.";
    for member in [MANAGER, LEAD] {
        let told = office.last(member).text;
        assert!(told.ends_with(line), "{told}");
    }
    assert!(!office.last(DEVELOPER).text.contains(line));
    assert_eq!(office.kitchen.unread(ARCHITECT).len(), before);
}

/// Breaks: log the question without its item; let the manager be told of the answer without the word that it is on
/// record, or the lead.
#[test]
fn a_managers_own_question_goes_to_the_owner_and_its_answer_is_on_record() {
    let office = Office::new();
    let question = Asking {
        owner: Some(Box::new(beside())),
        ..office.kitchen.question()
    };
    let placed = office.kitchen.ask(MANAGER, &question).expect("a question");
    let item = office.items().pop().expect("an item");
    assert_eq!((placed.to.as_str(), placed.item), ("owner", Some(item.n)));
    assert_eq!(
        (item.what.as_str(), item.recommend.as_str()),
        ("Does the menu go live?", "no")
    );
    assert_eq!(
        item.details.as_ref().expect("its details").because,
        "Half a menu reads worse than none."
    );
    assert_eq!(office.kitchen.open(), [placed.id]);
    assert_eq!(office.kitchen.queued(MANAGER), []);

    let said = office.answers(1, &item, "yes");
    let told = office.last(MANAGER);
    assert!(told.answer && !told.notice, "{told:?}");
    for told in [told, office.last(LEAD)] {
        assert!(
            told.text.contains("The decision is recorded by itself."),
            "{}",
            told.text
        );
    }
    assert_eq!(
        (office.items(), office.kitchen.open()),
        (Vec::new(), Vec::new())
    );
    assert_eq!(
        office.kept(),
        [(said.id, "The menu goes live.".to_owned(), None)]
    );
    assert_eq!(*office.book.replaced.lock().expect("the book"), []);
}

/// Breaks: end the decision with each answer; let an item that no question asks end one.
#[test]
fn only_the_choice_that_replaces_a_decision_ends_it() {
    let office = Office::new();
    let task = office.kitchen.task.clone();
    let older = office.decided(&task, SignedDuration::from_hours(1));
    let choices: Vec<Choice> = [
        format!("yes (replaces {older}): The menu goes live."),
        "no: The menu waits for the printer.".to_owned(),
    ]
    .iter()
    .map(|choice| choice.parse().expect("a choice"))
    .collect();
    let question = Asking {
        choices: choices.clone(),
        owner: Some(Box::new(beside())),
        ..office.kitchen.question()
    };
    let replaced = || office.book.replaced.lock().expect("the book").clone();
    for (form, say, ended) in [(1, "no", vec![]), (2, "yes", vec![older])] {
        office.kitchen.ask(MANAGER, &question).expect("a question");
        office.answers(form, &office.items().pop().expect("an item"), say);
        assert_eq!(replaced(), ended, "{say}");
    }

    let plain = Asking {
        owner: Some(Box::new(beside())),
        ..office.kitchen.question()
    };
    office.kitchen.ask(MANAGER, &plain).expect("a question");
    let edit = Edit {
        n: office.items().pop().expect("an item").n,
        what: None,
        recommend: None,
        details: Draft {
            choices: Some(choices),
            ..Draft::default()
        },
        row: None,
        button: None,
        no_button: false,
    };
    let sending = office.kitchen.questioning.sending.clone();
    let refused = Desk::ask::<EditRoute, _>(sending, MANAGER, &edit)
        .expect_err("nobody looked at the decision");
    assert!(refused.contains("co ask"), "{refused}");
}

/// Breaks, each in `replaceable()`: leave out the task; the row; or whether the decision still holds.
#[test]
fn a_choice_replaces_only_a_decision_in_force_that_reaches_no_further_than_its_question()
{
    let office = Office::new();
    let Kitchen { task, folder, .. } = &office.kitchen;
    let another = folder.create("Another", &session(MANAGER));
    let another: TaskId = another.id.parse().expect("a task");
    let ask = |about: &str, taken: Level, ends: Ends| {
        let older = office.took(task, taken, ends, SignedDuration::from_hours(1));
        let question = Asking {
            about: about.parse().expect("a task or its row"),
            choices: [
                format!("yes (replaces {older}): The menu goes live."),
                "no: It waits.".to_owned(),
            ]
            .iter()
            .map(|choice| choice.parse().expect("a choice"))
            .collect(),
            owner: Some(Box::new(beside())),
            unlike: office.numbers(),
            ..office.kitchen.question()
        };
        office.kitchen.ask(MANAGER, &question)
    };
    let (whole, menu) = (task.to_string(), format!("{task}/Menu"));
    let more = "it holds for more than";
    for (taken, ends, why) in [
        (Level::Company, Ends::Replaced, more),
        (another.level(None), Ends::Task, more),
        (task.level(None), Ends::Used, "it does not hold any more"),
    ] {
        let refused = ask(&whole, taken, ends).expect_err(why);
        assert!(refused.contains(why), "{refused}");
    }
    office.kitchen.plans();
    for (taken, ends) in [
        (task.level(None), Ends::Task),
        (task.level(Some("Till")), Ends::Rows),
    ] {
        let refused = ask(&menu, taken, ends).expect_err(more);
        assert!(refused.contains(more), "{refused}");
    }
    ask(&menu, task.level(Some("Menu")), Ends::Rows).expect("it is the row's own");
}

/// Breaks: ask a question of a whole task that has open rows, from a member or on the owner's list; refuse it without
/// the rows it can be asked of, or for a row that is closed; or refuse one of a task without rows. Or let an edit put an item on
/// a whole task, or on a row its question is not about; or leave the row out of what it holds up. Or
/// refuse the program one of the whole task.
#[test]
fn a_question_belongs_to_a_row_of_a_task_that_has_some() {
    let office = Office::new();
    let Kitchen { task, .. } = &office.kitchen;
    let asks = |about: &str| {
        let question = Asking {
            about: about.parse().expect("a task or its row"),
            ..office.kitchen.question()
        };
        office
            .kitchen
            .ask(DEVELOPER, &question)
            .map(|placed| placed.id)
    };
    let whole = task.to_string();
    let before = asks(&whole).expect("a task without rows");
    let puts = |add: &Add| {
        Desk::ask::<AddRoute, _>(office.kitchen.questioning.clone(), MANAGER, add)
    };
    let moves = |n: u32, to: &str| {
        let About { task, row } = to.parse().expect("a task or its row");
        let edit = Edit {
            n,
            what: None,
            recommend: None,
            details: Draft {
                task: Some(Belongs::Task(task)),
                ..Draft::default()
            },
            row,
            button: None,
            no_button: false,
        };
        Desk::ask::<EditRoute, _>(office.kitchen.questioning.clone(), MANAGER, &edit)
    };
    let own = office.kitchen.question();
    let add = Add {
        what: "Choose a colour".to_owned(),
        recommend: "no".parse().expect("an answer"),
        link: None,
        details: Draft {
            task: Some(Belongs::Task(task.clone())),
            why: Some(own.why),
            act: Some(vec!["Look at the wall.".to_owned()]),
            because: own.because,
            choices: Some(own.choices),
            takes: Some("a minute".to_owned()),
            ..beside()
        },
        row: None,
        button: None,
        unlike: Vec::new(),
    };
    let older = puts(&add).expect("an item of a task without rows").n;
    let mut loose = add.clone();
    loose.what = "Order the printer".to_owned();
    loose.details.task = Some(Belongs::None);
    let loose = puts(&loose).expect("an item of no task").n;
    office.kitchen.plans();

    let refused = [
        asks(&whole).map(|_| ()),
        puts(&add).map(|_| ()),
        moves(loose, &whole).map(|_| ()),
    ];
    for refused in refused {
        let why = refused.expect_err("a whole task");
        let named = [format!("`{task}/Menu`"), format!("`{task}/Till`")]
            .map(|row| why.contains(&row));
        assert_eq!(
            (named, why.contains("Oven")),
            ([true, true], false),
            "{why}"
        );
    }
    asks(&format!("{task}/Till")).expect("a row's question");
    moves(older, &whole).expect("it stays where it stood");
    let strays = moves(older, &format!("{task}/Till"))
        .expect_err("its question is the whole task's");
    assert!(strays.contains("another subtask"), "{strays}");
    let moved = moves(loose, &format!("{task}/Till"))
        .expect("a row's item")
        .details;
    let till = Hold::Row {
        task: task.clone(),
        row: "Till".to_owned(),
    };
    assert!(moved.expect("its details").holds.contains(&till));
    office
        .kitchen
        .act(LEAD, before, answer("Yes."))
        .expect("asked before the rows were there");

    let program = Asking {
        about: whole.parse().expect("the task"),
        owner: Some(Box::new(beside())),
        ..office.kitchen.question()
    };
    let asked = office
        .kitchen
        .questioning
        .for_the_program(program)
        .expect("the program asks of all of it");
    let item = office
        .items()
        .into_iter()
        .find(|item| Some(item.n) == asked.item)
        .expect("its item");
    assert_eq!(
        (item.question, item.what),
        (Some(asked.id), office.kitchen.question().what)
    );
}

/// Breaks: take the answer from the lead or from the manager; or refuse the choice that ends nothing.
#[test]
fn no_member_gives_the_answer_that_ends_a_decision_of_the_owners() {
    let office = Office::new();
    let older = office.decided(&office.kitchen.task, SignedDuration::from_hours(1));
    let choices = [
        format!("yes (replaces {older}): The menu goes live."),
        "no: The menu waits for the printer.".to_owned(),
    ];
    // As a program before the straight way to the owner logged it: with the lead.
    let first = office.kitchen.asked();
    let id = QuestionId::after(1);
    let Asking {
        about,
        what,
        why,
        recommend,
        because,
        ..
    } = office.kitchen.question();
    let question = Question {
        difference: None,
        id,
        at: office.kitchen.desk.at(),
        asker: DEVELOPER.to_owned(),
        about,
        what,
        why,
        choices: choices
            .iter()
            .map(|choice| choice.parse().expect("a choice"))
            .collect(),
        recommend,
        because: because.expect("why"),
        needs: Vec::new(),
        told: Vec::new(),
        blocks: false,
    };
    let ask = office.kitchen.queued(LEAD).pop().expect("the lead's ask");
    let asked = Record::QuestionAsked(Asked {
        question,
        to: "team-lead".to_owned(),
        ask,
    });
    let logged = office
        .kitchen
        .desk
        .room
        .append(|_| Ok::<_, Refusal>((vec![asked], ())), |_, ()| ());
    logged.unwrap_or_else(|_| panic!("a record in the log"));
    assert_eq!(office.kitchen.open(), [first, id]);
    for who in [LEAD, MANAGER] {
        let refused = office
            .kitchen
            .act(who, id, answer("yes"))
            .expect_err("the owner's alone");
        assert!(
            refused.contains(&format!("ends {older}")) && refused.contains("--up"),
            "{refused}"
        );
    }
    office
        .kitchen
        .act(LEAD, id, answer("no"))
        .expect("it ends nothing else");
}

/// Breaks, each in `answerer()`: leave out the topic, the decision that keeps it, or the answer that ends one: the lead
/// gets the question.
#[test]
fn a_members_question_that_is_the_owners_to_answer_goes_straight_to_the_owner() {
    let mut office = Office::new();
    let sending = &mut office.kitchen.questioning.sending;
    let set = sending.settings.now();
    let mut config = set.config.clone();
    config
        .routing
        .topic
        .insert("prices".to_owned(), "owner".to_owned());
    sending.settings = configured(config, set.limits.clone());
    let hour = SignedDuration::from_hours(1);
    let task = office.kitchen.task.clone();
    let kept = office.keeps(&task, task.whole(), hour, Some("each new menu"));
    let older = office.decided(&task, hour);
    let base = Asking {
        owner: Some(Box::new(beside())),
        ..office.kitchen.question()
    };
    let ends = [
        format!("yes (replaces {older}): The menu goes live."),
        "no: It waits.".to_owned(),
    ];
    let straight = [
        (
            Asking {
                topic: Some("prices".to_owned()),
                ..base.clone()
            },
            Some(His::Topic("prices".to_owned())),
        ),
        (
            Asking {
                kept_by: Some(kept),
                ..base.clone()
            },
            Some(His::Decision(kept)),
        ),
        (
            Asking {
                choices: ends
                    .iter()
                    .map(|choice| choice.parse().expect("a choice"))
                    .collect(),
                ..base.clone()
            },
            None,
        ),
    ];
    for (question, his) in straight {
        let question = Asking {
            unlike: office.numbers(),
            ..question
        };
        let placed = office
            .kitchen
            .ask(DEVELOPER, &question)
            .expect("a question");
        let item = office.items().pop().expect("an item");
        assert_eq!((placed.to.as_str(), placed.item), ("owner", Some(item.n)));
        assert_eq!(item.details.expect("its details").his, his);
        assert_eq!(office.kitchen.queued(LEAD), []);
        let told = office.last(MANAGER);
        assert!(
            told.notice
                && told.wake == Some(Wake::Ride)
                && told.text.contains(&format!("{}, a question", placed.id)),
            "{told:?}"
        );
        assert!(told.text.contains("--take-back"), "{}", told.text);
    }

    let refused = office
        .kitchen
        .ask(DEVELOPER, &base)
        .expect_err("the lead answers it");
    assert!(refused.contains("goes to a member"), "{refused}");
    let bare = Asking {
        kept_by: Some(kept),
        ..office.kitchen.question()
    };
    let refused = office
        .kitchen
        .ask(DEVELOPER, &bare)
        .expect_err("the owner needs more");
    assert!(refused.contains("--step"), "{refused}");
}

/// Breaks, each in `kept()`: leave out whether the decision holds for the row; or whether it keeps anything.
#[test]
fn a_decision_keeps_a_question_only_where_it_holds_and_says_so() {
    let office = Office::new();
    let Kitchen { task, folder, .. } = &office.kitchen;
    let plan = "| task | owner | state |\n|---|---|---|\n| Menu the menu | dev-1 | open |\n| Till the till | dev-1 | open |\n";
    fs::write(folder.root().join(task.to_string()).join("plan.md"), plan)
        .expect("a plan");
    let ask = |level: Level, ends: Ends, keeps: Option<&str>| {
        let kept = office.keeps(
            task,
            Reach::of(level, ends).expect("a reach"),
            SignedDuration::from_hours(1),
            keeps,
        );
        let question = Asking {
            about: format!("{task}/Menu").parse().expect("a row"),
            kept_by: Some(kept),
            owner: Some(Box::new(beside())),
            unlike: office.numbers(),
            ..office.kitchen.question()
        };
        office.kitchen.ask(DEVELOPER, &question)
    };
    let menus = Some("each new menu");
    for (level, ends, keeps, why) in [
        (
            task.level(Some("Till")),
            Ends::Rows,
            menus,
            "it does not hold for",
        ),
        (task.level(None), Ends::Used, menus, "it does not hold for"),
        (
            task.level(None),
            Ends::Task,
            None,
            "it does not say that it keeps",
        ),
    ] {
        let refused = ask(level, ends, keeps).expect_err(why);
        assert!(refused.contains(why), "{refused}");
    }
    assert_eq!(office.items(), []);
    ask(task.level(Some("Menu")), Ends::Rows, menus).expect("the row's own");
    ask(Level::Company, Ends::Replaced, menus).expect("the company's");
}

/// Breaks: let the lead take it back, or the manager one that is not with the owner; tell the asker nothing; or tell the
/// managers of its place there in the asker's name, which would wake one hours later.
#[test]
fn a_manager_takes_a_question_off_the_owners_list_and_its_asker_hears_so() {
    let office = Office::new();
    let task = &office.kitchen.task;
    let hour = SignedDuration::from_hours(1);
    let kept = office.keeps(task, task.whole(), hour, Some("each new menu"));
    let question = Asking {
        kept_by: Some(kept),
        owner: Some(Box::new(beside())),
        needs: whom(&["role:architect"]),
        ..office.kitchen.question()
    };
    let id = office
        .kitchen
        .ask(DEVELOPER, &question)
        .expect("a question")
        .id;
    assert!(office.last(MANAGER).text.contains("'s list: "));
    assert_eq!(office.kitchen.wakes_late(MANAGER), []);
    let refused = office
        .kitchen
        .act(LEAD, id, Reply::TakeBack)
        .expect_err("not the lead's");
    assert!(refused.contains("only its asker"), "{refused}");

    office
        .kitchen
        .act(MANAGER, id, Reply::TakeBack)
        .expect("the manager's");
    assert_eq!(
        (office.items(), office.kitchen.open()),
        (Vec::new(), Vec::new())
    );
    for member in [DEVELOPER, ARCHITECT] {
        let told = office.last(member);
        assert!(
            told.answer && told.text.contains("without an answer"),
            "{told:?}"
        );
    }

    let id = office.kitchen.asked();
    let refused = office
        .kitchen
        .act(MANAGER, id, Reply::TakeBack)
        .expect_err("the lead has it");
    assert!(refused.contains("only its asker"), "{refused}");
}

/// Breaks: let a manager answer for the owner; take the item off and leave the question; keep the item when the question
/// is taken back, or tell the managers nothing of it, or in the asker's name, which would wake one hours later.
#[test]
fn no_member_answers_for_the_owner_and_its_asker_takes_it_back() {
    let office = Office::new();
    let (id, item) = office.with_the_owner();
    for reply in [answer("yes"), up("Again.")] {
        let refused = office
            .kitchen
            .act(MANAGER, id, reply)
            .expect_err("the owner has it");
        assert!(refused.contains("with the owner"), "{refused}");
    }
    let sending = office.kitchen.questioning.sending.clone();
    let refused = Desk::ask::<DoneRoute, _>(sending, MANAGER, &item.n)
        .expect_err("it asks a question");
    assert!(refused.contains(&id.to_string()), "{refused}");
    assert_eq!(office.items().len(), 1);

    office
        .kitchen
        .act(DEVELOPER, id, Reply::TakeBack)
        .expect("its asker's");
    let told = office.last(MANAGER).text;
    assert!(
        told.contains("needs no answer: ") && told.contains(" took it back."),
        "{told}"
    );
    assert_eq!(office.kitchen.wakes_late(MANAGER), []);
    assert_eq!(office.items(), []);
    // One that a manager took from the lead at once was never with the managers, and they hear of it all the same.
    let second = office.kitchen.asked();
    office
        .kitchen
        .act(MANAGER, second, to_owner())
        .expect("a manager may");
    office
        .kitchen
        .act(DEVELOPER, second, Reply::TakeBack)
        .expect("its asker's");
    assert!(office.last(MANAGER).text.starts_with(&second.to_string()));
    assert_eq!(office.items(), []);
    assert_eq!(office.kitchen.open(), []);
    assert_eq!(office.kept(), []);
}

/// Breaks: end the question; send what the owner asks to the managers alone; put it on record.
#[test]
fn a_question_back_goes_to_the_asker_and_the_item_stays() {
    let office = Office::new();
    let (id, item) = office.with_the_owner();
    let word = Word::AskBack {
        item: item.n,
        mark: item.mark().expect("a mark"),
        text: "When does the printer come?".to_owned(),
    };
    office.say(1, word);
    let told = office.last(DEVELOPER);
    assert!(
        !told.notice && told.text.contains("When does the printer come?"),
        "{told:?}"
    );
    assert!(office.last(MANAGER).notice);
    assert_eq!(office.items(), [item]);
    assert_eq!(office.kitchen.open(), [id]);
    assert_eq!(office.kept(), []);
}

/// Breaks: let any member end it; take a word to another item; end an older decision with it; put it on record as
/// anything but the owner's own words; refuse files that came alone.
#[test]
fn its_asker_ends_a_question_with_what_the_owner_wrote_to_it() {
    let office = Office::new();
    let other = office.with_the_owner();
    let strange = office.answers(1, &other.1, "Which printer?");
    let (id, item) = office.with_the_owner();
    let words = "Only the drinks.\nThe rest waits for the printer.";
    let said = office.answers(2, &item, words);
    let ends = |who, word| office.kitchen.act(who, id, Reply::Word { word });
    for (who, word, why) in [
        (PEER, said.id, "only the asker"),
        (DEVELOPER, strange.id, "nothing that the owner wrote"),
        (DEVELOPER, said.id.next(), "no word of the owner's"),
    ] {
        let refused = ends(who, word).expect_err("it does not end it");
        assert!(refused.contains(why), "{refused}");
    }
    assert_eq!(office.kitchen.open(), [other.0, id]);

    ends(DEVELOPER, said.id).expect("the owner decided");
    assert_eq!(office.kitchen.open(), [other.0]);
    assert!(office.last(DEVELOPER).text.contains(words));
    let settles = format!("{} {OWNER}: Only the drinks.", item.what);
    assert_eq!(office.kept(), [(said.id, settles, None)]);

    let files = office.sends_a_file(3, &other.1);
    office
        .kitchen
        .act(DEVELOPER, other.0, Reply::Word { word: files.id })
        .expect("files came alone");
    assert_eq!(office.kitchen.open(), []);
    assert_eq!(
        office.kept().len(),
        1,
        "a file without words decides nothing"
    );
}

/// Breaks: keep no choice of an answer that the question offers; or one of words that begin like it.
#[test]
fn an_answer_is_kept_as_the_choice_it_is_and_other_words_as_none() {
    let office = Office::new();
    let task = office.kitchen.task.clone();
    let answer = |id| {
        TellsQuestions::of(&*office.kitchen.desk.room, slice::from_ref(&task))
            .expect("the questions")
            .answer(&id)
            .cloned()
            .expect("an answer")
    };
    let question = Asking {
        choices: ["yes: The menu goes live.", "no: The menu waits."]
            .iter()
            .map(|choice| choice.parse().expect("a choice"))
            .collect(),
        owner: Some(Box::new(beside())),
        ..office.kitchen.question()
    };
    let asked = || {
        let id = office
            .kitchen
            .ask(MANAGER, &question)
            .expect("a question")
            .id;
        (id, office.items().pop().expect("an item"))
    };
    let (id, item) = asked();
    office.answers(1, &item, "No.");
    let pressed = raised::Answer::Chosen {
        say: "no".parse().expect("a choice"),
        words: "No.: The menu waits.".to_owned(),
    };
    assert_eq!(answer(id), pressed);

    let (id, item) = asked();
    let said = office.answers(2, &item, "Yes, once the printer is here");
    office
        .kitchen
        .act(MANAGER, id, Reply::Word { word: said.id })
        .expect("the words decide it");
    let own = raised::Answer::Words("Yes, once the printer is here".to_owned());
    assert_eq!(answer(id), own);
}

/// Breaks: end the question, or put the owner's words on record as its answer; send them to the managers alone; say
/// nothing of how the item ends where the words decide it.
#[test]
fn words_that_are_none_of_the_answers_go_to_the_asker_and_the_item_stays() {
    let office = Office::new();
    let (id, item) = office.with_the_owner();
    let said = office.answers(1, &item, "Is the printer here?");
    let (told, copy) = (office.last(DEVELOPER), office.last(MANAGER));
    assert_eq!((told.notice, copy.notice), (false, true));
    for sent in [told, copy] {
        for part in [
            said.sentence.clone(),
            format!("`co answer {id} --word {}`", said.id),
        ] {
            assert!(sent.text.contains(&part), "{part}: {}", sent.text);
        }
    }
    assert_eq!(office.items(), [item]);
    assert_eq!(office.kitchen.open(), [id]);
    assert_eq!(office.kept(), []);
}

/// Breaks: record the decision before the owner hears that their answer is sent, and they wait for the store; wake
/// nothing, and the decision comes a minute later.
#[test]
fn the_owner_hears_that_an_answer_is_sent_before_its_decision_is_recorded() {
    let office = Office::new();
    let (_, item) = office.with_the_owner();
    let word = Word::Answer {
        item: item.n,
        mark: item.mark().expect("a mark"),
        text: "no".to_owned(),
    };
    let mark = office
        .mail
        .words
        .ask(word.clone(), &[])
        .expect("a sentence")
        .mark;

    let said = office.mail.say(inside(SAFARI), &sent(1, mark, word));

    assert!(matches!(said, Worded::Said { .. }), "{said:?}");
    assert!(office.last(DEVELOPER).text.contains("The menu waits"));
    assert_eq!(office.kept(), []);
    office
        .woken
        .try_recv()
        .expect("the thread that records it is awake");
    office.mail.tend();
    assert_eq!(office.kept().len(), 1);
}

/// Breaks: end the question only once its decision is recorded; try no second time; tell the managers with each try.
#[test]
fn an_answer_whose_decision_fails_ends_its_question_and_is_recorded_later() {
    let office = Office::new();
    let (_, item) = office.with_the_owner();
    office.book.shut.store(true, Ordering::Relaxed);
    let said = office.answers(1, &item, "no");
    assert!(office.last(DEVELOPER).text.contains("The menu waits"));
    assert_eq!(office.kitchen.open(), []);
    let told = || {
        let unread = office.kitchen.unread(MANAGER);
        unread
            .iter()
            .filter(|sent| sent.text.contains("the ledger is shut"))
            .count()
    };
    assert_eq!(told(), 0, "it may pass");

    office.kitchen.desk.wind(SignedDuration::from_mins(2));
    for _ in 0..2 {
        office.mail.deliver().expect("the word went");
    }
    assert_eq!(told(), 1);

    office.book.shut.store(false, Ordering::Relaxed);
    for _ in 0..2 {
        office.mail.deliver().expect("the word went");
    }
    assert_eq!(
        office.kept(),
        [(said.id, "The menu waits for the printer.".to_owned(), None)]
    );
}

/// Breaks: take a decision said before the question, one of another task, or one from a member who manages nothing.
#[test]
fn a_decision_the_owner_took_elsewhere_ends_a_question_it_answers() {
    let office = Office::new();
    let task = office.kitchen.task.clone();
    let older = office.decided(&task, SignedDuration::from_hours(1));
    let (id, _) = office.with_the_owner();
    office.kitchen.desk.wind(SignedDuration::from_mins(5));
    let elsewhere = office.kitchen.folder.create("Another", &session(MANAGER));
    let elsewhere =
        office.decided(&elsewhere.id.parse().expect("a task"), SignedDuration::ZERO);
    let decision = office.decided(&task, SignedDuration::ZERO);
    let ends = |who, decision| office.kitchen.act(who, id, Reply::Decision { decision });
    for (who, decision, why) in [
        (MANAGER, older, "before the question"),
        (MANAGER, elsewhere, "alone"),
        (MANAGER, DecisionId::after(8), "nobody recorded it"),
        (LEAD, decision, "only a manager"),
    ] {
        let refused = ends(who, decision).expect_err("it does not answer");
        assert!(refused.contains(why), "{refused}");
    }
    assert_eq!(office.kitchen.open(), [id]);

    ends(MANAGER, decision).expect("it answers");
    let told = office.last(DEVELOPER);
    assert!(
        told.text
            .contains(&format!("{decision}, The menu waits for the printer.")),
        "{}",
        told.text
    );
    assert_eq!(office.items(), []);
    assert_eq!(office.kept(), [], "it is on record already");
}

/// Breaks: record it under the question as its asker put it, or leave out what the owner read.
#[test]
fn an_answer_stands_under_the_question_that_the_owner_read() {
    let office = Office::new();
    let (_, item) = office.with_the_owner();
    let turned = office.turned(item.n);
    let said = office.answers(1, &turned, "yes");

    assert_eq!(
        office.kept(),
        [(said.id, "The menu goes live.".to_owned(), None)]
    );
    for member in [DEVELOPER, LEAD] {
        let told = office.last(member).text;
        let read = told.find(TURNED).expect("what the owner read");
        let asked = told.find(&item.what).expect("what was asked");
        assert!(read < asked, "{told}");
    }
}

/// Breaks: take the item as it stands by then; tell what follows a choice of an item that was written anew.
#[test]
fn an_answer_that_waits_keeps_the_question_it_was_given_to() {
    let office = Office::new();
    let (_, item) = office.with_the_owner();
    let word = Word::Answer {
        item: item.n,
        mark: item.mark().expect("a mark"),
        text: "yes".to_owned(),
    };
    let said = office
        .mail
        .words
        .press(SAFARI, 1, word)
        .expect("the word is written");
    office.turned(item.n);
    office.mail.deliver().expect("it goes");

    assert_eq!(office.kept(), [(said.id, said.sentence.clone(), None)]);
    assert!(said.sentence.contains(&item.what), "{}", said.sentence);
    let choices = item.details.expect("details").choices;
    assert!(
        choices.iter().any(|choice| choice.say.as_str() == "yes"),
        "{choices:?}"
    );
    let told = office.last(DEVELOPER).text;
    assert!(
        told.contains(&said.sentence) && !told.contains(TURNED),
        "{told}"
    );
}

/// Break: tell of a decision taken elsewhere without what stood on the owner's list.
#[test]
fn a_decision_taken_elsewhere_tells_what_the_owner_read() {
    let office = Office::new();
    let task = office.kitchen.task.clone();
    let (id, item) = office.with_the_owner();
    office.turned(item.n);
    let decision = office.decided(&task, SignedDuration::ZERO);
    office
        .kitchen
        .act(MANAGER, id, Reply::Decision { decision })
        .expect("it answers");
    let told = office.last(DEVELOPER).text;
    assert!(told.contains(TURNED) && told.contains(&item.what), "{told}");
}

/// Breaks, each in `Add::question()`: take one with a link or of a closed task for a question; leave out whom it holds
/// up; hold the task's other moves with it. And: let `co wait done` take it off, or let an edit give it a button or
/// another task; or answer only whom the question named when it was asked.
#[test]
fn a_managers_item_of_an_open_task_is_a_question_unless_its_link_ends_it() {
    let office = Office::new();
    let Kitchen {
        questioning,
        task,
        folder,
        ..
    } = &office.kitchen;
    let own = office.kitchen.question();
    let add = |task: &TaskId, link: Option<&str>| {
        let add = Add {
            what: own.what.clone(),
            recommend: "no".parse().expect("an answer"),
            link: link.map(|pr| Link::PullRequest(pr.parse().expect("a PR"))),
            details: Draft {
                task: Some(Belongs::Task(task.clone())),
                why: Some(own.why.clone()),
                act: Some(vec!["Read the menu.".to_owned()]),
                because: own.because.clone(),
                choices: Some(own.choices.clone()),
                takes: Some("a minute".to_owned()),
                holds: Some(vec!["dry-developer".parse().expect("a member")]),
                ..beside()
            },
            row: None,
            button: None,
            unlike: office.numbers(),
        };
        Desk::ask::<AddRoute, _>(questioning.clone(), MANAGER, &add)
    };
    let linked = add(task, Some(URL)).expect("an item");
    assert_eq!((linked.question, office.kitchen.open()), (None, Vec::new()));

    let item = add(task, None).expect("a question");
    let id = item.question.expect("its question");
    assert_eq!(office.kitchen.open(), [id]);
    let details = item.details.as_ref().expect("its details");
    assert_eq!(
        (details.takes.as_str(), &details.act[..]),
        ("a minute", &["Read the menu.".to_owned()][..])
    );
    let held = folder.store().load(task.as_str()).expect("the task");
    assert_eq!(office.kitchen.raised().holding(&held), []);
    let done = Desk::ask::<DoneRoute, _>(questioning.sending.clone(), MANAGER, &item.n)
        .expect_err("it asks");
    assert!(done.contains("--take-back"), "{done}");
    let start = Act::StartWorkflow {
        repo: "ada/company".parse().expect("a repository"),
        workflow: "release.yml".parse().expect("a workflow's file"),
        branch: "main".to_owned(),
        head: HEAD.parse().expect("a sha"),
        inputs: [].into(),
    };
    for (button, task, stray) in [
        (Some(start), None, "a press of its button"),
        (None, Some(Belongs::None), "another task"),
    ] {
        let edit = Edit {
            n: item.n,
            what: None,
            recommend: None,
            details: Draft {
                task,
                ..Draft::default()
            },
            row: None,
            button,
            no_button: false,
        };
        let refused =
            Desk::ask::<EditRoute, _>(questioning.sending.clone(), MANAGER, &edit)
                .expect_err(stray);
        assert!(
            refused.contains(&format!("{id}, which {stray} would leave open")),
            "{refused}"
        );
    }

    let edit = Edit {
        n: item.n,
        what: None,
        recommend: None,
        details: Draft {
            holds: Some(vec!["dry-peer".parse().expect("a member")]),
            ..Draft::default()
        },
        row: None,
        button: None,
        no_button: false,
    };
    let item = Desk::ask::<EditRoute, _>(questioning.sending.clone(), MANAGER, &edit)
        .expect("an edit");

    let said = office.answers(1, &item, "yes");
    for waiting in [DEVELOPER, PEER] {
        assert!(
            office.last(waiting).text.contains("The menu goes live."),
            "{waiting}"
        );
    }
    assert_eq!(
        office.kept(),
        [(said.id, "The menu goes live.".to_owned(), None)]
    );

    let manager = session(MANAGER);
    let ended = folder.create("Another menu", &manager).id;
    folder
        .append(&ended, &manager, step(Step::Done, "stopped: no menu"), None)
        .expect("it closes");
    let late = add(&ended.parse().expect("a task"), None).expect("an item");
    assert_eq!((late.question, office.kitchen.open()), (None, Vec::new()));
}

/// An item with a link asks no question. Breaks, each in `Questioning::heard()`: read the members alone, or the rows
/// alone; take a closed task's row, or say nothing of one without an owner; keep the managers in; count a member who is
/// off, or say nothing of one among several. And: in `WordMail::send()`, tell the managers nothing of who else got it.
#[test]
fn an_answer_to_an_item_alone_goes_to_who_waits_for_it_too() {
    let mut office = Office::new();
    office.mail.questions.sending.settings = off("dry-architect");
    let Kitchen {
        questioning,
        task,
        folder,
        ..
    } = &office.kitchen;
    let manager = session(MANAGER);
    let closed = folder.create("Another menu", &manager).id;
    let plan = "| task | owner | state |\n|---|---|---|\n| Menu the menu | dry-peer | open |\n| Till the till | | open |\n\
                | Oven the oven | dry-peer, dry-architect | open |\n";
    for of in [task.as_str(), &closed] {
        fs::write(folder.root().join(of).join("plan.md"), plan).expect("a plan");
    }
    folder
        .append(
            &closed,
            &manager,
            step(Step::Done, "stopped: no menu"),
            None,
        )
        .expect("it closes");
    let own = office.kitchen.question();
    let went = |form: u8, holds: &[&str]| {
        let recommend = "no".parse().expect("an answer");
        let details = Draft {
            task: Some(Belongs::Task(task.clone())),
            why: Some(own.why.clone()),
            act: Some(vec!["Read the menu.".to_owned()]),
            because: own.because.clone(),
            choices: Some(own.choices.clone()),
            takes: Some("a minute".to_owned()),
            holds: Some(
                holds
                    .iter()
                    .map(|hold| hold.parse().expect("a hold"))
                    .collect(),
            ),
            ..beside()
        };
        // Logged as it is: an item names no stranger when it is added, and a member may leave later.
        let item = Awaited {
            n: form.into(),
            by: MANAGER.to_owned(),
            at: questioning.sending.clock.now().into(),
            what: own.what.clone(),
            details: Some(details.over(None, &recommend).expect("whole details")),
            recommend,
            link: Some(URL.parse().expect("a PR")),
            run: None,
            button: None,
        };
        let room = &office.kitchen.desk.room;
        room.add(vec![Record::Awaited(item)])
            .expect("an item of the list");
        let item = office.items().pop().expect("the item");
        assert_eq!((item.n, item.question), (form.into(), None));
        let said = office.answers(form, &item, "yes");
        let ids = room.read(|mailroom| {
            mailroom.traffic().sent_since(&said.id.to_string(), said.at)
        });
        let sent = ids.into_iter().map(|id| room.logged(id));
        let sent = sent.map(|sent| {
            assert!(sent.prompts(), "{sent:?}");
            let note = sent
                .text
                .strip_prefix(&said.sentence)
                .expect("the owner's own words");
            (sent.to, sent.notice, note.to_owned())
        });
        sent.collect::<Vec<_>>()
    };
    let managers = |n: u32, note: &str| {
        let note = format!("\nFrom co: this answers item {n}.{note}");
        (vec![MANAGER.to_owned()], false, note)
    };
    let waits = |member: &str| {
        let note = "\nFrom co: the item names you as waiting for this answer.";
        (vec![member.to_owned()], true, note.to_owned())
    };
    let missed = |hold: &str, why: &str| {
        format!("\nFrom co: this answer did not go to {hold}: {why}.")
    };

    assert_eq!(went(1, &[]), [managers(1, "")]);
    assert_eq!(went(2, &["manager"]), [managers(2, "")]);
    let menu = format!("{task}/Menu");
    assert_eq!(
        went(3, &["dry-developer", &menu, "dry-peer"]),
        [
            managers(
                3,
                "\nFrom co: this answer went to dry-developer, dry-peer too."
            ),
            waits(DEVELOPER),
            waits(PEER),
        ]
    );
    let (till, over) = (format!("{task}/Till"), format!("{closed}/Menu"));
    let nobody = [
        missed(&till, "the row has no owner now"),
        missed(&over, "its task is closed"),
        missed("ada", "nobody has that name now"),
        missed("dry-architect", "no message goes to a member who is off"),
    ];
    assert_eq!(
        went(4, &[&till, &over, "ada", "dry-architect"]),
        [managers(4, &nobody.concat())]
    );
    let oven = format!("{task}/Oven");
    let one_off = "\nFrom co: this answer went to dry-peer too.".to_owned()
        + &missed("dry-architect", "no message goes to a member who is off");
    assert_eq!(
        went(5, &[&oven, "dry-architect"]),
        [managers(5, &one_off), waits(PEER)]
    );
}

/// Break: say nothing of an item that is off the list, to the managers or to the owner.
#[test]
fn an_answer_to_an_item_that_left_the_list_meanwhile_says_so() {
    let office = Office::new();
    let sending = office.kitchen.questioning.sending.clone();
    let own = office.kitchen.question();
    let add = Add {
        what: own.what,
        recommend: "no".parse().expect("an answer"),
        link: Some(Link::PullRequest(URL.parse().expect("a PR"))),
        details: Draft {
            task: Some(Belongs::Task(office.kitchen.task.clone())),
            why: Some(own.why),
            act: Some(vec!["Read the menu.".to_owned()]),
            because: own.because,
            choices: Some(own.choices),
            takes: Some("a minute".to_owned()),
            holds: Some(vec!["dry-peer".parse().expect("a member")]),
            ..beside()
        },
        row: None,
        button: None,
        unlike: Vec::new(),
    };
    let item =
        Desk::ask::<AddRoute, _>(office.kitchen.questioning.clone(), MANAGER, &add)
            .expect("an item");
    let word = Word::Answer {
        item: item.n,
        mark: item.mark().expect("a mark"),
        text: "yes".to_owned(),
    };
    let mark = office
        .mail
        .words
        .ask(word.clone(), &[])
        .expect("a sentence")
        .mark;
    let said = office
        .mail
        .words
        .press(SAFARI, 1, word.clone())
        .expect("the word is written");
    Desk::ask::<DoneRoute, _>(sending, MANAGER, &item.n).expect("it is off the list");

    let answer = office.mail.say(inside(SAFARI), &sent(1, mark, word));
    let refused = format!(
        "Question {} left your list before your answer went: {} went to the manager alone.",
        item.n, said.id
    );
    assert_eq!(answer, Worded::Refused(refused));
    let told = office.last(MANAGER).text;
    let note = format!(
        "\nFrom co: item {} left the list before this answer went, so it went to nobody who waited for it.",
        item.n
    );
    assert_eq!(told.strip_prefix(&said.sentence), Some(note.as_str()));
    assert_eq!(office.kitchen.unread(PEER), []);
}

/// Breaks: add it beside the open one; let an item that the asker named hide another; take another question of the task
/// for a like one; take two pull requests for one.
#[test]
fn what_the_owners_list_asks_already_is_shown_and_not_added() {
    let office = Office::new();
    let (id, first) = office.with_the_owner();
    let again = Asking {
        what: "Does the menu go live on Monday?".to_owned(),
        owner: Some(Box::new(beside())),
        ..office.kitchen.question()
    };
    let refused = office
        .kitchen
        .ask(MANAGER, &again)
        .expect_err("one like it is open");
    let shown = format!(
        "\n{}. Does the menu go live? ({}, since ",
        first.n, office.kitchen.task
    );
    assert!(refused.contains(&shown), "{refused}");
    assert!(
        refused.contains("--same-as <n>") && refused.contains("--unlike <n>"),
        "{refused}"
    );
    assert_eq!((office.items().len(), office.kitchen.open()), (1, vec![id]));

    let oven = Asking {
        what: "May the oven be cleaned?".to_owned(),
        ..again.clone()
    };
    office
        .kitchen
        .ask(MANAGER, &oven)
        .expect("another question of the task");

    let other = Asking {
        unlike: vec![first.n],
        ..again
    };
    let second = office
        .kitchen
        .ask(MANAGER, &other)
        .expect("another question")
        .item;
    let second = second.expect("its item");
    let refused = office
        .kitchen
        .ask(MANAGER, &other)
        .expect_err("the second is open too");
    assert!(
        refused.contains(&format!("\n{second}. Does the menu go live on Monday?")),
        "{refused}"
    );
    assert!(!refused.contains("Does the menu go live?"), "{refused}");
    let third = office
        .kitchen
        .ask(PEER, &office.kitchen.question())
        .expect("a question")
        .id;
    let refused = office
        .kitchen
        .act(MANAGER, third, to_owner())
        .expect_err("both are open");
    assert!(refused.contains(&shown), "{refused}");

    let refused = office
        .adds("Does our menu go live today?", None, &[])
        .expect_err("mostly the same words");
    assert!(
        refused.contains(&shown) && !refused.contains("oven"),
        "{refused}"
    );
    let merge = office
        .adds("Merge the new door", Some(URL), &[])
        .expect("other words");
    let refused = office
        .adds(&format!("Read {URL}"), None, &[])
        .expect_err("the same pull request");
    assert!(
        refused.contains(&format!("\n{}. Merge the new door (since ", merge.n)),
        "{refused}"
    );
    let next = "https://github.com/ada/company/pull/999";
    office
        .adds("Merge the new door", Some(next), &[])
        .expect("another pull request");
}

/// Breaks: in `settle()`, leave out who joined; in `take_back()`, tell the asker alone; let an item's edit drop who
/// joined it.
#[test]
fn who_joins_a_question_of_the_list_hears_its_answer_or_that_it_has_none() {
    for ends in [None, Some(MANAGER), Some(DEVELOPER)] {
        let office = Office::new();
        let (id, item) = office.with_the_owner();
        let joined = office
            .joins(PEER, item.n, &["role:architect"])
            .expect("it is open");
        assert_eq!((&joined, office.items()), (&item, vec![item.clone()]));
        let item = office.turned(item.n);
        let said = match ends {
            None => {
                office.answers(1, &item, "yes");
                "yes: The menu goes live."
            }
            Some(member) => {
                office
                    .kitchen
                    .act(member, id, Reply::TakeBack)
                    .expect("it is taken back");
                "without an answer"
            }
        };
        for member in [PEER, ARCHITECT] {
            let told = office.last(member);
            assert!(told.answer && told.text.contains(said), "{told:?}");
        }
        assert_eq!(office.items(), []);
        let gone = office
            .joins(PEER, item.n, &[])
            .expect_err("it left the list");
        assert!(gone.contains("no item"), "{gone}");
    }
}

/// Breaks: in `Questioning::heard()`, leave out who joined; in `Mailroom::hearers()`, name who added it alone; take the
/// item off without a word to who joined.
#[test]
fn who_joins_an_item_without_a_question_hears_how_it_left() {
    let office = Office::new();
    let add = |n: u32| {
        let item = office
            .adds("Merge the new menu", Some(URL), &[])
            .expect("an item");
        office.joins(PEER, item.n, &[]).expect("it is open");
        assert_eq!(item.n, n);
        item
    };
    let item = add(1);
    let said = office.answers(1, &item, "yes");
    let told = office.last(PEER);
    assert!(told.text.starts_with(&said.sentence), "{}", told.text);
    let sending = office.kitchen.questioning.sending.clone();
    Desk::ask::<DoneRoute, _>(sending.clone(), MANAGER, &item.n)
        .expect("it is taken off");
    let told = office.last(PEER);
    assert!(
        told.text.contains("- 1: Merge the new menu"),
        "{}",
        told.text
    );
    assert_eq!(told.wake, Some(Wake::Ride));

    add(2);
    let at = sending.clock.now().into();
    let pr = URL.parse().expect("a PR");
    sending
        .room
        .end_items(&pr, &Ending::Closed, at)
        .expect("it closes");
    for member in [PEER, MANAGER] {
        let told = office.last(member);
        assert!(
            told.text.contains("- 2: Merge the new menu"),
            "{}",
            told.text
        );
    }
}

/// Breaks: in `Questions::end()`, let one that ended with an item wait for nothing, and its row is offered before the
/// owner answered; in `Questions::item_left()`, keep it waiting; in `Questions::answer()`, take the line that names the
/// item for the answer.
#[test]
fn what_waits_for_a_question_waits_for_the_item_that_it_ended_with() {
    let office = Office::new();
    let Kitchen { task, .. } = &office.kitchen;
    let (first, item) = office.with_the_owner();
    let ends = |blocks| {
        let asking = Asking {
            blocks,
            ..office.kitchen.question()
        };
        let id = office.kitchen.ask(PEER, &asking).expect("a question").id;
        let same = Reply::Same { item: item.n };
        office.kitchen.act(LEAD, id, same).expect("it ends");
        id
    };
    let (blocker, named) = (ends(true), ends(false));
    let ids = [blocker, named];
    let asked = |id| {
        office
            .kitchen
            .desk
            .room
            .read(|mailroom| mailroom.questions().get(id).is_some())
    };
    assert_eq!(ids.map(asked), [false; 2], "nobody is asked it any more");

    let told = || {
        TellsQuestions::of(&*office.kitchen.desk.room, slice::from_ref(task))
            .expect("the questions")
    };
    let waiting = told();
    let open: Vec<String> = waiting
        .open(task.as_str())
        .into_iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(open, [first, blocker, named].map(|id| id.to_string()));
    let to: Vec<&str> = waiting.all().map(|raised| raised.to.as_str()).collect();
    assert_eq!(to, ["owner"; 3]);
    assert_eq!(ids.map(|id| waiting.answer(&id).cloned()), [None, None]);

    office.answers(1, &item, "yes");
    let over = told();
    assert!(over.open(task.as_str()).is_empty(), "{over:?}");
    let answered = over.answer(&first).cloned();
    assert!(
        matches!(&answered, Some(raised::Answer::Chosen { say, .. }) if say.as_str() == "yes"),
        "{answered:?}"
    );
    assert_eq!(
        ids.map(|id| over.answer(&id).cloned()),
        [answered.clone(), answered]
    );
}

/// Break: in `Questions::item_left()`, let what ended with the item wait on where a manager took its question back.
#[test]
fn an_item_taken_back_holds_nothing_that_ended_with_it() {
    let office = Office::new();
    let Kitchen { task, .. } = &office.kitchen;
    let (first, item) = office.with_the_owner();
    let id = office
        .kitchen
        .ask(PEER, &office.kitchen.question())
        .expect("a question")
        .id;
    office
        .kitchen
        .act(LEAD, id, Reply::Same { item: item.n })
        .expect("it ends");
    office
        .kitchen
        .act(MANAGER, first, Reply::TakeBack)
        .expect("it is off the list");
    let told = TellsQuestions::of(&*office.kitchen.desk.room, slice::from_ref(task))
        .expect("the questions");
    assert!(told.open(task.as_str()).is_empty(), "{told:?}");
    assert_eq!(told.answer(&id), Some(&raised::Answer::TakenBack));
}

/// An item that asks no question of a task ends none when it goes. Break: count a question as over where it ends with an
/// item, in `Questions::ends()`, and nobody looks at the rows that wait for it once the item goes.
#[test]
fn what_ended_with_an_item_is_over_once_the_item_goes() {
    let office = Office::new();
    let room = &office.kitchen.desk.room;
    let over = || room.read(|mailroom| mailroom.questions().ends());
    let item = office
        .adds("Merge the new menu", Some(URL), &[])
        .expect("an item");
    let id = office
        .kitchen
        .ask(PEER, &office.kitchen.question())
        .expect("a question")
        .id;
    office
        .kitchen
        .act(LEAD, id, Reply::Same { item: item.n })
        .expect("it ends");
    assert_eq!((over(), office.kitchen.open()), (0, vec![id]));

    let sending = office.kitchen.questioning.sending.clone();
    Desk::ask::<DoneRoute, _>(sending, MANAGER, &item.n).expect("it is taken off");
    assert_eq!((over(), office.kitchen.open()), (1, vec![]));
}

/// The compiled tables close T-0008. Break: let any member join any item, and who may not read the task's texts hears
/// what the owner answered there.
#[test]
fn an_item_of_a_closed_task_is_joined_by_its_members_alone() {
    let office = Office::new();
    let manager = session(MANAGER);
    let ids = (0..7).map(|_| office.kitchen.folder.create("Another menu", &manager).id);
    let ids: Vec<String> = ids.collect();
    let closed: TaskId = ids[6].parse().expect("a task's id");
    assert_eq!(closed.as_str(), "T-0008");
    let question = Asking {
        about: closed.as_str().parse().expect("a task"),
        owner: Some(Box::new(beside())),
        ..office.kitchen.question()
    };
    office.kitchen.ask(MANAGER, &question).expect("a question");
    let item = office.items().pop().expect("an item");
    let refused = office
        .joins(PEER, item.n, &[])
        .expect_err("it is no member of the task");
    assert!(
        refused.contains("stays with the members of T-0008"),
        "{refused}"
    );
    let refused = office
        .joins(MANAGER, item.n, &["role:architect"])
        .expect_err("nor is the architect");
    assert!(refused.contains("dry-architect"), "{refused}");
    office
        .joins(MANAGER, item.n, &[])
        .expect("a member of the task");
}

/// Breaks: leave the question open; let its asker hear nothing of the item's answer; let a member who doesn't answer it
/// end it so.
#[test]
fn a_question_that_an_item_asks_already_ends_with_that_item() {
    let office = Office::new();
    let (first, item) = office.with_the_owner();
    let id = office
        .kitchen
        .ask(PEER, &office.kitchen.question())
        .expect("a question")
        .id;
    let same = |n: u32| Reply::Same { item: n };
    let refused = office
        .kitchen
        .act(DEVELOPER, id, same(item.n))
        .expect_err("it is the lead's to answer");
    assert!(refused.contains("is with the"), "{refused}");
    let refused = office
        .kitchen
        .act(LEAD, id, same(99))
        .expect_err("no such item");
    assert!(refused.contains("no item 99"), "{refused}");
    office.kitchen.act(LEAD, id, same(item.n)).expect("it ends");
    assert_eq!(office.kitchen.open(), [first, id], "it waits with the item");
    let told = office.last(PEER);
    let points = format!("item {} of ", item.n);
    assert!(told.answer && told.text.contains(&points), "{}", told.text);

    office.answers(1, &item, "yes");
    assert!(office.kitchen.open().is_empty());
    let told = office.last(PEER);
    assert!(
        told.text.contains("yes: The menu goes live."),
        "{}",
        told.text
    );
}

/// Breaks, each in a fold of `Questions`: leave out its count, and whoever goes by it shows what stood before; or count
/// each record, and a message that is no question moves it.
#[test]
fn the_count_of_the_questions_moves_with_what_they_tell_and_with_nothing_else() {
    let office = Office::new();
    let now = || {
        let changes = office
            .kitchen
            .desk
            .room
            .read(|mailroom| mailroom.questions().changes());
        (office.kitchen.raised(), changes)
    };
    let step = |what: &str, act: &dyn Fn()| {
        let (told, changes) = now();
        act();
        let (told_after, changes_after) = now();
        assert_ne!(told, told_after, "{what}");
        assert_ne!(changes, changes_after, "{what}");
    };
    step("one is asked", &|| {
        office.kitchen.asked();
    });
    let id = office.kitchen.open()[0];
    step("it goes up", &|| {
        office
            .kitchen
            .act(LEAD, id, up("Wait."))
            .expect("it goes up");
    });
    step("it goes to the owner", &|| {
        office
            .kitchen
            .act(MANAGER, id, to_owner())
            .expect("it goes to the owner");
    });
    let item = office.items().pop().expect("an item");
    let same = office.with_the_manager();
    step("another ends with its item", &|| {
        let ends = Reply::Same { item: item.n };
        office.kitchen.act(MANAGER, same, ends).expect("it ends");
    });
    step("the owner answers", &|| {
        drop(office.answers(1, &item, "no"))
    });
    let last = office.kitchen.asked();
    step("one is taken back", &|| {
        office
            .kitchen
            .act(DEVELOPER, last, Reply::TakeBack)
            .expect("its own");
    });

    let (told, changes) = now();
    office.say(
        2,
        Word::Line {
            to: "dry-developer".parse().expect("a name"),
            text: "Go on.".to_owned(),
        },
    );
    assert_eq!(now(), (told, changes));
}

/// Breaks: let a member's words stand for the owner's; refuse it for an item that is like it; ask twice; ask of a point
/// that no decision has; cut words that are too long; or let the lead or the manager answer.
#[test]
fn a_point_built_otherwise_is_asked_of_the_owner_with_what_was_said()
-> Result<(), Box<dyn Error>> {
    let office = Office::new();
    office.kitchen.plan_of(&office.kitchen.task);
    let task = &office.kitchen.task;
    let feature = FeatureName {
        task: Some(task.clone()),
        name: "Menu".to_owned(),
    };
    let talk = FeatureName {
        name: "Talk".to_owned(),
        ..feature.clone()
    };
    let long = "Print the menu on paper. ".repeat(20);
    let decision = Decision {
        id: "P-0001".parse()?,
        at: "2026-12-01T10:00:00+00:00".parse()?,
        said: "2026-12-01".parse()?,
        words: format!("{long}Talk too."),
        settles: "The menu is printed.".to_owned(),
        task: Some(task.to_string()),
        source: "chat:1".parse()?,
        supersedes: None,
        owes_word: false,
        reach: None,
        keeps: None,
        wanted: Some(Wanted::Features(vec![feature.clone(), talk])),
        parts: BTreeMap::from([(feature, "Print the menu on paper".to_owned())]),
        named: Vec::new(),
        word: None,
        message: None,
        question: None,
        by: None,
        asked: None,
    };
    let folder = office.kitchen.folder.root().join("decisions");
    fs::create_dir_all(&folder)?;
    fs::write(
        folder.join("events.jsonl"),
        decision.log_line().line()? + "\n",
    )?;
    let point = |number| PointId {
        decision: decision.id,
        number,
    };
    let change = Change {
        about: format!("{task}/Menu").parse()?,
        point: point(1),
        proposed: "The menu stands on a screen.".to_owned(),
        why: "The printer is late.".to_owned(),
        request: Some(URL.parse()?),
        told: vec![Whom::Role("architect".to_owned())],
    };
    let asks = |change: &Change| {
        Desk::ask::<ChangeRoute, _>(office.kitchen.questioning.clone(), DEVELOPER, change)
    };

    let placed = asks(&change)?;
    let item = office.items().pop().ok_or("an item")?;
    assert_eq!(placed.item, Some(item.n));
    assert_eq!(
        item.what,
        "May it be built otherwise than you said in P-0001.1, so: The menu stands on a screen?"
    );
    let details = item.details.as_ref().ok_or("its details")?;
    assert_eq!(details.why, "You said: “Print the menu on paper”");
    assert_eq!(details.because, "The printer is late.");
    assert_eq!(details.his, Some(His::Decision(decision.id)));
    assert_eq!(asks(&change)?.id, placed.id, "it is asked once");
    let other = Change {
        proposed: "The menu stands on a big screen.".to_owned(),
        ..change.clone()
    };
    assert_ne!(
        asks(&other)?.id,
        placed.id,
        "another proposal is another question"
    );
    let unnamed = Change {
        point: point(2),
        ..change.clone()
    };
    assert!(asks(&unnamed).is_err_and(|why| why.contains("co cuts none of them")));
    let unknown = Change {
        point: point(3),
        ..change
    };
    assert!(asks(&unknown).is_err_and(|why| why.contains("has P-0001.3")));

    for who in [LEAD, MANAGER] {
        assert!(
            office.kitchen.act(who, placed.id, answer("yes")).is_err(),
            "{who}"
        );
    }
    let said = |answer: &str| {
        let raised = office.kitchen.raised();
        raised.answer(&placed.id).map(|given| given.says(answer))
    };
    assert_eq!(said("yes"), None);
    office.answers(1, &item, "yes");
    assert_eq!((said("yes"), said("no")), (Some(true), Some(false)));
    Ok(())
}

/// Puts each difference once. Breaks: take a yes with a condition for one; tell the words of an answered one; ask twice of one that is out or answered; take another word than yes for one; let one that
/// was taken back stand as asked; tell its words to a member who may not read the order; or keep its question on the owner's
/// list once its row is over.
#[test]
fn a_difference_from_an_order_is_asked_of_the_owner() -> Result<(), Box<dyn Error>> {
    let office = Office::new();
    office.kitchen.plan_of(&office.kitchen.task);
    let task = &office.kitchen.task;
    let menu = FeatureName {
        task: Some(task.clone()),
        name: "Menu".to_owned(),
    };
    let order = |id: &str, of: &str| -> Result<Decision, Box<dyn Error>> {
        Ok(Decision {
            id: id.parse()?,
            at: "2026-12-01T10:00:00+00:00".parse()?,
            said: "2026-12-01".parse()?,
            words: "Print the menu. Sing.".to_owned(),
            settles: "The menu is printed.".to_owned(),
            task: Some(of.to_owned()),
            source: "chat:1".parse()?,
            supersedes: None,
            owes_word: true,
            reach: Some(Reach::of(Level::Company, Ends::Replaced)?),
            keeps: None,
            wanted: Some(Wanted::Features(vec![menu.clone()])),
            parts: BTreeMap::new(),
            named: Vec::new(),
            word: None,
            message: None,
            question: None,
            by: None,
            asked: None,
        })
    };
    let differs = |id: &str, proposed: &str| -> Result<Difference, Box<dyn Error>> {
        Ok(Difference {
            id: id.parse()?,
            on: On::Sentence("Print the menu.".to_owned()),
            instead: Instead {
                proposed: proposed.to_owned(),
                why: "the printer is late".to_owned(),
            },
            rows: vec![format!("{task}/Menu").parse()?],
            not_built: false,
            finding: None,
            by: None,
        })
    };
    let word =
        |order: &str, otherwise: Vec<Difference>| -> Result<WordGiven, Box<dyn Error>> {
            Ok(WordGiven {
                order: order.parse()?,
                places: otherwise
                    .iter()
                    .filter(|one| one.not_built)
                    .filter_map(|one| {
                        let On::Sentence(sentence) = &one.on else {
                            return None;
                        };
                        Some(Placed {
                            sentence: sentence.clone(),
                            place: SentencePlace::NotBuilt(one.id),
                            left: vec![sentence.clone()],
                        })
                    })
                    .collect(),
                otherwise,
                again: Vec::new(),
                same: Vec::new(),
                met: Vec::new(),
                dropped: Vec::new(),
                rows: Vec::new(),
                by: LEAD.to_owned(),
                at: "2026-12-01T11:00:00+00:00".parse()?,
            })
        };
    let given = [
        differs("P-0001/d1", "a screen shows it")?,
        differs("P-0001/d2", "a waiter says it")?,
        differs("P-0001/d3", "nobody sees it")?,
        Difference {
            on: On::Sentence("Sing.".to_owned()),
            rows: Vec::new(),
            not_built: true,
            ..differs("P-0001/d4", "it gets no work")?
        },
        Difference {
            by: Some("P-0002=a waiter may say it; fits: the same hall".parse()?),
            ..differs("P-0001/d5", "a waiter says it twice")?
        },
        Difference {
            rows: Vec::new(),
            not_built: true,
            by: Some("P-0002=a waiter may say it; fits: the same hall".parse()?),
            ..differs("P-0001/d6", "P-0002 settles it")?
        },
        Difference {
            by: Some("P-0002=a waiter may say it; fits: the same hall".parse()?),
            ..differs("P-0001/d7", "a waiter sings it")?
        },
        Difference {
            by: Some(
                format!(
                    "P-0002={}; fits: the same hall",
                    "it may be sung ".repeat(30)
                )
                .parse()?,
            ),
            ..differs("P-0001/d8", "a choir sings it")?
        },
    ];
    let lines = [
        order("P-0001", task.as_str())?.log_line(),
        order("P-0002", "T-0008")?.log_line(),
        word("P-0001", given.to_vec())?.line(),
        word("P-0002", vec![differs("P-0002/d1", "a secret")?])?.line(),
    ];
    let lines: Result<Vec<String>, _> = lines.iter().map(|line| line.line()).collect();
    let folder = office.kitchen.folder.root().join("decisions");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("events.jsonl"), lines?.join("\n") + "\n")?;

    let asks = |id: &str| -> Result<QuestionId, String> {
        let differ = Differ {
            difference: id.parse().expect("an id"),
            about: format!("{task}/Menu").parse().expect("a row"),
        };
        Desk::ask::<DifferRoute, _>(office.kitchen.questioning.clone(), LEAD, &differ)
    };
    let stands = |id: &str| -> DifferenceState {
        let id: DifferenceId = id.parse().expect("an id");
        let states = Desk::ask::<StatesRoute, _>(
            office.kitchen.questioning.clone(),
            DEVELOPER,
            &vec![id],
        );
        states.expect("how it stands").of(id)
    };

    assert_eq!(stands("P-0001/d1"), DifferenceState::NotAsked);
    assert!(asks("P-0001/d9").is_err_and(|why| why.contains("nobody gave")));
    let first = asks("P-0001/d1")?;
    let item = office.items().pop().ok_or("an item")?;
    assert_eq!(
        item.what,
        "May it be done otherwise than you said (P-0001/d1), so: a screen shows it?"
    );
    let details = item.details.as_ref().ok_or("its details")?;
    assert_eq!(details.why, "You said: “Print the menu.”");
    assert_eq!(asks("P-0001/d1")?, first, "it is out");
    assert_eq!(stands("P-0001/d1"), DifferenceState::Waits);
    office.answers(1, &item, "yes");
    assert_eq!(stands("P-0001/d1"), DifferenceState::Agreed);
    assert_eq!(asks("P-0001/d1")?, first, "it is answered");

    let second = asks("P-0001/d2")?;
    let item = office.items().pop().ok_or("an item")?;
    let said = office.answers(2, &item, "Yes, but print it too");
    let word = Reply::Word { word: said.id };
    office.kitchen.act(LEAD, second, word)?;
    assert_eq!(stands("P-0001/d2"), DifferenceState::Refused);

    for (id, says) in [
        (
            "P-0001/d5",
            "hold here too (P-0001/d5), so: a waiter says it twice?",
        ),
        ("P-0001/d6", "settle this here too (P-0001/d6)?"),
    ] {
        asks(id)?;
        let item = office.items().pop().ok_or("an item")?;
        assert!(
            item.what.starts_with("Does what you said on ") && item.what.ends_with(says),
            "{}",
            item.what
        );
        let details = item.details.as_ref().ok_or("its details")?;
        assert!(
            details
                .why
                .ends_with(" you had said: “a waiter may say it”"),
            "{}",
            details.why
        );
    }

    let long = asks("P-0001/d8").expect_err("the older words are too long");
    assert!(
        long.contains("the words of P-0002 behind P-0001/d8 are too long"),
        "{long}"
    );

    let newer = Decision {
        supersedes: Some("P-0002".parse()?),
        ..order("P-0003", "T-0008")?
    };
    let log = folder.join("events.jsonl");
    let held = fs::read_to_string(&log)?;
    fs::write(&log, held + &newer.log_line().line()? + "\n")?;
    asks("P-0001/d7")?;
    let item = office.items().pop().ok_or("an item")?;
    assert_eq!(
        item.what,
        "May it be done otherwise than you said (P-0001/d7), so: a waiter sings it?",
        "the older one is over"
    );

    let third = asks("P-0001/d3")?;
    office.kitchen.act(LEAD, third, Reply::TakeBack)?;
    assert_eq!(stands("P-0001/d3"), DifferenceState::NotAsked);
    assert_ne!(asks("P-0001/d3")?, third, "a new one");

    let secret = asks("P-0002/d1")?;
    let wish = asks("P-0001/d4")?;
    let raised = Desk::ask::<RaisedRoute, _>(
        office.kitchen.questioning.clone(),
        DEVELOPER,
        &vec![task.clone()],
    )?;
    let elsewhere = Desk::ask::<RaisedRoute, _>(
        office.kitchen.questioning.clone(),
        DEVELOPER,
        &Vec::new(),
    )?;
    let states = elsewhere.differences().ok_or("how each stands")?;
    assert_eq!(
        states.of("P-0001/d1".parse()?),
        DifferenceState::Agreed,
        "whatever task it was asked under"
    );
    let what = |id: QuestionId| {
        let asked = raised.asked(task.as_str());
        let mut asked = asked.filter(move |one| one.id.question() == Some(id));
        asked.next().and_then(Raised::what).unwrap_or_default()
    };
    assert_eq!(what(secret), format!("a question to {OWNER} is open"));
    let item = office
        .items()
        .into_iter()
        .find(|item| item.what.contains("P-0002/d1"))
        .ok_or("its item")?;
    office.answers(3, &item, "yes");
    assert_eq!(stands("P-0002/d1"), DifferenceState::Agreed);
    let raised_now = Desk::ask::<RaisedRoute, _>(
        office.kitchen.questioning.clone(),
        DEVELOPER,
        &vec![task.clone()],
    )?;
    let answer = raised_now.answer(&secret).ok_or("its answer")?;
    assert_eq!(answer.words(), Some("yes"), "the bare state");
    assert!(
        what(wish).contains("stay without work (P-0001/d4)"),
        "{}",
        what(wish)
    );

    office.mail.deliver()?;
    assert_eq!(
        stands("P-0001/d3"),
        DifferenceState::Waits,
        "its row is open"
    );
    let plan = office
        .kitchen
        .folder
        .root()
        .join(task.as_str())
        .join("plan.md");
    let over = fs::read_to_string(&plan)?.replace("open", "done");
    fs::write(&plan, over)?;
    office.mail.deliver()?;
    assert_eq!(
        stands("P-0001/d3"),
        DifferenceState::NotAsked,
        "its row is over"
    );
    assert_eq!(
        stands("P-0001/d4"),
        DifferenceState::Waits,
        "a wish has no row to rest on"
    );
    assert_eq!(
        stands("P-0001/d1"),
        DifferenceState::Agreed,
        "an answer stays"
    );
    Ok(())
}
