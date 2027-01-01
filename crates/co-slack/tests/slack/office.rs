//! The team and the model of the tests, and the channel they are spoken to in.

use std::sync::{
    Arc,
    Mutex,
    mpsc::{
        Receiver,
        SyncSender,
    },
};

use co_core::{
    Approvals,
    At,
    Build,
    ChatMessage,
    Config,
    attached::FileKind,
};
use co_reader::{
    Ask,
    AskError,
    Earlier,
    FileContent,
    GivenFile,
    Leaving,
    LeftOut,
    Replied,
    Reply as Answer,
    ReplyError,
    Shelf,
    Written,
};
use co_slack::{
    Asked,
    Attendant,
    Book,
    Cancelled,
    ChatAsker,
    ChatQuestion,
    ChatTask,
    Handover,
    Heard,
    Mind,
    News,
    NewsId,
    SlackSettings,
    TalkBefore,
    Team,
    TeamQuestion,
    TeamShut,
};
use jiff::Timestamp;
use serde::Deserialize;

use crate::made_up::{
    MadeUp,
    Reply,
};

pub(crate) const SETTINGS: &str = r#"
sites = ["https://shop.test"]

[default]
company = "read"
outside = "none"
channels = "write"

[[workspace]]
id = "T0EXAMPLE"

[[person]]
id = "T0EXAMPLE/U0ADA"
name = "Ada"
may = "write"

[limits]
person_an_hour = 2
day = 5
kept_for_writers = 2
tasks_a_day = 20
task_characters = 4000
at_once = 1
dollars_an_answer = 0.05
answer_within = "3m"

[answers]
model = "a-model"
"#;

const ADDRESS: Reply = Reply(
    200,
    "",
    r#"{"ok":true,"url":"ws://127.0.0.1:PORT/link/?ticket=1"}"#,
);
const OWN: Reply = Reply(
    200,
    "",
    r#"{"ok":true,"team_id":"T0EXAMPLE","user_id":"U0BOT","bot_id":"B0BOT"}"#,
);
const SHOP: Reply = Reply(200, "", r#"{"ok":true,"channel":{"id":"C0SHOP"}}"#);
const DIRECT: Reply = Reply(
    200,
    "",
    r#"{"ok":true,"channel":{"id":"D0ADA","is_im":true,"user":"U0ADA"}}"#,
);
const OURS: Reply = Reply(
    200,
    "",
    r#"{"ok":true,"members":["U0ADA","U0CAT","U0BOT"]}"#,
);
pub(crate) const WITH_A_GUEST: Reply = Reply(
    200,
    "",
    r#"{"ok":true,"members":["U0ADA","U0GUS","U0BOT"]}"#,
);
const USERS: Reply = Reply(
    200,
    "",
    r#"{"ok":true,"members":[
        {"id":"U0ADA","team_id":"T0EXAMPLE","is_restricted":false,"is_ultra_restricted":false},
        {"id":"U0CAT","team_id":"T0EXAMPLE","is_restricted":false,"is_ultra_restricted":false},
        {"id":"U0GUS","team_id":"T0EXAMPLE","is_restricted":true,"is_ultra_restricted":false},
        {"id":"U0BOT","team_id":"T0EXAMPLE","is_bot":true}
    ]}"#,
);
pub(crate) const POSTED: Reply = Reply(
    200,
    "",
    r#"{"ok":true,"channel":"C0SHOP","ts":"1760000005.000100"}"#,
);
pub(crate) const FAILED: Reply = Reply(500, "", "");
/// A place whose history the application may not read.
pub(crate) const UNREADABLE: Reply = Reply(
    200,
    "",
    r#"{"ok":false,"error":"missing_scope","needed":"mpim:history"}"#,
);
pub(crate) const DELETED: Reply = Reply(200, "", r#"{"ok":true}"#);
pub(crate) const MEMBERS: &str = "conversations.members?channel=C0SHOP&limit=200";
pub(crate) const REPLIES: &str = "conversations.replies?channel=C0SHOP&ts=1760000000%2E000100&limit=200&include_all_metadata=true";
/// The thread before anything was answered.
pub(crate) const ASKED: Reply = Reply(
    200,
    "",
    r#"{"ok":true,"messages":[
        {"type":"message","user":"U0ADA","text":"When is it shut?","ts":"1760000000.000100"}
    ]}"#,
);
/// The thread with the application's answer to its first message.
pub(crate) const ANSWERED: Reply = Reply(
    200,
    "",
    r#"{"ok":true,"messages":[
        {"type":"message","user":"U0ADA","text":"When is it shut?","ts":"1760000000.000100"},
        {"type":"message","user":"U0BOT","bot_id":"B0BOT","text":"At six.","ts":"1760000005.000100",
         "metadata":{"event_type":"company_answer","event_payload":{"mark":"1760000000.000100"}}}
    ]}"#,
);

/// A Slack whose channel only the company reads, but where `replies` say otherwise.
pub(crate) fn slack(replies: &[(&'static str, &[Reply])]) -> MadeUp {
    let usual: [(&'static str, &[Reply]); 9] = [
        ("auth.test", &[OWN]),
        ("conversations.info?channel=C0SHOP", &[SHOP]),
        ("conversations.info?channel=D0ADA", &[DIRECT]),
        (MEMBERS, &[OURS]),
        ("users.list?limit=200", &[USERS]),
        (REPLIES, &[ASKED]),
        ("chat.postMessage", &[POSTED]),
        ("chat.delete", &[DELETED]),
        ("apps.connections.open", &[ADDRESS]),
    ];
    MadeUp::with(&[&usual[..], replies].concat())
}

/// Both ends of a wait for news: after which it is asked, and what comes.
type Awaited = (SyncSender<Option<NewsId>>, Receiver<News>);

/// The team and the model, which do what a test laid down and keep what they were asked.
pub struct Office {
    pub ask: Ask,
    /// Whether a source shows the answer.
    pub knows: bool,
    pub handover: Option<Handover>,
    pub asked: Option<Asked>,
    pub cancelled: Cancelled,
    /// Where a reply waits: it says that it began, and goes on when it is told to.
    pub pause: Mutex<Option<(SyncSender<()>, Receiver<()>)>>,
    /// The news it has: it says after which it is asked, and gives what it is given.
    pub news: Mutex<Option<Awaited>>,
    /// How often its sources don't come before they do.
    pub shut: Mutex<u32>,
    /// How often it takes no task and no question before it does.
    pub full: Mutex<u32>,
    /// The messages that the team forgot.
    pub forgotten: Vec<ChatMessage>,
    /// The numbers of the files that show a credential.
    pub credentials: Vec<u32>,
    /// Whether a question that no source answers needs a file that was not read.
    pub needs_file: bool,
    /// The numbers of the files that cost too much to read.
    pub heavy: Vec<u32>,
    /// The files that each question came with, as the model got them.
    read: Mutex<Vec<Vec<GivenFile>>>,
    /// What was said before each question, as the model got it.
    threads: Mutex<Vec<Vec<Earlier>>>,
    did: Mutex<Vec<Did>>,
    /// What the files of each message that was sorted seemed to be.
    kinds: Mutex<Vec<Vec<FileKind>>>,
    /// How often somebody looked through files.
    looks: Mutex<u32>,
    /// The messages of each question which are forgotten.
    forgot: Mutex<Vec<Vec<ChatMessage>>>,
}

/// What the team or the model was asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Did {
    Sorted { in_task: bool },
    Replied,
    Handed(ChatTask),
    Asked(TeamQuestion),
    Cancelled(ChatMessage, ChatAsker),
}

impl Office {
    pub fn that_reads(ask: Ask) -> Office {
        Office {
            ask,
            knows: true,
            handover: Some(Handover::Taken),
            asked: Some(Asked::Taken),
            cancelled: Cancelled::Cancelled,
            pause: Mutex::default(),
            news: Mutex::default(),
            shut: Mutex::default(),
            full: Mutex::default(),
            forgotten: Vec::new(),
            credentials: Vec::new(),
            needs_file: false,
            heavy: Vec::new(),
            read: Mutex::default(),
            threads: Mutex::default(),
            did: Mutex::default(),
            kinds: Mutex::default(),
            looks: Mutex::default(),
            forgot: Mutex::default(),
        }
    }

    /// The messages of each question which are forgotten.
    pub fn forgot(&self) -> Vec<Vec<ChatMessage>> {
        self.forgot.lock().expect("the questions").clone()
    }

    /// The files of each question that the model answered.
    pub fn read(&self) -> Vec<Vec<GivenFile>> {
        self.read.lock().expect("the files").clone()
    }

    /// What was said before each question that the model answered.
    pub fn threads(&self) -> Vec<Vec<Earlier>> {
        self.threads.lock().expect("the threads").clone()
    }

    /// What the files of each message that was sorted seemed to be.
    pub fn kinds(&self) -> Vec<Vec<FileKind>> {
        self.kinds.lock().expect("the kinds").clone()
    }

    /// How often somebody looked through files.
    pub fn looks(&self) -> u32 {
        *self.looks.lock().expect("the count")
    }

    /// Fails as often as it is `full`.
    fn has_room(&self) -> Result<(), TeamShut> {
        let mut full = self.full.lock().expect("the count");
        match full.checked_sub(1) {
            Some(left) => {
                *full = left;
                Err(TeamShut("no room".to_owned()))
            }
            None => Ok(()),
        }
    }

    fn note(&self, did: Did) {
        self.did.lock().expect("the notes").push(did);
    }

    pub fn did(&self) -> Vec<Did> {
        self.did.lock().expect("the notes").clone()
    }
}

impl Team for &Office {
    fn settings(&self) -> Result<Arc<SlackSettings>, TeamShut> {
        Ok(Arc::new(SETTINGS.parse().expect("the settings read")))
    }

    fn shelf(&self) -> Result<Arc<Shelf>, TeamShut> {
        let mut shut = self.shut.lock().expect("the count");
        match shut.checked_sub(1) {
            Some(left) => {
                *shut = left;
                Err(TeamShut("no sources here".to_owned()))
            }
            None => Ok(Arc::default()),
        }
    }

    fn rules(&self) -> Result<Arc<str>, TeamShut> {
        Ok(Arc::from("Name the unit."))
    }

    fn forgotten(&self, messages: &[ChatMessage]) -> Result<Vec<ChatMessage>, TeamShut> {
        let mut forgot = self.forgot.lock().expect("the questions");
        forgot.push(messages.to_vec());
        let mut asked = messages.to_vec();
        asked.retain(|one| self.forgotten.contains(one));
        Ok(asked)
    }

    fn forgot_talk(&self, talk: &TalkBefore) -> Result<bool, TeamShut> {
        Ok(self.forgotten.iter().any(|one| talk.holds(one)))
    }

    fn hand(&self, task: &ChatTask) -> Result<Option<Handover>, TeamShut> {
        self.has_room()?;
        self.note(Did::Handed(task.clone()));
        Ok(self.handover.clone())
    }

    fn ask(&self, question: &TeamQuestion) -> Result<Option<Asked>, TeamShut> {
        self.has_room()?;
        self.note(Did::Asked(question.clone()));
        Ok(self.asked.clone())
    }

    fn cancel(&self, task: &ChatMessage, by: &ChatAsker) -> Result<Cancelled, TeamShut> {
        self.note(Did::Cancelled(task.clone(), by.clone()));
        Ok(self.cancelled)
    }

    fn news(&self, after: Option<NewsId>) -> Result<Vec<News>, TeamShut> {
        let shut = || TeamShut("no news here".to_owned());
        let news = self.news.lock().expect("the news");
        let (asked, given) = news.as_ref().ok_or_else(shut)?;
        asked.send(after).map_err(|_| shut())?;
        Ok(vec![given.recv().map_err(|_| shut())?])
    }
}

impl Mind for &Office {
    fn sort(&self, written: Written<'_>, _: &SlackSettings) -> Result<Ask, AskError> {
        self.note(Did::Sorted {
            in_task: written.in_task,
        });
        let mut kinds = self.kinds.lock().expect("the kinds");
        kinds.push(written.files.to_vec());
        Ok(self.ask)
    }

    fn reply(&self, asked: &ChatQuestion<'_>) -> Result<Replied, ReplyError> {
        assert_eq!(asked.rules, "Name the unit.");
        self.note(Did::Replied);
        self.read
            .lock()
            .expect("the files")
            .push(asked.files.to_vec());
        self.threads
            .lock()
            .expect("the threads")
            .push(asked.thread.to_vec());
        if let Some((began, goes_on)) = self.pause.lock().expect("the pause").take() {
            began.send(()).expect("the test waits");
            goes_on.recv().expect("the test goes on");
        }
        Ok(Replied {
            reply: match self.knows {
                true => Answer::Told(Leaving::from("At six.")),
                false if self.needs_file => Answer::Unread,
                false => Answer::Unknown,
            },
            spent: Default::default(),
        })
    }

    fn weigh(&self, files: &mut [GivenFile], _: &SlackSettings) {
        for file in files {
            if self.heavy.contains(&file.number) {
                file.content = FileContent::Left(LeftOut::Heavy);
            }
        }
    }

    fn clean(&self, files: &mut [GivenFile], _: &SlackSettings) {
        *self.looks.lock().expect("the count") += 1;
        for file in files {
            if self.credentials.contains(&file.number) {
                file.content = FileContent::Left(LeftOut::Credential);
            }
        }
    }
}

/// `seconds` after the first message.
pub(crate) fn at(seconds: i64) -> At {
    At::from(Timestamp::from_second(1_760_000_000 + seconds).expect("a time"))
}

/// The message `user` wrote `seconds` after the first one, in a thread of its own.
pub(crate) fn heard(user: &str, words: &str, seconds: i64) -> Heard {
    let time = format!("{}.000100", 1_760_000_000 + seconds)
        .parse()
        .expect("a time");
    Heard {
        conversation: "T0EXAMPLE/C0SHOP".parse().expect("a channel"),
        time,
        thread: time,
        from: format!("T0EXAMPLE/{user}").parse().expect("a person"),
        words: words.to_owned(),
        files: false,
    }
}

impl MadeUp {
    /// The application with `office` behind it.
    pub(crate) fn attendant<'o>(
        &self,
        office: &'o Office,
    ) -> Attendant<&'o Office, &'o Office> {
        let approvals: Approvals = Config::load(&Build::compiled())
            .expect("the build files")
            .approvals;
        let book = Book::open(self.folder(), at(0)).expect("a record");
        Attendant::new(self.slack(), book, office, office, approvals)
            .expect("an application")
    }
}

#[derive(Debug, PartialEq, Eq, Deserialize)]
pub(crate) struct Post {
    pub channel: String,
    pub thread_ts: Option<String>,
    pub text: String,
}
