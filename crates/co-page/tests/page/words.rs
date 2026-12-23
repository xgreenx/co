//! `page.words`: whom each of the owner's words reached, who read it, and what they answered.

use std::sync::{Arc, Mutex};

use co_core::daemon::Serves as _;
use co_core::{Build, Config, MemberName, Refusal, StaffLimits, SystemClock, TaskId};
use co_messages::awaited::Item;
use co_messages::messages::mailroom::{History, Mailroom};
use co_messages::messages::record::{MessageId, Record, Sent};
use co_messages::messages::room::Room;
use co_messages::word::{Company, PauseNotices, Word, WordMail, Words};
use co_page::words::{Heard, HeardWord, OwnerWords, WordReader, WordsRoute};
use co_store::store::Store;

use crate::day::{Page, assigned, at};

const DEV: &str = "local_dev";

/// A company that has every member, kind of worker and task a word names.
struct Everybody;

impl Company for Everybody {
    fn item(&self, _: u32) -> Option<Item> {
        None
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
}

/// The owner's words, their messages and the route over both.
struct Said {
    page: Page,
    mail: WordMail,
}

impl Said {
    fn open() -> Said {
        let page = Page::open();
        page.log("T-0001", 1, "local_manager", assigned("developer", DEV, "dev-1"));
        let Config { approvals, routing, .. } = Config::load(&Build::compiled()).expect("the settings");
        let folder = page.home.path().join("words");
        let words = Words::open(&folder, Arc::new(Everybody), approvals, Arc::new(SystemClock));
        let history = History {
            tasks: "0f1e2d".into(),
            log: Vec::new(),
        };
        let folder = page.home.path().join("messages");
        let room = Room::of(Mailroom::start(&folder, &history, at(0)).expect("a start"));
        let room = Arc::new(room);
        let mail = WordMail {
            words: Arc::new(words),
            room: Arc::clone(&room),
            staff: page.days.staff.clone(),
            limits: Arc::new(StaffLimits::default()),
            pause: PauseNotices {
                room,
                staff: page.days.staff.clone(),
                store: Arc::new(Store::folder(page.home.path().join("tasks"))),
                clock: Arc::new(SystemClock),
                turn: Mutex::default(),
            },
            routing,
            clock: Arc::new(SystemClock),
        };
        Said { page, mail }
    }

    /// Writes a line to dev-1 down as the word `n` from a browser of its own, without sending it.
    fn say(&self, n: usize, text: &str) {
        let word = Word::Line {
            to: "dev-1".parse().expect("a name"),
            text: text.to_owned(),
        };
        let mark = self.mail.words.ask(word.clone()).expect("a sentence").mark;
        let form = format!("{n:032x}").parse().expect("a form's number");
        let browser = format!("browser {n}");
        self.mail.words.say(&browser, form, &mark, word).expect("a word");
    }

    /// Answers `item`, a message of the word `word`, as the developer.
    fn answer(&self, word: &HeardWord, item: MessageId, text: &str) {
        let answer = Sent {
            id: self.mail.room.read(Mailroom::next_id),
            at: at(60),
            sender: DEV.to_owned(),
            name: "dev-1".to_owned(),
            to: vec![word.id.to_string()],
            address: "owner".to_owned(),
            text: text.to_owned(),
            meeting: None,
            notice: false,
            no_deadline: false,
            answer: true,
            reply: Some(item),
            moved_from: None,
            asks_back: false,
            follows: None,
            offer: false,
            wake: None,
        };
        self.mail.room.add(vec![Record::Sent(answer)]).expect("the answer");
    }

    fn heard(&self) -> Heard {
        let route = OwnerWords {
            words: Arc::clone(&self.mail.words),
            room: Arc::clone(&self.mail.room),
            staff: Arc::clone(&self.page.days.staff),
            screens: Arc::clone(&self.page.days.screens),
        };
        route.serve(()).expect("an answer")
    }
}

fn reader(member: &str, asked: bool, read: bool) -> WordReader {
    WordReader {
        member: Some(member.parse().expect("a name")),
        asked,
        read,
    }
}

/// Break: answer the copy as read once the member read its own message, or leave the answer out.
#[test]
fn a_word_shows_who_got_it_who_read_it_and_what_came_back() {
    let said = Said::open();
    said.say(1, "is the oven off?");
    let first = || said.heard().words.remove(0);
    assert_eq!(first().sentence.as_str(), "To dev-1: is the oven off?");
    assert_eq!(first().readers, []);

    said.mail.deliver().expect("it goes");
    let manager = first().readers.pop().expect("the manager's copy");
    assert!(!manager.asked && !manager.read, "{manager:?}");
    assert_eq!(first().readers, [reader("dev-1", true, false), manager.clone()]);

    let item = said
        .mail
        .room
        .read(|mailroom| mailroom.inbox(DEV).unread().next().map(|sent| sent.id));
    let item = item.expect("the message");
    said.mail.room.mark_read(DEV, &[item], at(30)).expect("a read");
    assert_eq!(first().readers, [reader("dev-1", true, true), manager]);

    said.answer(&first(), item, "It is.\nAnd it is clean.");
    let [answer] = first().answers.try_into().expect("one answer");
    assert_eq!(answer.by.as_ref().map(MemberName::as_str), Some("dev-1"));
    assert_eq!(answer.at, at(60));
    assert_eq!(
        answer.text.as_ref().map(|text| text.as_str()),
        Some("It is. And it is clean.")
    );
}

/// Break: drop an answer the page may not show, and the owner waits for one that came.
#[test]
fn what_the_page_never_shows_is_counted_or_empty() {
    let said = Said::open();
    said.say(1, "go on with T-0008");
    said.say(2, "go on");
    said.mail.deliver().expect("it goes");
    let heard = said.heard();
    assert_eq!((heard.words.len(), heard.hidden), (1, 1));
    let ids = said
        .mail
        .room
        .read(|mailroom| mailroom.inbox(DEV).unread().map(|sent| sent.id).collect::<Vec<_>>());
    said.answer(&heard.words[0], ids[1], "after T-0008");
    let [answer] = said.heard().words.remove(0).answers.try_into().expect("one answer");
    assert_eq!(answer.text, None);
}

/// Break: answer the oldest ones.
#[test]
fn the_newest_words_come_first_and_the_oldest_stay_out() {
    let said = Said::open();
    for n in 0..=WordsRoute::MOST {
        said.say(n, &format!("line {n}"));
    }
    let heard = said.heard();
    assert_eq!((heard.words.len(), heard.hidden), (WordsRoute::MOST, 0));
    assert_eq!(
        heard.words[0].sentence.as_str(),
        format!("To dev-1: line {}", WordsRoute::MOST)
    );
    assert_eq!(heard.words[WordsRoute::MOST - 1].sentence.as_str(), "To dev-1: line 1");
}
