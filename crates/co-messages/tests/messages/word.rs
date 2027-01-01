//! The owner's words: the sentence each form makes, what is refused before anything is written, and the log that alone
//! proves one.

use std::{
    collections::BTreeSet,
    fs::{
        self,
        File,
    },
    io::Write as _,
    os::unix::fs::symlink,
    path::{
        Path,
        PathBuf,
    },
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    At,
    Home,
    MemberName,
    Orbit,
    Refusal,
    StaffLimits,
    TaskId,
    Way,
    WordId,
    daemon::StoreId,
};
use co_fixtures::{
    clock::Hands,
    settings::settings,
};
use co_ledger::decisions::RowName;
use co_messages::{
    awaited::{
        Item,
        Link,
    },
    button::Mark,
    files::{
        FileKind,
        Files,
        Handing,
        LARGEST,
        LaidName,
        MOST,
        NotALaidName,
        Picked,
        Sum,
    },
    word::{
        Came,
        Company,
        Form,
        FormId,
        NotSaid,
        Said,
        Word,
        Words,
    },
};
use co_store::called::called;
use jiff::{
    SignedDuration,
    Timestamp,
};
use tempfile::TempDir;

const SAFARI: &str = "this Mac, Safari";
const NOW: &str = "2026-12-23T18:00:00+00:00";

/// A company of one member, one kind of worker, one open task and one item on its owner's list.
struct Studio {
    item: Mutex<Option<Item>>,
    /// The files of its members' answers and notes; none where the notes do not read.
    files: Mutex<Option<BTreeSet<Sum>>>,
}

impl Company for Studio {
    fn item(&self, n: u32) -> Option<Item> {
        self.item
            .lock()
            .expect("the item")
            .clone()
            .filter(|item| item.n == n)
    }

    fn member(&self, name: &MemberName) -> Result<bool, Refusal> {
        Ok(name.to_string() == "ada")
    }

    fn role(&self, name: &MemberName) -> Result<bool, Refusal> {
        Ok(name.to_string() == "team-lead")
    }

    fn open(&self, task: &TaskId) -> Result<bool, Refusal> {
        Ok(task.to_string() == "T-0001")
    }

    /// The second is closed.
    fn known(&self, task: &TaskId) -> Result<bool, Refusal> {
        Ok(["T-0001", "T-0002"].contains(&task.to_string().as_str()))
    }

    fn files(&self) -> Result<BTreeSet<Sum>, Refusal> {
        let files = self.files.lock().expect("the files").clone();
        files.ok_or_else(|| Refusal::new("a log does not load"))
    }
}

/// The words of the studio in a folder of their own.
struct Desk {
    folder: TempDir,
    studio: Arc<Studio>,
    clock: Arc<Hands>,
    words: Words,
}

impl Desk {
    fn open() -> Desk {
        let folder = tempfile::tempdir().expect("a folder");
        let studio = Arc::new(Studio {
            item: Mutex::new(Some(question("Which colour?"))),
            files: Mutex::new(Some(BTreeSet::new())),
        });
        let clock = Arc::new(Hands::at(at(NOW).into()));
        let words = Desk::words(folder.path(), &studio, &clock);
        Desk {
            folder,
            studio,
            clock,
            words,
        }
    }

    fn words(folder: &Path, studio: &Arc<Studio>, clock: &Arc<Hands>) -> Words {
        Words::open(
            folder,
            studio.clone(),
            settings(StaffLimits::default()),
            clock.clone(),
        )
    }

    /// The words as the next daemon reads them.
    fn again(&self) -> Words {
        Desk::words(self.folder.path(), &self.studio, &self.clock)
    }

    /// Says `word` with the form `form`.
    fn say(&self, form: u8, word: Word) -> Result<Said, NotSaid> {
        self.words.press(SAFARI, form, word)
    }

    /// The sentence `word` makes, with the form `form`.
    fn sentence(&self, form: u8, word: Word) -> String {
        self.say(form, word).expect("the word is written").sentence
    }

    /// The log's text.
    fn log(&self) -> String {
        fs::read_to_string(self.folder.path().join("words.jsonl")).expect("the log")
    }
}

/// The owner's way through a form.
pub(crate) trait Press {
    /// Reads the sentence `word` makes, then says it from `browser` with the form `form`.
    fn press(&self, browser: &str, form: u8, word: Word) -> Result<Said, NotSaid>;
}

impl Press for Words {
    fn press(&self, browser: &str, form: u8, word: Word) -> Result<Said, NotSaid> {
        let asked = self.ask(word.clone(), &[])?;
        self.say(inside(browser), sent(form, asked.mark, word))
    }
}

/// Files that arrive for a word.
pub(crate) trait Arrive {
    /// A file of `bytes` that arrived, by the name `name`.
    fn picked(&self, name: &str, bytes: &[u8]) -> Picked;
}

impl Arrive for Files {
    fn picked(&self, name: &str, bytes: &[u8]) -> Picked {
        let mut incoming = self.receive().expect("a new file");
        incoming.write_all(bytes).expect("its bytes");
        Picked {
            sum: incoming.keep().expect("it is kept").sum,
            name: name.to_owned().into(),
        }
    }
}

/// `word` with the form `n`, read as `mark` says.
pub(crate) fn sent(n: u8, mark: Mark, word: Word) -> Form {
    Form {
        form: form(n),
        word,
        files: Vec::new(),
        mark,
    }
}

/// From `browser`, inside the company's network.
pub(crate) fn inside(browser: &str) -> Came<'_> {
    Came {
        browser,
        way: Way::Inside,
    }
}

fn at(text: &str) -> At {
    text.parse().expect("a moment")
}

fn form(n: u8) -> FormId {
    format!("{n:032x}").parse().expect("a form's number")
}

fn task(id: &str) -> TaskId {
    id.parse().expect("a task")
}

fn name(name: &str) -> MemberName {
    name.parse().expect("a name")
}

fn id(text: &str) -> WordId {
    text.parse().expect("a word's number")
}

/// Item 5 of the owner's list.
fn question(what: &str) -> Item {
    Item {
        n: 5,
        what: what.to_owned(),
        recommend: "yes".parse().expect("an answer"),
        link: None,
        since: at("2026-12-23T10:00:00+00:00"),
        details: None,
        button: None,
        until: None,
        question: None,
    }
}

/// The answer to item 5 as it asked `what`.
fn answer(what: &str, text: &str) -> Word {
    Word::Answer {
        item: 5,
        mark: question(what).mark().expect("a mark"),
        text: text.to_owned(),
    }
}

fn line(text: &str) -> Word {
    Word::Line {
        to: name("ada"),
        text: text.to_owned(),
    }
}

fn about(id: &str, text: &str) -> Word {
    Word::About {
        task: task(id),
        row: None,
        text: text.to_owned(),
    }
}

fn next() -> Word {
    Word::Orbit {
        task: task("T-0001"),
        to: Orbit::Next,
    }
}

/// Break: write the item's text alone, and no reader of the answer knows which pull request it is about.
#[test]
fn an_answer_names_the_pull_request_of_its_item_once() {
    let link = "https://github.com/acme/shop/pull/7";
    for (what, said) in [
        (
            "Parcels arrive on Sundays.",
            "“Parcels arrive on Sundays. https://github.com/acme/shop/pull/7”: yes",
        ),
        (
            "Merge https://github.com/acme/shop/pull/7 now?",
            "“Merge https://github.com/acme/shop/pull/7 now?”: yes",
        ),
    ] {
        let desk = Desk::open();
        let item = Item {
            link: Some(Link::PullRequest(link.parse().expect("a pull request"))),
            ..question(what)
        };
        let word = Word::Answer {
            item: 5,
            mark: item.mark().expect("a mark"),
            text: "yes".to_owned(),
        };
        *desk.studio.item.lock().expect("the item") = Some(item);
        assert_eq!(desk.sentence(1, word), said);
    }
}

/// Break: any sentence.
#[test]
fn each_form_makes_its_sentence() {
    let desk = Desk::open();
    assert_eq!(
        desk.sentence(1, answer("Which colour?", " Blue. ")),
        "“Which colour?”: Blue."
    );
    assert_eq!(
        desk.sentence(2, line("Look here.\r\nNow.")),
        "To ada: Look here.\nNow."
    );
    let text = "Draw a map.".to_owned();
    assert_eq!(
        desk.sentence(3, Word::Task { text }),
        "A new task: Draw a map."
    );
    let role = name("team-lead");
    let more = |more| Word::Staff {
        role: role.clone(),
        more,
    };
    assert_eq!(
        desk.sentence(4, more(true)),
        format!("One more {:#}.", called("team-lead"))
    );
    assert_eq!(
        desk.sentence(5, more(false)),
        format!("Remove one {:#}.", called("team-lead"))
    );
    let assign = |row| Word::Assign {
        member: name("ada"),
        task: task("T-0001"),
        row,
    };
    assert_eq!(desk.sentence(6, assign(None)), "Move ada to T-0001.");
    let free = |on| Word::Free {
        task: task("T-0001"),
        on,
    };
    assert_eq!(
        desk.sentence(7, free(true)),
        "In T-0001, ask me only about critical pull requests."
    );
    assert_eq!(
        desk.sentence(8, free(false)),
        "In T-0001, ask me before every merge."
    );
    assert_eq!(desk.sentence(9, next()), "Move T-0001 to Next.");
    desk.clock.pass(SignedDuration::from_mins(2));
    assert_eq!(desk.sentence(10, Word::Stop), "Stop all work.");
    assert_eq!(
        desk.sentence(18, about("T-0001", " The oven is hot. ")),
        "About T-0001: The oven is hot."
    );
    assert_eq!(desk.sentence(17, Word::GoOn), "Let all work go on.");
    let later = Word::Later {
        item: 5,
        until: at("2026-12-24T09:00:00+01:00"),
    };
    assert_eq!(
        desk.sentence(11, later),
        "Item 5 comes back on 24 December 2026 at 09:00."
    );
    let pause = |on| Word::Pause {
        task: task("T-0001"),
        on,
    };
    assert_eq!(
        desk.sentence(12, pause(true)),
        "Nobody starts anything new in T-0001."
    );
    assert_eq!(desk.sentence(13, pause(false)), "Continue T-0001.");
    let quiet = |on| Word::Quiet { on };
    assert_eq!(
        desk.sentence(14, quiet(true)),
        "This Mac builds one thing at a time, slowly."
    );
    assert_eq!(
        desk.sentence(15, quiet(false)),
        "This Mac builds at full speed."
    );
    let undo = Word::Undo { word: id("W-0009") };
    assert_eq!(desk.sentence(16, undo), "Undo: Move T-0001 to Next.");
    let to_lead = Word::ToLead { word: id("W-0011") };
    assert!(to_lead.by_program() && !to_lead.undoable());
    assert_eq!(
        desk.sentence(25, to_lead),
        "Ask the lead now: About T-0001: The oven is hot."
    );
    let no_comment = Word::ToLead { word: id("W-0009") };
    assert!(matches!(
        desk.words.ask(no_comment, &[]),
        Err(NotSaid::NoComment(_))
    ));
    let row = RowName::try_from("Oven".to_owned()).unwrap();
    assert_eq!(
        desk.sentence(24, assign(Some(row))),
        "Move ada to row Oven of T-0001."
    );
    let cancel = Word::Cancel {
        task: "T-0001".parse().expect("a task"),
        row: "Fee".parse().expect("a row"),
    };
    assert!(cancel.undoable(), "the press drops the row itself");
    assert_eq!(desk.sentence(19, cancel), "Cancel Fee of T-0001.");
    let orders = [
        (
            r#"{"says":"place_task","task":"T-0001","at":3,"base":4}"#,
            "Put T-0001 at place 3 of all tasks.",
        ),
        (
            r#"{"says":"place_row","task":"T-0001","row":"Fee","at":2,"base":0}"#,
            "Put Fee at place 2 in T-0001.",
        ),
        (
            r#"{"says":"set_row","task":"T-0001","row":"Fee","at":1,"base":1}"#,
            "Set Fee of T-0001 to place 1 of all subtasks.",
        ),
        (
            r#"{"says":"unset_row","task":"T-0001","row":"Fee","base":2}"#,
            "Take the place of its own back from Fee of T-0001.",
        ),
    ];
    for (form, (text, sentence)) in (20..).zip(orders) {
        let word: Word = serde_json::from_str(text).expect("a word");
        assert!(
            word.by_program(),
            "the press writes the order itself: {text}"
        );
        assert_eq!(desk.sentence(form, word), sentence);
    }
    let zeroth = r#"{"says":"place_task","task":"T-0001","at":0,"base":4}"#;
    assert!(
        serde_json::from_str::<Word>(zeroth).is_err(),
        "places begin at 1"
    );
}

/// Break: quote a pressed sentence as the owner's text.
#[test]
fn only_what_the_owner_typed_is_quoted_as_typed() {
    let desk = Desk::open();
    let answered = desk
        .say(1, answer("Which colour?", "Blue."))
        .expect("written");
    assert_eq!(answered.typed(), Some("Blue."));
    assert_eq!(
        desk.say(2, line("Look here.")).expect("written").typed(),
        Some("Look here.")
    );
    assert_eq!(desk.say(3, Word::Stop).expect("written").typed(), None);
    assert_eq!(desk.say(4, next()).expect("written").typed(), None);
}

/// Break: write each form that comes, and a press sent again after a lost answer makes a second word.
#[test]
fn the_same_form_sent_twice_is_written_once() {
    let desk = Desk::open();
    let blue = || answer("Which colour?", "Blue.");
    let read = desk.words.ask(blue(), &[]).expect("a sentence").mark;
    let first = desk
        .words
        .say(inside(SAFARI), sent(1, read.clone(), blue()))
        .expect("written");
    *desk.studio.item.lock().expect("the item") = None;
    for words in [&desk.words, &desk.again()] {
        let again = words
            .say(inside(SAFARI), sent(1, read.clone(), blue()))
            .expect("the same word");
        assert_eq!(again, first);
    }
    assert_eq!(desk.log().lines().count(), 1);
    for (browser, word) in [
        (SAFARI, line("Something else.")),
        ("a phone, Safari", blue()),
    ] {
        let other = desk.words.say(inside(browser), sent(1, read.clone(), word));
        assert!(matches!(other, Err(NotSaid::Sent(sent)) if sent == first.id));
    }
}

/// Break: compare no mark of the sentence, and a word goes that reads otherwise than the page showed it.
#[test]
fn a_word_goes_only_as_the_owner_read_it() {
    let desk = Desk::open();
    let read = desk
        .words
        .ask(line(" Look here. "), &[])
        .expect("a sentence");
    assert_eq!(read.sentence, "To ada: Look here.");
    let other = desk.words.say(
        inside(SAFARI),
        sent(1, read.mark.clone(), line("Look there.")),
    );
    assert!(matches!(other, Err(NotSaid::Reworded)));
    let stop = desk
        .words
        .say(inside(SAFARI), sent(1, read.mark.clone(), Word::Stop));
    assert!(matches!(stop, Err(NotSaid::Reworded)));
    assert_eq!(desk.log(), "");
    desk.words
        .say(inside(SAFARI), sent(1, read.mark, line("Look here.")))
        .expect("as read");
}

/// Break: compare no mark, and "Yes." answers a question the owner never read; or name a command to the owner.
#[test]
fn an_answer_to_an_item_that_changed_is_refused() {
    let desk = Desk::open();
    *desk.studio.item.lock().expect("the item") =
        Some(question("Which colour for the door?"));
    assert!(matches!(
        desk.say(1, answer("Which colour?", "Blue.")),
        Err(NotSaid::Changed(5))
    ));
    *desk.studio.item.lock().expect("the item") = None;
    let gone = desk
        .say(1, answer("Which colour?", "Blue."))
        .expect_err("it is off the list");
    assert!(matches!(gone, NotSaid::Gone(_)), "{gone}");
    assert_eq!(
        gone.to_string(),
        "item 5 is not on your list any more: it was answered or taken off"
    );
    assert_eq!(desk.log(), "");
}

/// Break: look for a credential in the text as it stands alone, and one with an unseen mark in it is written down.
#[test]
fn a_text_with_a_credential_is_refused_and_stands_nowhere() {
    let desk = Desk::open();
    let key = format!("made-up-key-{}", "a1".repeat(20));
    let split = key.replacen("a1", "a\u{200b}1", 1);
    for text in [&key, &split] {
        let refused = desk
            .say(1, line(&format!("Use {text} there.")))
            .expect_err("a credential");
        assert!(matches!(refused, NotSaid::Secret));
        assert!(!refused.to_string().contains("a1a1"), "{refused}");
    }
    assert_eq!(desk.log(), "");
}

/// Break: any of the checks on what a word names or on its text.
#[test]
fn a_word_that_cannot_hold_is_refused_before_it_is_written() {
    let desk = Desk::open();
    let far = |until: &str| Word::Later {
        item: 5,
        until: at(until),
    };
    let stranger = Word::Line {
        to: name("bob"),
        text: "Look.".to_owned(),
    };
    let closed = Word::Pause {
        task: task("T-0002"),
        on: true,
    };
    let kind = Word::Staff {
        role: name("wizard"),
        more: true,
    };
    let nobody = Word::Assign {
        member: name("bob"),
        task: task("T-0001"),
        row: None,
    };
    let nowhere = Word::Assign {
        member: name("ada"),
        task: task("T-0002"),
        row: None,
    };
    assert!(matches!(desk.say(1, stranger), Err(NotSaid::NoMember(_))));
    assert!(matches!(desk.say(1, nobody), Err(NotSaid::NoMember(_))));
    assert!(matches!(desk.say(1, nowhere), Err(NotSaid::NotOpen(_))));
    assert!(matches!(desk.say(1, closed), Err(NotSaid::NotOpen(_))));
    assert!(matches!(desk.say(1, kind), Err(NotSaid::NoRole(_))));
    assert!(matches!(desk.say(1, far(NOW)), Err(NotSaid::Past(_))));
    assert!(matches!(
        desk.say(1, far("2027-01-22T18:00:01+00:00")),
        Err(NotSaid::Far(_))
    ));
    assert!(matches!(desk.say(1, line(" \n ")), Err(NotSaid::Empty)));
    assert!(matches!(
        desk.say(1, line("a\u{1b}[2J")),
        Err(NotSaid::Control)
    ));
    assert!(matches!(
        desk.say(1, line(&"a".repeat(4_001))),
        Err(NotSaid::Long(4_001))
    ));
    assert_eq!(desk.log(), "");
    desk.say(1, line(&"é".repeat(4_000)))
        .expect("as long as it may be");
}

/// Break: check the task of the kinds that change one alone, and a place or a cancel goes for a task that ended.
#[test]
fn a_word_that_names_an_ended_task_is_refused_whatever_its_kind() {
    let desk = Desk::open();
    let row = r#""row":"Oven""#;
    for kind in [
        r#""says":"assign","member":"ada""#.to_owned(),
        r#""says":"free","on":true"#.to_owned(),
        r#""says":"orbit","to":"now""#.to_owned(),
        format!(r#""says":"row_orbit",{row},"to":"now""#),
        format!(r#""says":"cancel",{row}"#),
        r#""says":"place_task","at":1,"base":1"#.to_owned(),
        format!(r#""says":"place_row",{row},"at":1,"base":1"#),
        format!(r#""says":"set_row",{row},"at":1,"base":1"#),
        format!(r#""says":"unset_row",{row},"base":1"#),
        r#""says":"pause","on":true"#.to_owned(),
    ] {
        let word: Word =
            serde_json::from_str(&format!(r#"{{{kind},"task":"T-0002"}}"#)).expect(&kind);
        assert!(
            matches!(desk.say(1, word), Err(NotSaid::NotOpen(_))),
            "{kind}"
        );
    }
}

/// Break: let any word be taken back, and a message to a member is, though it was read.
#[test]
fn only_a_change_of_a_record_is_taken_back() {
    let desk = Desk::open();
    desk.say(1, line("Look here.")).expect("written");
    desk.say(2, Word::Stop).expect("written");
    desk.say(3, next()).expect("written");
    desk.say(4, Word::Undo { word: id("W-0003") })
        .expect("written");
    for fixed in ["W-0001", "W-0002", "W-0004"] {
        let undo = Word::Undo { word: id(fixed) };
        assert!(
            matches!(desk.say(5, undo), Err(NotSaid::Fixed(_))),
            "{fixed}"
        );
    }
    let undo = Word::Undo { word: id("W-0009") };
    assert!(matches!(desk.say(5, undo), Err(NotSaid::NoWord(_))));
}

/// Break: ten words a minute, and a list of eighteen items stops halfway; count from the last word, or a stop's among
/// them.
#[test]
fn a_browser_says_sixty_words_a_minute_and_always_stop() {
    let desk = Desk::open();
    for form in 1..=18 {
        desk.say(form, line("Look here.")).expect("a whole list");
    }
    desk.clock.pass(SignedDuration::from_millis(20_500));
    for form in 19..=60 {
        desk.say(form, line("Look here.")).expect("written");
    }
    let refused = desk.say(61, line("Look here.")).expect_err("one too many");
    assert!(matches!(refused, NotSaid::Often(40)), "{refused}");
    assert!(
        refused.to_string().ends_with("Try again in 40 seconds"),
        "{refused}"
    );
    desk.words
        .press("a phone, Safari", 62, line("Look here."))
        .expect("another browser");
    desk.say(63, Word::Stop).expect("a stop is always written");
    desk.clock.pass(SignedDuration::from_secs(39));
    let refused = desk
        .say(61, line("Look here."))
        .expect_err("a second too early");
    assert!(matches!(refused, NotSaid::Often(1)), "{refused}");
    desk.clock.pass(SignedDuration::from_secs(1));
    desk.say(61, line("Look here."))
        .expect("the first ones are a minute old");
}

/// Break: number the words anew at each start, and one number names two words.
#[test]
fn a_word_keeps_its_number_over_a_restart() {
    let desk = Desk::open();
    let first = desk.say(1, line("Look here.")).expect("written");
    let words = desk.again();
    assert_eq!(first.id, id("W-0001"));
    assert_eq!(words.get(first.id).expect("the first word"), first);
    let second = words.press(SAFARI, 2, next()).expect("written");
    assert_eq!(second.id, id("W-0002"));
    assert!(matches!(words.get(id("W-0003")), Err(NotSaid::NoWord(_))));
}

/// Break: read the cut line as one, or leave it there, and the next word stands on it.
#[test]
fn a_line_cut_short_as_the_daemon_stopped_is_dropped() {
    let desk = Desk::open();
    let first = desk.say(1, line("Look here.")).expect("written");
    let whole = desk.log();
    desk.say(2, line("Look there.")).expect("written");
    let cut = desk.log();
    fs::write(
        desk.folder.path().join("words.jsonl"),
        &cut[..cut.len() - 9],
    )
    .expect("the cut");
    let words = desk.again();
    assert_eq!(desk.log(), whole);
    assert_eq!(words.get(first.id).expect("the first word"), first);
    assert_eq!(
        words
            .press(SAFARI, 2, line("Look there."))
            .expect("sent again")
            .id,
        id("W-0002")
    );
}

/// Break: number a line by its place, and a word taken out by hand gives its number to the next.
#[test]
fn a_log_with_a_line_taken_out_shows_and_takes_no_word() {
    let desk = Desk::open();
    for form in 1..=3 {
        desk.say(form, line("Look here.")).expect("written");
    }
    let log = desk.log();
    let kept: Vec<&str> = log
        .lines()
        .enumerate()
        .filter(|(n, _)| *n != 1)
        .map(|(_, l)| l)
        .collect();
    fs::write(
        desk.folder.path().join("words.jsonl"),
        kept.join("\n") + "\n",
    )
    .expect("the log");
    let words = desk.again();
    assert!(matches!(words.get(id("W-0001")), Err(NotSaid::Closed(_))));
    assert!(matches!(
        words.press(SAFARI, 4, Word::Stop),
        Err(NotSaid::Closed(_))
    ));
}

/// Break: append without a look at the file, and a line written by hand becomes the word before the next.
#[test]
fn a_line_written_beside_the_daemon_is_no_word() {
    let desk = Desk::open();
    desk.say(1, line("Look here.")).expect("written");
    let forged = desk.log().replace("W-0001", "W-0002");
    fs::write(desk.folder.path().join("words.jsonl"), desk.log() + &forged)
        .expect("the log");
    assert!(matches!(
        desk.words.get(id("W-0002")),
        Err(NotSaid::NoWord(_))
    ));
    assert!(matches!(desk.say(2, next()), Err(NotSaid::Log(_))));
}

/// Break: read the form strictly, and one a later co wrote closes the whole log to this one.
#[test]
fn a_form_of_a_later_co_keeps_its_number_and_its_sentence() {
    let desk = Desk::open();
    desk.say(1, Word::Stop).expect("written");
    let later = desk
        .log()
        .replace(r#"{"says":"stop"}"#, r#"{"says":"sing","song":"a tune"}"#);
    assert_ne!(later, desk.log());
    fs::write(desk.folder.path().join("words.jsonl"), later).expect("the log");
    let said = desk.again().get(id("W-0001")).expect("the word");
    assert_eq!(said.sentence, "Stop all work.");
    assert_eq!((said.word.clone(), said.typed()), (None, None));
}

/// Break: ask for an open task, and nothing can be said about one that ended too early; or ask for none, and a sentence
/// goes to a task that isn't there.
#[test]
fn a_sentence_is_about_any_task_there_is() {
    let desk = Desk::open();
    assert_eq!(
        desk.sentence(1, about("T-0002", "Still broken.")),
        "About T-0002: Still broken."
    );
    let refused = desk
        .say(2, about("T-0009", "Hello?"))
        .expect_err("no such task");
    assert_eq!(refused.to_string(), "there is no task T-0009");
    assert!(matches!(
        desk.say(3, about("T-0001", " ")),
        Err(NotSaid::Empty)
    ));
}

/// Breaks: take a line without a way, or with one this co does not know, for one from inside; or drop the way on the
/// way to the log.
#[test]
fn a_word_that_names_no_way_it_knows_came_over_the_internet() {
    let desk = Desk::open();
    desk.say(1, line("Look here.")).expect("written");
    let way = |log: String| {
        fs::write(desk.folder.path().join("words.jsonl"), log).expect("the log");
        desk.again().get(id("W-0001")).expect("the word").way
    };
    let written = desk.log();
    assert_eq!(way(written.clone()), Way::Inside);
    let field = r#""way":"inside","#;
    assert!(written.contains(field), "{written}");
    assert_eq!(way(written.replace(field, "")), Way::Internet);
    assert_eq!(
        way(written.replace(field, r#""way":"a tunnel","#)),
        Way::Internet
    );
}

/// Breaks: let a sentence about a task end a hold; or refuse to put one on record.
#[test]
fn a_sentence_about_a_task_ends_no_hold() {
    let desk = Desk::open();
    let sentence = desk.say(1, about("T-0001", "Go on.")).expect("written");
    assert_eq!(sentence.quote(), Ok("Go on."));
    assert_eq!(
        sentence.lifts().map_err(|why| why.to_string()),
        Err(format!(
            "W-0001 is about T-0001: only a line to the {} lifts",
            called("manager")
        ))
    );
}

impl Desk {
    /// Says `word` with `files`, with the form `n`.
    fn send(&self, n: u8, word: Word, files: Vec<Picked>) -> Result<Said, NotSaid> {
        let mark = self.words.ask(word.clone(), &files)?.mark;
        let form = Form {
            files,
            ..sent(n, mark, word)
        };
        self.words.say(inside(SAFARI), form)
    }

    fn files(&self) -> Files {
        Files::beside(self.folder.path())
    }

    /// A file of `bytes` that arrived, by the name `name`.
    fn picked(&self, name: &str, bytes: &[u8]) -> Picked {
        self.files().picked(name, bytes)
    }
}

/// Break: take the kind or the size from the page, or keep no file with the word.
#[test]
fn a_word_keeps_the_files_it_was_sent_with() {
    let desk = Desk::open();
    let note = desk.picked("note.md", b"# Blue");
    let said = desk
        .send(1, line("Look here."), vec![note.clone()])
        .expect("written");
    assert_eq!(
        (said.sentence.as_str(), said.typed()),
        ("To ada: Look here.", Some("Look here."))
    );
    let [file] = said.files.as_slice() else {
        panic!("{:?}", said.files)
    };
    assert!(note.names(file));
    assert_eq!((file.kind, file.size), (FileKind::Text, 6));
    assert_eq!(desk.again().get(said.id).expect("the word"), said);
    let mark = desk
        .words
        .ask(line("Look here."), &[])
        .expect("a sentence")
        .mark;
    let other = desk
        .words
        .say(inside(SAFARI), sent(1, mark, line("Look here.")));
    assert!(
        matches!(other, Err(NotSaid::Sent(sent)) if sent == said.id),
        "{other:?}"
    );
}

/// Break: quote the program's "a file" as what the owner typed.
#[test]
fn files_without_a_text_are_a_word_that_quotes_nothing() {
    let desk = Desk::open();
    let note = desk.picked("note.md", b"# Blue");
    let one_file = vec![note.clone()];
    let one = desk.send(1, line(" "), one_file.clone()).expect("written");
    assert_eq!(
        (one.sentence.as_str(), one.typed()),
        ("To ada: a file", None)
    );
    assert!(one.quote().is_err());
    let two = desk
        .send(2, line(""), vec![note.clone(), note])
        .expect("written");
    assert_eq!(two.sentence, "To ada: 2 files");
    let answer = desk
        .send(3, answer("Which colour?", ""), one_file)
        .expect("written");
    let Some(Word::Answer { item, .. }) = answer.word else {
        panic!("{answer:?}")
    };
    assert_eq!(
        desk.words.answers().expect("the answers")[&item][0].text,
        "a file"
    );
}

/// Break: write the word down first, and it names a file nobody can open.
#[test]
fn a_word_whose_files_do_not_go_is_not_written() {
    let desk = Desk::open();
    let note = desk.picked("note.md", b"# Blue");
    let missing = Picked {
        sum: "a".repeat(64).parse().expect("a sum"),
        ..note.clone()
    };
    let lost = desk.send(1, line("Look."), vec![missing]);
    assert!(matches!(lost, Err(NotSaid::NoFile(_))), "{lost:?}");
    let many = desk.send(1, line("Look."), vec![note.clone(); MOST + 1]);
    assert!(matches!(many, Err(NotSaid::Many(11))), "{many:?}");
    let bare = desk.send(1, Word::Stop, vec![note]);
    assert!(matches!(bare, Err(NotSaid::Bare)), "{bare:?}");
    assert_eq!(desk.log(), "");
}

/// Breaks: refuse a file of a kind that a later `co` wrote, and no word is taken or shown; or leave it out, and the file
/// is gone a day later.
#[test]
fn a_file_of_a_later_co_s_kind_keeps_its_word_and_stays() {
    let desk = Desk::open();
    let sent = desk.picked("a.txt", b"sent");
    desk.send(1, line("Look."), vec![sent.clone()])
        .expect("written");
    let later = desk
        .log()
        .replace(r#""kind":"text""#, r#""kind":"hologram""#);
    assert_ne!(later, desk.log());
    fs::write(desk.folder.path().join("words.jsonl"), later).expect("the log");
    let folder = desk.folder.path().join("files");
    let named = folder.join(format!("{}.hologram", sent.sum));
    fs::rename(folder.join(format!("{}.txt", sent.sum)), &named).expect("its later name");
    let then = Timestamp::from(at(NOW)) - SignedDuration::from_hours(25);
    let file = File::options().append(true).open(&named).expect("it opens");
    file.set_modified(then.into()).expect("its time");

    let words = desk.again();
    let said = words.get(id("W-0001")).expect("the word");
    assert_eq!(
        (said.files[0].kind, &said.files[0].sum),
        (FileKind::Other, &sent.sum)
    );
    words.room().expect("the files read");
    assert_eq!(
        desk.files().path(&sent.sum).expect("the folder reads"),
        Some(named)
    );
}

/// Break: count the disk alone, and refused answers fill it.
#[test]
fn a_file_has_room_while_fewer_than_ten_of_the_largest_wait() {
    let desk = Desk::open();
    let room = || desk.words.room().expect("the files read");
    let folder = desk.folder.path().join("files");
    assert!(room());
    for n in 0..10 {
        assert!(room(), "{n} wait");
        let file = File::create(folder.join(format!("{n:064}.bin"))).expect("a file");
        file.set_len(LARGEST).expect("its length");
        file.set_modified(Timestamp::from(at(NOW)).into())
            .expect("its time");
    }
    assert!(!room(), "ten wait");
}

/// Breaks: delete by age alone, or by the words alone, and a file of the talk is gone a day later; or take notes that do
/// not read for none.
#[test]
fn a_file_no_word_or_answer_names_goes_after_a_day() {
    let desk = Desk::open();
    let (sent, left) = (
        desk.picked("sent.txt", b"sent"),
        desk.picked("left.txt", b"left"),
    );
    let answered = desk.picked("answered.txt", b"answered");
    desk.send(1, line("Look."), vec![sent.clone()])
        .expect("written");
    let half = desk.folder.path().join("files/00.part");
    fs::write(&half, "half").expect("a file cut short");
    let age = |hours: i64| {
        let then = Timestamp::from(at(NOW)) - SignedDuration::from_hours(hours);
        for entry in fs::read_dir(desk.folder.path().join("files")).expect("the files") {
            let file = File::options()
                .append(true)
                .open(entry.expect("a file").path())
                .expect("it opens");
            file.set_modified(then.into()).expect("its time");
        }
    };
    let held = |picked: &Picked| {
        desk.files()
            .get(&picked.sum)
            .expect("the folder reads")
            .is_some()
    };
    age(0);
    assert!(desk.words.room().expect("the files read"));
    assert!(held(&sent) && held(&left) && half.exists());
    age(2);
    desk.words.room().expect("the files read");
    assert!(held(&left) && !half.exists());
    age(25);
    let files = |files| *desk.studio.files.lock().expect("the files") = files;
    files(None);
    desk.words.room().expect("the files read");
    assert!(held(&answered) && held(&left), "a note may carry them");
    files(Some(BTreeSet::from([answered.sum.clone()])));
    desk.words.room().expect("the files read");
    assert!(held(&sent) && held(&answered) && !held(&left));
}

/// The folder of what members' commands keep.
struct Commands {
    home: TempDir,
    /// The members' own.
    folder: PathBuf,
    handing: Handing,
}

impl Commands {
    fn open() -> Commands {
        let root = tempfile::tempdir().expect("a folder");
        let (home, store) = (
            Home::at(root.path()),
            StoreId::of(root.path()).expect("the store"),
        );
        Commands {
            folder: home.members_dir(&store),
            handing: Handing::of(&home, &store),
            home: root,
        }
    }

    /// Where what is laid as `name` lies.
    fn path(&self, name: &str) -> PathBuf {
        self.folder.join("files").join(name)
    }

    /// The names of what is laid, in their order.
    fn laid(&self) -> BTreeSet<String> {
        let listed = fs::read_dir(self.folder.join("files")).expect("the folder");
        let name = |entry: fs::DirEntry| entry.file_name().into_string().expect("a name");
        listed.map(|entry| name(entry.expect("an entry"))).collect()
    }
}

/// Breaks: hand on the member's own file, which it can still write to; take it without asking for room; or leave what was
/// laid.
#[test]
fn a_member_s_file_is_copied_where_there_is_room_and_what_was_laid_goes() {
    let desk = Desk::open();
    let commands = Commands::open();
    let one = commands.handing.lay(&b"# Blue"[..]).expect("it is laid");
    let stored = desk
        .words
        .take(&commands.handing, &one.name)
        .expect("it reads")
        .expect("room");
    fs::write(commands.path(&one.name.to_string()), "red").expect("a later text");
    let kept = desk
        .files()
        .path(&stored.sum)
        .expect("the folder reads")
        .expect("it is stored");
    assert_eq!(
        (
            fs::read_to_string(kept).expect("its text").as_str(),
            stored.kind
        ),
        ("# Blue", FileKind::Text)
    );

    let folder = desk.folder.path().join("files");
    for n in 0..10 {
        let file = File::create(folder.join(format!("{n:064}.bin"))).expect("a file");
        file.set_len(LARGEST).expect("its length");
        file.set_modified(Timestamp::from(at(NOW)).into())
            .expect("its time");
    }
    assert_eq!(
        desk.words
            .take(&commands.handing, &one.name)
            .expect("it reads"),
        None
    );
    drop(one);
    assert!(commands.laid().is_empty());
}

/// Breaks: follow a link, or take a file for its second name, and a member hands over what it cannot read; take one that is
/// too long; or take a text for a name, and it leads out of the folder.
#[test]
fn only_a_file_that_was_laid_is_taken() {
    let desk = Desk::open();
    let commands = Commands::open();
    let (linked, named, long) = (
        commands.handing.lay(&b"a"[..]).expect("it is laid"),
        commands.handing.lay(&b"b"[..]).expect("it is laid"),
        commands.handing.lay(&b"c"[..]).expect("it is laid"),
    );
    let at = |name: &LaidName| commands.path(&name.to_string());
    let elsewhere = |name: &str| {
        let path = commands.home.path().join(name);
        fs::write(&path, "elsewhere").expect("a file");
        path
    };
    for name in [&linked.name, &named.name] {
        fs::remove_file(at(name)).expect("it goes");
    }
    symlink(elsewhere("one.txt"), at(&linked.name)).expect("a link");
    fs::hard_link(elsewhere("two.txt"), at(&named.name)).expect("a second name");
    let grown = File::options()
        .write(true)
        .open(at(&long.name))
        .expect("it opens");
    grown.set_len(LARGEST + 1).expect("its length");
    for (name, why) in [
        (&linked.name, "a link"),
        (&named.name, "a second name"),
        (&long.name, "too long"),
    ] {
        assert!(
            matches!(
                desk.words.take(&commands.handing, name),
                Err(NotSaid::Files(_))
            ),
            "{why}"
        );
    }
    assert_eq!(
        fs::read_dir(desk.folder.path().join("files"))
            .expect("the files")
            .count(),
        0
    );
    for text in ["../words.jsonl", "", &"A".repeat(32), &"a".repeat(33)] {
        assert_eq!(text.parse::<LaidName>(), Err(NotALaidName), "{text}");
    }
}

/// Break: go by the path of the folder.
#[test]
fn no_link_in_the_place_of_the_members_folder_is_followed() {
    let desk = Desk::open();
    for swapped in ["files", ""] {
        let commands = Commands::open();
        let laid = commands.handing.lay(&b"mine"[..]).expect("it is laid");
        let elsewhere = commands.home.path().join("elsewhere");
        let folder = commands.folder.join(swapped);
        let name = laid.name.to_string();
        let path = commands.path(&name);
        let file = File::options().write(true).open(&path).expect("it opens");
        let then = Timestamp::from(at(NOW)) - SignedDuration::from_hours(2);
        file.set_modified(then.into()).expect("its time");
        fs::rename(&folder, &elsewhere).expect("it moves");
        symlink(&elsewhere, folder.components().as_path()).expect("a link");
        assert!(
            matches!(
                desk.words.take(&commands.handing, &laid.name),
                Err(NotSaid::Files(_))
            ),
            "`{swapped}`"
        );
        assert!(path.exists(), "`{swapped}`: what lies elsewhere stays");
    }
}

/// Breaks: leave what a killed command laid; delete what nobody laid; or stop at a folder with such a name.
#[test]
fn what_a_command_left_goes_after_an_hour() {
    let desk = Desk::open();
    let commands = Commands::open();
    let fresh = commands.handing.lay(&b"fresh"[..]).expect("it is laid");
    let (left, other) = ("a".repeat(32), "notes.txt".to_owned());
    for (name, hours) in [(&fresh.name.to_string(), 0), (&left, 2), (&other, 2)] {
        let file = File::options()
            .create(true)
            .append(true)
            .open(commands.path(name))
            .expect("a file");
        let then = Timestamp::from(at(NOW)) - SignedDuration::from_hours(hours);
        file.set_modified(then.into()).expect("its time");
    }
    let folder = "b".repeat(32);
    fs::create_dir(commands.path(&folder)).expect("a folder");
    let old = File::open(commands.path(&folder)).expect("it opens");
    let then = Timestamp::from(at(NOW)) - SignedDuration::from_hours(2);
    old.set_modified(then.into()).expect("its time");
    desk.words
        .take(&commands.handing, &fresh.name)
        .expect("it reads")
        .expect("room");
    assert_eq!(
        commands.laid(),
        BTreeSet::from([fresh.name.to_string(), other, folder])
    );
}
