//! `page.talk`: what was said about a task.

use std::collections::BTreeSet;
use std::fs;
use std::sync::{Arc, Mutex};

use co_core::company::OWNER;
use co_core::daemon::Serves as _;
use co_core::{
    Clock as _, Config, DecisionId, MemberName, PullRequestRef, Refusal, RunRef, StaffLimits, TaskId, Way, WordId,
};
use co_ledger::decisions::Draft;
use co_messages::awaited::Item;
use co_messages::files::Sum;
use co_messages::messages::mailroom::Mailroom;
use co_messages::messages::record::{Ending, Read, Record, RunNow, Sent};
use co_messages::msg::question::{Decides, Deciding, OwnersAnswer, Questioning};
use co_messages::msg::wait::{Heard, Hearing};
use co_messages::send::{Sending, Settlements};
use co_messages::word::{Came, Company as WordCompany, Form, PauseNotices, Word, WordMail, Worded, Words};
use co_page::talk::{Ask, Talk, TaskTalk};

use crate::{Build, Company, Hand, LEAD, Mail, Member, Outcome, Present, TASKS};

const MANAGER: &str = "local_manager";
const MEMBERS: [Member; 2] = [("manager", MANAGER, "manager"), ("team-lead", LEAD, "lead-1")];

/// Every task of the company is open and led by its one team lead.
pub(crate) struct Led;

impl WordCompany for Led {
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

    fn lead(&self, _: &TaskId) -> Result<Option<String>, Refusal> {
        Ok(Some(LEAD.into()))
    }

    fn files(&self) -> BTreeSet<Sum> {
        BTreeSet::new()
    }
}

/// What a question of a task would need: nobody asks one here.
struct Unasked;

impl Settlements for Unasked {
    fn settled(&self, _: &PullRequestRef) -> Result<Option<Ending>, Refusal> {
        Ok(None)
    }

    fn run(&self, _: &RunRef) -> Result<RunNow, Refusal> {
        Ok(RunNow::default())
    }
}

impl Hearing for Unasked {
    fn look(&self) -> Box<dyn Heard + '_> {
        unreachable!("nobody waits for an answer")
    }
}

impl Decides for Unasked {
    fn decide(&self, _: &OwnersAnswer<'_>) -> Result<DecisionId, Refusal> {
        Err(Refusal::new("nobody asked a question"))
    }
}

/// The owner's words of one browser, and the clock they are written down by.
struct Desk {
    mail: WordMail,
    clock: Arc<Hand>,
}

impl Desk {
    fn of(company: &Company) -> Outcome<Desk> {
        let Config {
            approvals,
            routing,
            roles,
        } = Config::load(&Build::compiled())?;
        let clock = Arc::new(Hand::at("2026-05-04T08:00:00Z")?);
        let room = company.room(Vec::new())?;
        let words = Arc::new(Words::open(
            &company.home.path().join("words"),
            Arc::new(Led),
            approvals.clone(),
            clock.clone(),
        ));
        let limits = Arc::new(StaffLimits::default());
        let questions = Questioning {
            sending: Sending {
                room: Arc::clone(&room),
                staff: company.staff(),
                secrets: Arc::new(approvals),
                settlements: Arc::new(Unasked),
                hearing: Arc::new(Unasked),
                clock: clock.clone(),
                limits: Arc::clone(&limits),
                roles: Arc::new(roles),
            },
            store: Arc::clone(company.store().reading()),
            routing: routing.clone(),
            deciding: Arc::new(Deciding::by(Arc::new(Unasked), Arc::clone(&words))),
            build: company.build(),
        };
        let mail = WordMail {
            store: company.store(),
            words,
            room: Arc::clone(&room),
            staff: company.staff(),
            limits,
            pause: PauseNotices {
                room,
                staff: company.staff(),
                store: Arc::clone(company.store().reading()),
                clock: clock.clone(),
                turn: Mutex::default(),
            },
            questions,
            routing,
            clock: clock.clone(),
        };
        Ok(Desk { mail, clock })
    }

    /// The owner writes `text` about `task` at `at`; the word's id and the message the task's lead got.
    fn write(&self, at: &str, task: &str, text: &str) -> Outcome<(WordId, Sent)> {
        self.clock.set(at)?;
        let word = Word::About {
            task: task.parse()?,
            text: text.into(),
        };
        let form = Form {
            form: format!("{:032x}", self.clock.now().as_second()).parse()?,
            mark: self.mail.words.ask(word.clone(), &[])?.mark,
            files: Vec::new(),
            word,
        };
        let came = Came {
            browser: "browser",
            way: Way::Inside,
        };
        let id = match self.mail.say(came, &form) {
            Worded::Said { id, .. } => id,
            other => return Err(format!("the word was not taken: {other:?}").into()),
        };
        let (sent, _) = self.mail.room.read(|mailroom| mailroom.word_lines(id));
        let first = sent.first().ok_or("the word went to nobody")?;
        Ok((id, first.message()?))
    }

    /// The team lead reads `asked` a minute after it came.
    fn read(&self, asked: &Sent, at: &str) -> Outcome {
        let read = Read {
            id: asked.id,
            reader: LEAD.into(),
            at: at.parse()?,
        };
        Ok(self.mail.room.add(vec![Record::Read(read)])?)
    }
}

/// Two sayings from elsewhere, one with a decision that was replaced, and two words on the page, one answered.
pub(crate) fn sample() -> Outcome<Talk> {
    let company = Company::of(&MEMBERS)?;
    for (nth, task) in TASKS[..2].iter().enumerate() {
        company.open(task, nth)?;
    }
    fs::write(
        company.tasks().join("T-0001/intake.md"),
        format!("- **{OWNER}, 2026-05-01, chat**: \"I want a shop for seeds.\"\n"),
    )?;
    let door = |settles: &str, supersedes: Option<&str>| -> Outcome<Draft> {
        Ok(Draft {
            said: "2026-05-02T10:00Z".parse()?,
            words: "They pay at the door.\nNo card, no account.".into(),
            settles: settles.into(),
            task: Some("T-0001".into()),
            source: "chat:1".parse()?,
            supersedes: supersedes.map(str::parse).transpose()?,
            reach: None,
            word: None,
            keeps: None,
        })
    };
    // The page shows no mail address.
    company.record(door("Customers pay at the door, bills go to till@example.com.", None)?)?;
    company.record(door("Customers pay at the door.", Some("P-0001"))?)?;

    let desk = Desk::of(&company)?;
    desk.write("2026-05-04T08:00:00Z", "T-0002", "Where do the buses stop?")?;
    let (word, asked) = desk.write("2026-05-04T09:00:00Z", "T-0001", "When can I see the calendar?")?;
    desk.read(&asked, "2026-05-04T09:01:00+00:00")?;
    let id = desk.mail.room.read(Mailroom::next_id);
    let ready = Mail {
        at: "2026-05-04T09:05:00+00:00",
        from: (LEAD, "lead-1"),
        to: &word.to_string(),
        text: "The calendar is ready: https://github.com/acme/site/pull/12 has it.",
    };
    let answer = Sent {
        answer: true,
        reply: Some(asked.id),
        ..ready.sent(id)?
    };
    desk.mail.room.add(vec![Record::Sent(answer)])?;
    desk.write("2026-05-04T09:20:00Z", "T-0001", "Print the day on the bill too.")?;

    let route = TaskTalk {
        store: Arc::clone(company.store().reading()),
        words: desk.mail.words,
        room: desk.mail.room,
        staff: company.staff(),
        at_work: Present,
        screens: company.screens(),
        build: company.build(),
        clock: desk.clock,
    };
    Ok(route.serve(Ask {
        task: Some("T-0001".parse()?),
        before: None,
    })?)
}
