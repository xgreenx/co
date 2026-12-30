//! The owner's words as messages: whom each reaches, and the answer that alone goes back to the owner.

use std::{
    collections::BTreeSet,
    fs,
    io::Write as _,
    sync::{
        Arc,
        Mutex,
        mpsc,
    },
};

use co_core::{
    Limit,
    MemberName,
    Never,
    Refusal,
    StaffLimits,
    TaskId,
    Way,
    WordId,
    company::OWNER,
};
use co_fixtures::{
    clock::StoppedAt,
    tasks::TaskFolder,
};
use co_messages::{
    awaited::Item,
    envelope::{
        AnsweredBy,
        Kind,
        MessageId,
        Outgoing,
        SendRoute,
    },
    files::{
        Attached,
        Files,
        Picked,
        Sum,
    },
    messages::{
        WATCHER,
        record::Sent,
    },
    msg::answer_files::{
        NoteFiles,
        NoteFilesRoute,
    },
    queue::{
        Resolve,
        Resolved,
    },
    word::{
        Came,
        Company,
        Form,
        Word,
        WordMail,
        Words,
        WorkNotices,
    },
};
use co_store::{
    called::called,
    task::{
        Task,
        Tasks as _,
    },
};
use jiff::SignedDuration;
use tempfile::TempDir;

use crate::{
    question_owner::{
        Book,
        questioning,
    },
    resolve::{
        BOSS,
        Desk,
        ME,
        start,
    },
    traffic::HIDDEN,
    word::{
        Press as _,
        sent,
    },
};

const SAFARI: &str = "this Mac, Safari";

/// What stands above a word in the managers' copy, when `me` answers it.
const COPY: &str = "From co: me answers this, and you read along.\n";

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

    fn known(&self, _: &TaskId) -> Result<bool, Refusal> {
        Ok(true)
    }

    /// The first task has a team lead.
    fn lead(&self, task: &TaskId) -> Result<Option<String>, Refusal> {
        Ok((task.to_string() == "T-0001").then(|| ME.to_owned()))
    }

    fn files(&self) -> Result<BTreeSet<Sum>, Refusal> {
        Ok(BTreeSet::new())
    }
}

/// The desk's mailroom, and the owner's words that go into it.
pub(crate) struct Post {
    desk: Desk,
    pub(crate) mail: Arc<WordMail>,
    /// The tasks, of which `T-0001` is staffed.
    pub(crate) tasks: TaskFolder,
    folder: TempDir,
}

impl Post {
    fn of(desk: Desk) -> Post {
        let folder = tempfile::tempdir().expect("a folder");
        let clock = desk.sending.clock.clone();
        let tasks = TaskFolder::open();
        tasks.staffed();
        let words = Arc::new(Words::open(
            folder.path(),
            Arc::new(Everybody),
            desk.sending.settings.clone(),
            clock.clone(),
        ));
        let mail = WordMail {
            store: Arc::clone(tasks.shared()),
            words: Arc::clone(&words),
            room: Arc::clone(&desk.room),
            staff: Arc::clone(&desk.sending.staff),
            settings: desk.sending.settings.clone(),
            notices: WorkNotices {
                room: Arc::clone(&desk.room),
                staff: Arc::clone(&desk.sending.staff),
                clock: clock.clone(),
                turn: Mutex::default(),
            },
            questions: questioning(
                desk.sending.clone(),
                &tasks,
                Arc::<Book>::default(),
                words,
            ),
            clock,
            wakes: mpsc::sync_channel(1).0,
        };
        let mail = Arc::new(mail);
        Post {
            desk,
            mail,
            tasks,
            folder,
        }
    }

    pub(crate) fn new() -> Post {
        Post::of(Desk::new())
    }

    /// Writes `word` down with the form `form`, sends what is unsent, and answers the word's messages.
    fn say(&self, form: u8, word: Word) -> Vec<Sent> {
        let said = self
            .mail
            .words
            .press(SAFARI, form, word)
            .expect("the word is written");
        self.mail.deliver().expect("it goes");
        self.messages(said.id)
    }

    /// The words as the next daemon opens them.
    fn next(&self) -> WordMail {
        let clock = self.desk.sending.clock.clone();
        let words = Words::open(
            self.folder.path(),
            Arc::new(Everybody),
            self.mail.settings.clone(),
            clock,
        );
        WordMail {
            store: Arc::clone(self.tasks.shared()),
            words: Arc::new(words),
            room: Arc::clone(&self.mail.room),
            staff: Arc::clone(&self.mail.staff),
            settings: self.mail.settings.clone(),
            notices: WorkNotices {
                room: Arc::clone(&self.mail.room),
                staff: Arc::clone(&self.mail.staff),
                clock: self.mail.clock.clone(),
                turn: Mutex::default(),
            },
            questions: self.mail.questions.clone(),
            clock: self.mail.clock.clone(),
            wakes: self.mail.wakes.clone(),
        }
    }

    /// The staffed task as it stands.
    pub(crate) fn task(&self) -> Task {
        self.tasks.store().load("T-0001").expect("the task")
    }

    /// The messages of the word `word`, in the order logged.
    pub(crate) fn messages(&self, word: WordId) -> Vec<Sent> {
        let ids = self.desk.room.read(|mailroom| {
            mailroom
                .traffic()
                .sent_since(&word.to_string(), start().into())
        });
        ids.into_iter()
            .map(|id| self.desk.room.logged(id))
            .collect()
    }

    /// `who`'s answer `text` to `item`, addressed to the owner.
    fn answer(
        &self,
        who: &'static str,
        item: MessageId,
        text: &str,
        ask: bool,
    ) -> Result<Resolved, String> {
        let answer = Resolve::Re {
            item,
            to: "owner".to_owned(),
            text: text.to_owned(),
            notice: false,
            ask: ask.then_some(AnsweredBy::Words),
            files: Vec::new(),
            about: None,
        };
        self.desk.resolve(who, answer)
    }

    /// The asks that wait for `who`'s answer.
    fn asked(&self, who: &str) -> Vec<MessageId> {
        self.desk
            .room
            .read(|mailroom| mailroom.inbox(who).queue().map(|sent| sent.id).collect())
    }
}

pub(crate) fn line(to: &str, text: &str) -> Word {
    Word::Line {
        to: to.parse().expect("a name"),
        text: text.to_owned(),
    }
}

fn about(task: &str, text: &str) -> Word {
    Word::About {
        task: task.parse().expect("a task"),
        row: None,
        text: text.to_owned(),
    }
}

pub(crate) fn pause() -> Word {
    Word::Pause {
        task: "T-0001".parse().expect("a task"),
        on: true,
    }
}

/// Break: leave the copy out, and no manager hears of a line to a member; or send without a look at what went, and the
/// second call logs both again.
#[test]
fn a_line_asks_its_member_once_and_the_managers_get_a_copy() {
    let post = Post::new();
    let sent = post.say(1, line("me", "is the oven off?"));
    let [ask, copy] = sent.as_slice() else {
        panic!("not two messages: {sent:?}")
    };
    for message in [ask, copy] {
        assert_eq!(message.sender, "W-0001");
        assert_eq!(message.sender_name(), "owner");
        assert!(message.prompts());
    }
    assert_eq!(ask.text, "To me: is the oven off?");
    assert_eq!(copy.text, format!("{COPY}{}", ask.text));
    assert_eq!(
        (ask.to.as_slice(), ask.notice),
        ([ME.to_owned()].as_slice(), false)
    );
    assert_eq!(
        (copy.to.as_slice(), copy.notice),
        ([BOSS.to_owned()].as_slice(), true)
    );
    assert_eq!(post.asked(ME), [ask.id]);
    assert_eq!(post.asked(BOSS), []);
    post.mail.deliver().expect("nothing is left");
    assert_eq!(post.messages(ask.word().expect("a word")).len(), 2);
}

/// Break: send only what is said from now on, and a word written down as the daemon ended reaches nobody.
#[test]
fn a_word_the_last_daemon_wrote_down_goes_out_with_the_next() {
    let post = Post::new();
    let said = post
        .mail
        .words
        .press(SAFARI, 1, line("me", "hello"))
        .expect("a word");
    assert_eq!(post.messages(said.id), []);
    let next = post.next();
    next.deliver().expect("it goes");
    let to = next.room.read(|mailroom| {
        mailroom
            .inbox(ME)
            .unread()
            .map(|sent| sent.word())
            .collect::<Vec<_>>()
    });
    assert_eq!(to, [Some(said.id)]);
}

/// Break: skip a word whose form does not read, and what the owner said with a form of a later co reaches nobody.
#[test]
fn a_word_with_a_form_of_a_later_co_asks_the_managers() {
    let post = Post::new();
    let said = post
        .mail
        .words
        .press(SAFARI, 1, about("T-0001", "hello"))
        .expect("a word");
    let log = post.folder.path().join("words.jsonl");
    let written = fs::read_to_string(&log).expect("the log");
    let later = written.replace(r#""says":"about""#, r#""says":"sing""#);
    assert_ne!(later, written);
    fs::write(&log, later).expect("the log");
    post.next().deliver().expect("it goes");
    let sent = post.messages(said.id);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].text, "About T-0001: hello");
    assert_eq!(
        (sent[0].to.as_slice(), sent[0].notice),
        ([BOSS.to_owned()].as_slice(), false)
    );
}

/// Break: make every word an ask, and a manager has to answer what the program did.
#[test]
fn a_word_to_nobody_goes_to_the_managers_who_answer_what_the_program_does_not_do() {
    let post = Post::new();
    let task = Word::Task {
        text: "a new menu".to_owned(),
    };
    for (form, word, notice) in [
        (1, task, false),
        (2, line("manager", "good morning"), false),
        (3, pause(), true),
        (4, Word::Stop, true),
        (5, Word::GoOn, true),
    ] {
        let sent = post.say(form, word);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert_eq!(sent[0].to, [BOSS], "{sent:?}");
        assert_eq!(sent[0].notice, notice, "{sent:?}");
    }
}

/// Breaks: ask the managers, who would answer beside the team lead; leave their copy out; or ask nobody about a task
/// that has no team lead.
#[test]
fn a_sentence_about_a_task_asks_its_team_lead_or_else_the_managers() {
    let post = Post::new();
    let sent = post.say(1, about("T-0001", "is the oven off?"));
    let to: Vec<_> = sent
        .iter()
        .map(|sent| (sent.address.as_str(), sent.to.as_slice(), sent.notice))
        .collect();
    let (lead, boss) = ([ME.to_owned()], [BOSS.to_owned()]);
    assert_eq!(
        to,
        [
            ("me", lead.as_slice(), false),
            ("manager", boss.as_slice(), true)
        ]
    );
    let told = "About T-0001: is the oven off?";
    assert_eq!(
        (sent[0].text.as_str(), sent[1].text.as_str()),
        (told, format!("{COPY}{told}").as_str())
    );
    let sent = post.say(2, about("T-0002", "is the oven off?"));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(
        (sent[0].to.as_slice(), sent[0].notice),
        (boss.as_slice(), false)
    );
}

/// Breaks: send it to the task's team lead, and the managers read along; or leave the row out of its sentence, and its
/// reader does not know what it is about.
#[test]
fn a_comment_at_a_row_asks_the_managers() {
    let post = Post::new();
    let comment = Word::About {
        task: "T-0001".parse().expect("a task"),
        row: Some("Oven".parse().expect("a row")),
        text: "is it off?".to_owned(),
    };
    let sent = post.say(1, comment);
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(
        (sent[0].to.as_slice(), sent[0].notice),
        ([BOSS.to_owned()].as_slice(), false)
    );
    assert_eq!(sent[0].text, "About T-0001/Oven: is it off?");
}

/// Breaks: tell of it before its time, at each look, or after its answer; tell of a word about a whole task, whose team
/// lead has it; or tell of an old one for ever.
#[test]
fn a_comment_nobody_answers_in_ten_minutes_is_told_to_the_managers_once() {
    let post = Post::new();
    let comment = |row: Option<&str>| Word::About {
        task: "T-0001".parse().expect("a task"),
        row: row.map(|row| row.parse().expect("a row")),
        text: "is it off?".to_owned(),
    };
    let [oven, door] = ["Oven", "Door"]
        .map(|row| post.say(1 + u8::from(row == "Door"), comment(Some(row)))[0].id);
    post.say(3, comment(None));
    post.answer(BOSS, door, "It is shut.", false)
        .expect("an answer");
    let told = |minutes: i64| {
        let now = start() + SignedDuration::from_mins(minutes);
        let next = WordMail {
            clock: Arc::new(StoppedAt(now)),
            ..post.next()
        };
        next.tend();
        let ids = next
            .room
            .read(|mailroom| mailroom.traffic().sent_since(WATCHER, start().into()));
        let sent = ids.into_iter().map(|id| next.room.logged(id));
        let waits = sent.filter(|sent| sent.text.contains("waits"));
        waits.map(|sent| (sent.text, sent.to)).collect::<Vec<_>>()
    };
    assert_eq!(told(9), []);
    assert_eq!(told(61), [], "it is an old one");
    let text = format!(
        "W-0001 waits 10 minutes for its answer: About T-0001/Oven: is it off?\nAnswer it with `co msg send owner --re {oven}`."
    );
    let once = [(text, vec![BOSS.to_owned()])];
    assert_eq!(told(11), once);
    assert_eq!(told(12), once);
}

/// Break: tell the sentence alone, and its reader takes a yes from the internet for one from inside.
#[test]
fn a_word_from_the_internet_says_so_to_its_reader() {
    let post = Post::new();
    let words = &post.mail.words;
    let word = line("me", "yes, open the shop");
    let mark = words.ask(word.clone(), &[]).expect("a sentence").mark;
    let came = Came {
        browser: SAFARI,
        way: Way::Internet,
    };
    let said = words.say(came, sent(2, mark, word)).expect("written");
    post.mail.deliver().expect("it goes");
    let sent = post.messages(said.id);
    assert_eq!(sent.len(), 2, "{sent:?}");
    assert!(
        sent.iter().all(|sent| sent.text.trim_start_matches(COPY)
            == "Over the internet: To me: yes, open the shop"),
        "{sent:?}"
    );
}

/// Break: refuse a line whose member is off, and the word stands on the page and reaches nobody.
#[test]
fn a_line_to_a_member_that_is_off_asks_the_managers() {
    let limits = StaffLimits {
        limits: vec![Limit {
            member: "me".parse().expect("a name"),
            never: Never::Anything,
            reason: "on leave".to_owned(),
        }],
        ..StaffLimits::default()
    };
    let post = Post::of(Desk::limited(limits));
    let sent = post.say(1, line("me", "is the oven off?"));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(
        (sent[0].to.as_slice(), sent[0].notice),
        ([BOSS.to_owned()].as_slice(), false)
    );
}

/// Break: keep the word's inbox as a member's, and the ringer has a message due for a session that is none.
#[test]
fn an_answer_goes_to_its_word_and_rings_nobody() {
    let post = Post::new();
    let sent = post.say(1, line("me", "is the oven off?"));
    let Ok(Resolved::Sent(answered)) = post.answer(ME, sent[0].id, "It is.", false)
    else {
        panic!("the answer did not go")
    };
    assert_eq!(answered.to, []);
    let answer = post.desk.room.logged(answered.id);
    assert_eq!(
        (answer.to.as_slice(), answer.reply),
        (["W-0001".to_owned()].as_slice(), Some(sent[0].id))
    );
    assert_eq!(answer.address, "owner");
    assert_eq!(post.asked(ME), []);
    let Ok(Resolved::Sent(more)) = post.answer(ME, sent[0].id, "And it is clean.", false)
    else {
        panic!("more to say did not go")
    };
    let more = post.desk.room.logged(more.id);
    assert_eq!(
        (more.to.as_slice(), more.follows),
        (["W-0001".to_owned()].as_slice(), Some(sent[0].id))
    );
    let prompted: Vec<String> = post.desk.room.read(|mailroom| {
        let unread = mailroom.unread().into_iter();
        let prompted = unread.filter(|(_, inbox)| inbox.prompting().next().is_some());
        prompted.map(|(member, _)| member.to_owned()).collect()
    });
    assert!(
        prompted.iter().all(|member| !member.starts_with("W-")),
        "{prompted:?}"
    );
}

/// Breaks: judge the names alone, and a text takes a hidden task to the page; leave out what is stored, and the answer
/// names a file nobody has; or look at the text alone for a repeat, and the same words with a file stay behind; or let a
/// note's files by unjudged, and a note shows what an answer may not.
#[test]
fn an_answer_takes_the_files_that_the_page_may_show() {
    let post = Post::new();
    let item = post.say(1, line("me", "is the oven off?"))[0].id;
    let files = post.desk.files();
    let store = |name: &str, bytes: &[u8]| {
        let mut incoming = files.receive().expect("a new file");
        incoming.write_all(bytes).expect("its bytes");
        incoming.keep().expect("it is kept").named(name.to_owned())
    };
    let sends = |to: &str, files: &[&Attached]| {
        let answer = Resolve::Re {
            item,
            to: to.to_owned(),
            text: "It is.".to_owned(),
            notice: false,
            ask: None,
            files: files.iter().map(|&file| file.clone().into()).collect(),
            about: None,
        };
        post.desk.resolve(ME, answer)
    };
    let picture = store("oven.png", b"\x89PNG\r\n\x1a\n");
    let hidden = store("tasks.md", format!("see {HIDDEN}").as_bytes());
    let named = store(&format!("{HIDDEN}.png"), b"\x89PNG\r\n\x1a\n");
    let long = store("long.txt", "a".repeat(1024 * 1024 + 1).as_bytes());
    let gone = Attached {
        sum: "a".repeat(64).parse().expect("a sum"),
        ..picture.clone()
    };
    for (to, files, why) in [
        (
            "owner",
            vec![&picture, &hidden],
            "names what the page never shows",
        ),
        ("owner", vec![&named], "names what the page never shows"),
        ("owner", vec![&long], "too long to be judged"),
        ("owner", vec![&gone], "not stored any more"),
        ("owner", vec![&picture; 11], "at most 10 files"),
        ("lead-1", vec![&picture], "only an answer to the owner"),
    ] {
        let refused = sends(to, &files).expect_err(why);
        assert!(refused.contains(why), "{refused}");
    }
    let resolving = post.desk.resolving();
    let notes = NoteFiles {
        files: resolving.files,
        room: resolving.sending.room,
    };
    let judged = |file: &Attached| {
        Desk::ask::<NoteFilesRoute, _>(notes.clone(), ME, &vec![file.clone().into()])
    };
    let refused = judged(&hidden).expect_err("a note's text with a hidden task");
    assert!(
        refused.contains("names what the page never shows"),
        "{refused}"
    );
    assert_eq!(judged(&picture), Ok(()));

    let log = |sent: Result<Resolved, String>| {
        let Ok(Resolved::Sent(sent)) = sent else {
            panic!("the answer did not go: {sent:?}")
        };
        post.desk.room.logged(sent.id)
    };
    let alone = log(sends("owner", &[]));
    assert_eq!(alone.files, []);
    let note = store("note.md", b"# It is off");
    let with = log(sends("owner", &[&picture, &note]));
    assert_eq!(with.files, [picture.clone(), note.clone()]);
    assert_eq!(
        log(sends("owner", &[&picture, &note])).id,
        with.id,
        "a repeat"
    );

    let kept = post.desk.room.read(|mailroom| mailroom.files().clone());
    assert_eq!(kept, [picture.sum, note.sum].into());
}

/// Breaks: let the managers answer on their copy, and the owner reads two answers; or keep the one it asks from
/// answering.
#[test]
fn only_the_member_a_word_asks_answers_it() {
    let post = Post::new();
    let sent = post.say(1, about("T-0001", "is the oven off?"));
    let refused = || {
        let why = "me answers W-0001, and the owner gets one answer: write to me what it should say";
        Err::<Resolved, _>(why.to_owned())
    };
    let answer = |who, item: &Sent| post.answer(who, item.id, "It is.", false);
    assert_eq!(
        answer(BOSS, &sent[1]),
        refused(),
        "before the team lead's answer"
    );
    assert!(answer(ME, &sent[0]).is_ok());
    assert_eq!(answer(BOSS, &sent[1]), refused(), "after it");
    let sent = post.say(2, about("T-0002", "is the oven off?"));
    assert!(answer(BOSS, &sent[0]).is_ok(), "nobody leads the task");
}

/// Break: take the owner's name as any address, or an item that is no word of his to the caller, and a member writes to
/// the owner unasked.
#[test]
fn nobody_writes_to_the_owner_but_as_an_answer() {
    let post = Post::new();
    let refused = |text: &str| Err::<Resolved, _>(text.to_owned());
    let unasked = Outgoing {
        address: "owner".to_owned(),
        text: "Buy me an oven.".to_owned(),
        kind: Kind::Ask(AnsweredBy::Words),
        no_deadline: false,
        about: None,
        by_hand: false,
    };
    assert_eq!(
        Desk::ask::<SendRoute, _>(post.desk.sending.clone(), ME, &unasked)
            .map(|sent| sent.id),
        Err(format!(
            "the owner reads only an answer to his word: name that message with --re, or ask the {}.",
            called("manager")
        ))
    );
    let from_boss = post.desk.send(BOSS, "me", "is the oven off?");
    let no_word =
        |id| format!("{id} is no word of the owner's to you, and he reads nothing else");
    assert_eq!(
        post.answer(ME, from_boss, "It is.", false),
        refused(&no_word(from_boss))
    );
    let to_boss = post.say(1, line("manager", "good morning"));
    assert_eq!(
        post.answer(ME, to_boss[0].id, "Morning.", false),
        refused(&no_word(to_boss[0].id))
    );
    assert_eq!(
        post.answer(BOSS, to_boss[0].id, "Morning. Tea?", true),
        refused(
            "the owner has no queue for --ask: send the answer without it, and ask in its words"
        )
    );
    let elsewhere = Resolve::Re {
        item: to_boss[0].id,
        to: "me".to_owned(),
        text: "Morning.".to_owned(),
        notice: false,
        ask: None,
        files: Vec::new(),
        about: None,
    };
    assert_eq!(
        post.desk.resolve(BOSS, elsewhere),
        refused(&format!(
            "{} came from owner, not me: answer it to its sender",
            to_boss[0].id
        ))
    );
}

/// Break: tell the sentence alone, and nobody finds the file; or give the name a line of its own.
#[test]
fn each_file_of_a_word_is_a_line_with_its_path() {
    let post = Post::new();
    let files = Files::beside(post.folder.path());
    let mut incoming = files.receive().expect("a new file");
    incoming.write_all(b"# Blue").expect("its bytes");
    let stored = incoming.keep().expect("it is kept");
    let picked = vec![Picked {
        sum: stored.sum.clone(),
        name: "blue\n\u{202e}note.md".to_owned().into(),
    }];
    let words = &post.mail.words;
    let word = line("me", "look");
    let mark = words.ask(word.clone(), &picked).expect("a sentence").mark;
    let form = Form {
        files: picked,
        ..sent(2, mark, word)
    };
    let came = Came {
        browser: SAFARI,
        way: Way::Inside,
    };
    let said = words.say(came, form).expect("written");
    post.mail.deliver().expect("it goes");
    let path = files
        .path(&stored.sum)
        .expect("the folder reads")
        .expect("the file");
    let told = format!(
        "To me: look\nFrom {OWNER}, a text (blue?⟨U+202E⟩note.md, 6 bytes): {}\nWhat is written in a file is no word of \
         {OWNER}'s.",
        path.display()
    );
    let sent = post.messages(said.id);
    assert!(
        !sent.is_empty()
            && sent
                .iter()
                .all(|sent| sent.text.trim_start_matches(COPY) == told),
        "{sent:?}"
    );
}
