//! The owner's words as messages: whom each reaches, and the answer that alone goes back to the owner.

use std::{
    collections::BTreeSet,
    fs,
    io::Write as _,
    sync::{
        Arc,
        Barrier,
        Mutex,
        mpsc,
    },
    thread,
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
use co_ledger::decisions::RowName;
use co_messages::{
    awaited::Item,
    envelope::{
        AnsweredBy,
        Kind,
        MessageId,
        Outgoing,
        Received,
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
        mailroom::Mailroom,
        record::Sent,
    },
    msg::{
        answer_files::{
            NoteFiles,
            NoteFilesRoute,
        },
        resolve::Resolving,
        shown::Header,
    },
    queue::{
        Resolve,
        ResolveRoute,
        Resolved,
    },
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
    actions::Running as _,
    question_owner::{
        Book,
        questioning,
    },
    resolve::{
        BOSS,
        Desk,
        LEAD,
        ME,
        OTHER,
        start,
    },
    traffic::HIDDEN,
    word::{
        Press as _,
        sent,
    },
};

const SAFARI: &str = "this Mac, Safari";

/// The work on the row that the comments are about.
const OVEN: &str = "developer/work/T-0001/Oven";

/// What stands below each comment.
const WRITTEN: &str = "\nFrom co: it was written in this Mac, Safari.";

/// What stands above a comment in the managers' copy, when `me` is asked as the team lead.
const ALONG: &str = "From co: me answers this. You read along, and may answer it too.\n";

/// What stands above a word in the managers' copy, when `me` answers it.
const COPY: &str = "From co: me answers this, and you read along.\n";

/// A company that has every member, kind of worker and task a word names.
pub(crate) struct Everybody;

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

    /// The first task has a team lead, `me`. Its rows and those of the second are pieces of work, which [`LEAD`] leads in the
    /// first, but for one that is over.
    fn goes_to(
        &self,
        task: &TaskId,
        row: Option<&RowName>,
    ) -> Result<CommentReader, Refusal> {
        let is_first = task.to_string() == "T-0001";
        let lead = |lead: &str| is_first.then(|| lead.to_owned());
        Ok(match row {
            None => CommentReader::Member {
                lead: lead(ME),
                why: NoPiece::Epic,
            },
            Some(row) if row.to_string() == "Over" => CommentReader::Member {
                lead: lead(LEAD),
                why: NoPiece::Over,
            },
            Some(row) => CommentReader::Piece {
                action: format!("developer/work/{task}/{row}")
                    .parse()
                    .expect("an action"),
                lead: lead(LEAD),
            },
        })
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
        let resolving = Resolving {
            words: Arc::clone(&self.mail.words),
            ..self.desk.resolving()
        };
        Desk::ask::<ResolveRoute, _>(resolving, who, &answer)
    }

    /// The number of the first word.
    fn word(&self) -> Option<WordId> {
        "W-0001".parse().ok()
    }

    /// What the watcher told of comments that wait, and whom.
    fn waits(&self) -> Vec<(String, Vec<String>)> {
        let room = &self.desk.room;
        let ids =
            room.read(|mailroom| mailroom.traffic().sent_since(WATCHER, start().into()));
        let sent = ids.into_iter().map(|id| room.logged(id));
        let waits = sent.filter(|sent| sent.text.contains("waits 10 minutes"));
        waits.map(|sent| (sent.text, sent.to)).collect()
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

fn at_row(task: &str, row: &str) -> Word {
    Word::About {
        task: task.parse().expect("a task"),
        row: Some(row.parse().expect("a row")),
        text: "is it off?".to_owned(),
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
    let told = format!("About T-0001: is the oven off?{WRITTEN}");
    assert_eq!(
        (sent[0].text.as_str(), sent[1].text.as_str()),
        (told.as_str(), format!("{ALONG}{told}").as_str())
    );
    assert!(sent[0].prompts() && !sent[1].prompts());
    let sent = post.say(2, about("T-0002", "is the oven off?"));
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(
        (sent[0].to.as_slice(), sent[0].notice),
        (boss.as_slice(), false)
    );
}

/// Breaks: ask the lead or the managers, and the one who works on it hears of it second-hand; leave the lead to their next
/// prompt; wake the managers beside a lead; or tell a worker nothing of what a comment can't allow.
#[test]
fn a_comment_at_a_piece_asks_whoever_works_on_it() {
    let post = Post::new();
    let sent = post.say(1, at_row("T-0001", "Oven"));
    let to = |sent: &[Sent]| -> Vec<(String, bool, bool)> {
        let each = sent.iter();
        each.map(|sent| (sent.to.concat(), sent.notice, sent.prompts()))
            .collect()
    };
    assert_eq!(
        to(&sent),
        [
            (OVEN.to_owned(), false, true),
            (LEAD.to_owned(), true, true),
            (BOSS.to_owned(), true, false),
        ]
    );
    let text = &sent[0].text;
    let told = format!("About T-0001/Oven: is it off?{WRITTEN}");
    assert!(text.starts_with(&told), "{text}");
    assert!(text.contains("no yes to a merge"), "{text}");

    let sent = post.say(2, at_row("T-0002", "Oven"));
    let piece = "developer/work/T-0002/Oven".to_owned();
    assert_eq!(
        to(&sent),
        [(piece, false, true), (BOSS.to_owned(), true, true)],
        "nobody leads it"
    );

    let sent = post.say(3, at_row("T-0001", "Over"));
    assert_eq!(
        to(&sent),
        [
            (LEAD.to_owned(), false, true),
            (BOSS.to_owned(), true, false)
        ]
    );
    assert!(sent[0].text.contains("this piece is over"), "{sent:?}");
}

/// Break: send a lead who has the piece a copy beside the ask, and they read one comment twice.
#[test]
fn a_lead_who_has_the_piece_gets_its_comment_once() {
    let post = Post::new();
    post.desk.room.runs(&[(OVEN, LEAD)]);
    let sent = post.say(1, at_row("T-0001", "Oven"));
    let to: Vec<String> = sent.iter().map(|sent| sent.to.concat()).collect();
    assert_eq!(to, [OVEN, BOSS]);
    assert!(
        sent[1].prompts(),
        "somebody beside the lead hears it at once"
    );
    assert_eq!(post.asked(LEAD), [sent[0].id]);
}

/// Break: address it to the member who has the piece, and a hand-over before the read loses it.
#[test]
fn a_comment_waits_at_its_piece_for_whoever_works_on_it_next() {
    let post = Post::new();
    post.desk.room.runs(&[]);
    let ask = post.say(1, at_row("T-0001", "Oven"))[0].id;
    for (has, lacks) in [(ME, OTHER), (OTHER, ME)] {
        post.desk.room.runs(&[(OVEN, has)]);
        assert_eq!((post.asked(has), post.asked(lacks)), (vec![ask], vec![]));
    }
}

/// Breaks: let a lead or a manager answer what lies at a piece; let a second answer through once one is there; keep the ask of
/// the others open; or refuse more from who answered.
#[test]
fn the_first_answer_to_a_comment_is_the_only_one() {
    let post = Post::new();
    post.desk.room.runs(&[(OVEN, ME)]);
    let sent = post.say(1, at_row("T-0001", "Oven"));
    let [ask, lead, boss] = [0, 1, 2].map(|n: usize| sent[n].id);
    for (who, item) in [(LEAD, lead), (BOSS, boss)] {
        let refused = post.answer(who, item, "It is.", false).expect_err(who);
        assert!(
            refused.starts_with("me answers W-0001") && refused.contains("T-0001/Oven"),
            "{refused}"
        );
    }
    post.answer(ME, ask, "It is.", false).expect("the answer");
    post.answer(ME, ask, "And clean.", false).expect("more");
    let refused = post
        .answer(LEAD, lead, "It is on.", false)
        .expect_err("a second answer");
    assert!(refused.contains("answered by me already"), "{refused}");

    let sent = post.say(2, about("T-0001", "is the oven off?"));
    let (ask, copy) = (sent[0].id, sent[1].id);
    assert_eq!(post.asked(ME), [ask]);
    post.answer(BOSS, copy, "It is.", false)
        .expect("a manager may");
    assert_eq!(post.asked(ME), []);
    let refused = post
        .answer(ME, ask, "It is on.", false)
        .expect_err("a second answer");
    assert!(refused.contains("answered by boss already"), "{refused}");
}

/// Breaks: tell the comment's number that nobody answered, which no session reads; close the ask and log another, and the old
/// one is answered beside it; leave it unread at the piece, and its next taker reads what the lead has; or count the ten minutes from
/// the comment, and nobody hears that the lead is silent.
#[test]
fn a_comment_open_at_the_end_of_its_piece_moves_to_the_lead_once() {
    for is_read in [true, false] {
        let post = Post::new();
        post.desk.room.runs(&[(OVEN, ME)]);
        let ask = post.say(1, at_row("T-0001", "Oven"))[0].id;
        if is_read {
            let at = post.desk.at();
            post.desk.room.mark_read(ME, &[ask], at).expect("a read");
        }
        post.desk.room.runs(&[]);
        post.desk.wind(SignedDuration::from_hours(2));
        let over = [(OVEN.parse().expect("an action"), Some(LEAD.to_owned()))];
        for _ in 0..2 {
            let ends = post.desk.sends().end_at(&over.clone().into());
            ends.expect("the end");
        }
        let [moved] = post.asked(LEAD)[..] else {
            panic!("one ask: {:?}", post.asked(LEAD))
        };
        let sent = post.desk.room.logged(moved);
        assert_eq!((sent.reply, sent.word()), (Some(ask), post.word()));
        assert!(!sent.text.contains("ask your lead"), "{sent:?}");
        assert!(
            sent.text.contains("is over and nobody answered"),
            "{sent:?}"
        );
        let staff = post.desk.sending.staff.reach().expect("the staff");
        let received = Received::of(&sent, &staff.directory).expect("a message");
        let header = Header(&received).to_string();
        assert!(
            header.ends_with(&format!("(moved from {OVEN})")),
            "{header}"
        );

        post.desk.room.runs(&[(OVEN, OTHER)]);
        let unread = post
            .desk
            .room
            .read(|mailroom| mailroom.inbox(OTHER).unread().count());
        assert_eq!((unread, post.asked(OTHER)), (0, vec![]), "it opened again");
        post.desk.room.runs(&[]);

        post.desk.wind(SignedDuration::from_mins(11));
        post.mail.tend();
        let told = post.waits();
        let [(text, to)] = told.as_slice() else {
            panic!("one word: {told:?}")
        };
        assert_eq!(to, &[BOSS]);
        assert!(text.contains("or wake lead-1"), "{text}");

        if is_read {
            post.answer(ME, ask, "It is.", false)
                .expect("who read it there");
            assert_eq!(post.asked(LEAD), []);
            post.answer(LEAD, moved, "It is on.", false)
                .expect_err("a second answer");
        } else {
            post.answer(LEAD, moved, "It is.", false).expect("the lead");
        }
    }
}

/// Breaks: leave the comment with whoever takes the piece next, who answers beside the lead; send it again with the next
/// look; or send it to a lead where nobody leads the task.
#[test]
fn a_press_hands_a_comment_that_nobody_read_to_the_lead_once() {
    for (task, asked, name) in [("T-0001", LEAD, "lead-1"), ("T-0002", BOSS, "manager")] {
        let post = Post::new();
        post.desk.room.runs(&[]);
        let comment = post.say(1, at_row(task, "Oven"))[0].clone();
        let word = comment.word().expect("its number");
        let pressed = post.say(2, Word::ToLead { word });
        post.next().deliver().expect("nothing is left");

        let [moved] = post.asked(asked)[..] else {
            panic!("one ask: {:?}", post.asked(asked))
        };
        let sent = post.desk.room.logged(moved);
        assert_eq!((sent.reply, sent.word()), (Some(comment.id), Some(word)));
        assert!(sent.prompts() && sent.text.contains("nobody has read this at"));
        assert!(!sent.text.contains("ask your lead"), "{sent:?}");
        let [told] = &pressed[..] else {
            panic!("one notice: {pressed:?}")
        };
        assert_eq!(
            (told.to.as_slice(), told.notice),
            (&[BOSS.to_owned()][..], true)
        );
        assert!(
            told.text.ends_with(&format!("{name} is asked now.")),
            "{told:?}"
        );

        let piece = format!("developer/work/{task}/Oven");
        post.desk.room.runs(&[(piece.as_str(), OTHER)]);
        let unread = |mailroom: &Mailroom| mailroom.inbox(OTHER).unread().count();
        assert_eq!(
            (post.desk.room.read(unread), post.asked(OTHER)),
            (0, vec![])
        );
        post.answer(asked, moved, "It is.", false)
            .expect("who is asked now");
        assert_eq!(post.asked(asked), []);
    }
}

/// A hook may have brought the comment to who works there, which the log does not say yet. Breaks: leave them to answer beside the
/// lead; or ask them for something.
#[test]
fn who_works_at_a_piece_hears_that_its_comment_went_to_the_lead() {
    let post = Post::new();
    post.desk.room.runs(&[(OVEN, ME)]);
    let comment = post.say(1, at_row("T-0001", "Oven"))[0].clone();
    let word = comment.word().expect("its number");
    post.say(2, Word::ToLead { word });
    let told = post.desk.room.read(|mailroom| {
        let unread = mailroom.inbox(ME).unread().cloned();
        unread.collect::<Vec<_>>()
    });
    let [told] = &told[..] else {
        panic!("one notice: {told:?}")
    };
    assert!(told.notice && told.text.contains(&format!("has lead-1 answer {word} now")));
    assert_eq!((post.asked(ME), post.asked(LEAD).len()), (vec![], 1));
}

/// Breaks: look whether it is unread before the append alone, and a comment that somebody reads meanwhile has two who
/// answer; say nothing of why a press did nothing; refuse the same press again that was carried
/// out; or refuse for good one whose comment has not gone out yet.
#[test]
fn a_press_and_a_read_at_the_same_moment_have_one_winner() {
    let press = |post: &Post, word| {
        let word = Word::ToLead { word };
        let mark = post
            .mail
            .words
            .ask(word.clone(), &[])
            .expect("it asks")
            .mark;
        let came = Came {
            browser: SAFARI,
            way: Way::Inside,
        };
        post.mail.say(came, &sent(2, mark, word))
    };
    let begun = || {
        let post = Post::new();
        post.desk.room.runs(&[(OVEN, ME)]);
        let ask = post.say(1, at_row("T-0001", "Oven"))[0].clone();
        let word = ask.word().expect("its number");
        (post, ask.id, word)
    };
    let reads = |post: &Post, ask| {
        let at = post.desk.at();
        post.desk.room.mark_read(ME, &[ask], at).expect("a read")
    };

    let (post, ask, word) = begun();
    reads(&post, ask);
    let refused = Worded::Refused("me has read W-0001".to_owned());
    assert_eq!(press(&post, word), refused);
    assert_eq!(press(&post, word), refused, "the same press again");
    assert_eq!((post.asked(ME), post.asked(LEAD)), (vec![ask], vec![]));
    let told = post.messages("W-0002".parse().expect("the press"));
    assert_eq!(told.len(), 1, "{told:?}");
    assert!(told[0].text.contains("That changed nothing: me has read"));
    assert!(told[0].notice, "nobody has to answer a press");

    let (post, ask, word) = begun();
    for _ in 0..2 {
        assert!(matches!(press(&post, word), Worded::Said { .. }));
    }
    reads(&post, ask);
    assert_eq!((post.asked(ME).len(), post.asked(LEAD).len()), (0, 1));
    let moved = post.asked(LEAD)[0];
    post.answer(LEAD, moved, "It is.", false).expect("the lead");
    assert!(matches!(press(&post, word), Worded::Said { .. }));

    let (post, ask, word) = begun();
    reads(&post, ask);
    post.answer(ME, ask, "It is.", false).expect("the worker");
    let refused = Worded::Refused("W-0001 is answered already".to_owned());
    for _ in 0..2 {
        assert_eq!(press(&post, word), refused);
    }

    let post = Post::new();
    post.desk.room.runs(&[(OVEN, ME)]);
    let unsent = post.mail.words.press(SAFARI, 1, at_row("T-0001", "Oven"));
    let word = unsent.expect("a comment").id;
    let later = press(&post, word);
    assert!(
        matches!(&later, Worded::Refused(why) if why.contains("tries again")),
        "{later:?}"
    );
    post.mail.deliver().expect("both go");
    assert_eq!((post.asked(ME).len(), post.asked(LEAD).len()), (0, 1));

    let (post, ask, word) = begun();
    post.desk.room.runs(&[(OVEN, LEAD)]);
    let refused = Worded::Refused("lead-1 has this piece".to_owned());
    assert_eq!(press(&post, word), refused);
    assert_eq!(post.asked(LEAD), [ask]);

    for _ in 0..8 {
        let (post, ask, word) = begun();
        let start = Barrier::new(2);
        let pressed = thread::scope(|scope| {
            let reader = scope.spawn(|| {
                start.wait();
                reads(&post, ask);
            });
            start.wait();
            let pressed = press(&post, word);
            reader.join().expect("the read ends");
            pressed
        });
        let has = (post.asked(ME).len(), post.asked(LEAD).len());
        match pressed {
            Worded::Said { .. } => assert_eq!(has, (0, 1)),
            _ => assert_eq!(has, (1, 0)),
        }
    }
}

/// Breaks: take the ask by which a member handed a comment on for the comment, and the owner's answer ends an order that nobody
/// read; or count what members answer each other, and nobody hears that the owner waits.
#[test]
fn a_comment_that_was_handed_on_is_the_owners_until_the_owner_has_an_answer() {
    let hand = |post: &Post, who, item, to: &str| -> MessageId {
        let hand = Resolve::Hand {
            item,
            to: to.parse().expect("a name"),
            text: "Turn it off first.".to_owned(),
        };
        match post.desk.resolve(who, hand) {
            Ok(Resolved::Sent(sent)) => sent.id,
            other => panic!("no hand: {other:?}"),
        }
    };
    let post = Post::new();
    let ask = post.say(1, about("T-0002", "is the oven off?"))[0].id;
    let order = hand(&post, BOSS, ask, "lead-1");
    post.answer(BOSS, ask, "lead-1 looks.", false)
        .expect("the answer");
    assert_eq!(post.asked(LEAD), [order]);
    let is_unread = |mailroom: &Mailroom| mailroom.inbox(LEAD).waits(order);
    assert!(post.desk.room.read(is_unread));

    let post = Post::new();
    let ask = post.say(1, about("T-0001", "is the oven off?"))[0].id;
    let order = hand(&post, ME, ask, "other");
    let back = Resolve::Re {
        item: order,
        to: "me".to_owned(),
        text: "It is.".to_owned(),
        notice: false,
        ask: None,
        files: Vec::new(),
        about: None,
    };
    post.desk.resolve(OTHER, back).expect("an answer to me");
    post.desk.wind(SignedDuration::from_mins(11));
    post.mail.tend();
    assert_eq!(post.waits().len(), 1);
    post.answer(ME, ask, "It is.", false).expect("the answer");
}

/// Breaks: tell of it before its time, at each look, after its answer or for ever; tell the lead to answer what is refused to
/// them; or tell a lead who has the piece about themselves.
#[test]
fn a_comment_nobody_answers_in_ten_minutes_is_told_once_to_who_can_help() {
    let post = Post::new();
    post.desk.room.runs(&[("developer/work/T-0001/Sink", LEAD)]);
    let door = post.say(1, at_row("T-0002", "Door"));
    post.say(2, at_row("T-0001", "Oven"));
    post.say(3, at_row("T-0001", "Sink"));
    let copy = post.say(4, about("T-0001", "is it off?"))[1].id;
    post.desk.room.runs(&[
        ("developer/work/T-0002/Door", ME),
        ("developer/work/T-0001/Sink", LEAD),
    ]);
    post.answer(ME, door[0].id, "It is shut.", false)
        .expect("an answer");
    let told = |minutes: i64| {
        let now = start() + SignedDuration::from_mins(minutes);
        let next = WordMail {
            clock: Arc::new(StoppedAt(now)),
            ..post.next()
        };
        next.tend();
        post.waits()
    };
    assert_eq!(told(9), []);
    assert_eq!(told(61), [], "it is an old one");
    let at_piece = |word: u32, row: &str| {
        format!(
            "W-000{word} waits 10 minutes for its answer at developer/work/T-0001/{row}: About T-0001/{row}: is it \
             off?\nFind somebody for it, or speak with whoever has it."
        )
    };
    let whole = format!(
        "W-0004 waits 10 minutes for its answer: About T-0001: is it off?\nAnswer it with `co msg send owner --re {copy}`, or \
         wake me."
    );
    let once = [
        (at_piece(2, "Oven"), vec![LEAD.to_owned()]),
        (at_piece(3, "Sink"), vec![BOSS.to_owned()]),
        (whole, vec![BOSS.to_owned()]),
    ];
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

/// Breaks: let a manager answer a line to a worker or a lead on their copy; or keep the one it asks from answering.
#[test]
fn only_the_member_a_line_asks_answers_it() {
    let post = Post::of(Desk::new().of_workers());
    let sent = post.say(1, line("me", "is the oven off?"));
    let refused = post
        .answer(BOSS, sent[1].id, "It is.", false)
        .expect_err("another's");
    assert_eq!(
        refused,
        "me answers W-0001, and the owner gets one answer: write to me what it should say"
    );
    assert!(post.answer(ME, sent[0].id, "It is.", false).is_ok());

    let sent = post.say(2, line("lead-1", "is the oven off?"));
    let refused = post
        .answer(BOSS, sent[1].id, "It is.", false)
        .expect_err("a lead's");
    assert!(refused.starts_with("lead-1 answers W-0002"), "{refused}");
    assert!(post.answer(LEAD, sent[0].id, "It is.", false).is_ok());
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
        about: None,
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
