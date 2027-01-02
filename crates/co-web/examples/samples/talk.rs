//! `page.talk` and `page.mail`: what was said about a task, and what of it the owner has not read.

use std::{
    collections::BTreeSet,
    fs,
    sync::{
        Arc,
        Mutex,
        mpsc,
    },
};

use co_core::{
    Clock as _,
    DecisionId,
    Finished,
    MemberName,
    PrLinked,
    PrRow,
    PrSettled,
    PrState,
    PullRequestRef,
    Refusal,
    RowsDesigned,
    RunRef,
    StaffLimits,
    TaskId,
    Told as Note,
    Way,
    WordId,
    attached::{
        Attached,
        FileKind,
        FileName,
        Sum,
    },
    company::OWNER,
    daemon::Serves as _,
};
use co_fixtures::{
    settings::settings,
    tasks::pull,
};
use co_github::RunStand;
use co_ledger::decisions::{
    Draft,
    KeptLedger,
    RowName,
};
use co_messages::{
    awaited::Item,
    messages::{
        mailroom::Mailroom,
        questions::{
            Asked,
            PutToOwner,
            Question,
        },
        record::{
            Awaited,
            Ending,
            MessageId,
            Read,
            Record,
            Sent,
            Settling,
        },
    },
    msg::{
        question::{
            Decides,
            Deciding,
            OwnersAnswer,
            Questioning,
        },
        wait::{
            Heard,
            Hearing,
        },
    },
    question::About,
    send::{
        Sending,
        Settlements,
    },
    word::{
        Came,
        CommentReader,
        Company as WordCompany,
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
    mail::{
        Mail as Signs,
        Unread,
    },
    seen::Seen,
    talk::{
        Ask,
        Talk,
        TaskTalk,
    },
};

use crate::{
    Company,
    HEAD,
    Hand,
    LEAD,
    Mail,
    Member,
    Outcome,
    Present,
    TASKS,
};

const MANAGER: &str = "local_manager";
/// The manager and the team lead.
pub(crate) const MEMBERS: [Member; 2] = [
    ("manager", MANAGER, "manager"),
    ("team-lead", LEAD, "lead-1"),
];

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

    /// The row `Map` waits for whoever takes it; of everything else the lead is asked.
    fn goes_to(
        &self,
        task: &TaskId,
        row: Option<&RowName>,
    ) -> Result<CommentReader, Refusal> {
        let lead = Some(LEAD.into());
        Ok(match row.filter(|row| row.to_string() == "Map") {
            Some(row) => CommentReader::Piece {
                action: format!("developer/work/{task}/{row}")
                    .parse()
                    .map_err(Refusal::of)?,
                lead,
            },
            None => CommentReader::Member {
                lead,
                why: NoPiece::Epic,
            },
        })
    }

    fn files(&self) -> Result<BTreeSet<Sum>, Refusal> {
        Ok(BTreeSet::new())
    }
}

/// What a question of a task would need: nobody asks one here.
struct Unasked;

impl Settlements for Unasked {
    fn settled(&self, _: &PullRequestRef) -> Result<Option<Ending>, Refusal> {
        Ok(None)
    }

    fn settling(&self, _: &PullRequestRef) -> Result<Option<Settling>, Refusal> {
        Ok(None)
    }

    fn run(&self, _: &RunRef) -> Result<RunStand, Refusal> {
        Ok(RunStand::default())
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
pub(crate) struct Desk {
    mail: WordMail,
    clock: Arc<Hand>,
}

impl Desk {
    fn of(company: &Company) -> Outcome<Desk> {
        let settings = settings(StaffLimits::default());
        let clock = Arc::new(Hand::at("2026-05-04T08:00:00Z")?);
        let room = company.room(Vec::new())?;
        let words = Arc::new(Words::open(
            &company.home.path().join("words"),
            Arc::new(Led),
            settings.clone(),
            clock.clone(),
        ));
        let questions = Questioning {
            sending: Sending {
                room: Arc::clone(&room),
                staff: company.staff(),
                secrets: Arc::new(settings.clone()),
                settlements: Arc::new(Unasked),
                hearing: Arc::new(Unasked),
                clock: clock.clone(),
                settings: settings.clone(),
            },
            store: Arc::clone(company.store().reading()),
            deciding: Arc::new(Deciding::by(Arc::new(Unasked), Arc::clone(&words))),
            ledger: Arc::new(KeptLedger::of(Arc::clone(company.store().reading()))),
            build: company.build(),
        };
        let mail = WordMail {
            store: company.store(),
            words,
            room: Arc::clone(&room),
            staff: company.staff(),
            settings,
            notices: WorkNotices {
                room,
                staff: company.staff(),
                clock: clock.clone(),
                turn: Mutex::default(),
            },
            questions,
            clock: clock.clone(),
            wakes: mpsc::sync_channel(1).0,
        };
        Ok(Desk { mail, clock })
    }

    /// The owner writes `text` about `task` at `at`; the word's id and the message the task's lead got.
    fn write(&self, at: &str, task: &str, text: &str) -> Outcome<(WordId, Sent)> {
        self.write_at(None, at, task, text)
    }

    /// The same at `row` of the task's plan.
    pub(crate) fn write_at(
        &self,
        row: Option<&str>,
        at: &str,
        task: &str,
        text: &str,
    ) -> Outcome<(WordId, Sent)> {
        self.clock.set(at)?;
        let word = Word::About {
            task: task.parse()?,
            row: row.map(str::parse).transpose()?,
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

    /// `member` answers `word`, which reached it as `asked`, at `at`.
    pub(crate) fn answer(
        &self,
        (_, session, name): Member,
        (word, asked): (WordId, &Sent),
        at: &str,
        text: &str,
    ) -> Outcome {
        let mail = Mail {
            at,
            from: (session, name),
            to: &word.to_string(),
            text,
        };
        let answer = Sent {
            answer: true,
            reply: Some(asked.id),
            ..mail.sent(self.mail.room.read(Mailroom::next_id))?
        };
        Ok(self.mail.room.add(vec![Record::Sent(answer)])?)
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

/// A company with what its owner said and got.
pub(crate) struct Told {
    pub(crate) company: Company,
    pub(crate) desk: Desk,
    /// How far the owner read: nothing of the day of the words.
    pub(crate) seen: Arc<Seen>,
}

impl Told {
    /// `company`, whose owner has said nothing yet.
    pub(crate) fn of(company: Company) -> Outcome<Told> {
        let desk = Desk::of(&company)?;
        let folder = company.home.path().join("words");
        let seen = Seen::open(&folder, Arc::clone(&desk.mail.room), desk.clock.clone());
        Ok(Told {
            company,
            desk,
            seen: Arc::new(seen),
        })
    }

    pub(crate) fn talk(&self) -> TaskTalk<Present> {
        let Told { company, desk, .. } = self;
        TaskTalk {
            store: Arc::clone(company.store().reading()),
            ledger: company.ledger(),
            words: Arc::clone(&desk.mail.words),
            room: Arc::clone(&desk.mail.room),
            staff: company.staff(),
            at_work: Present,
            screens: company.screens(),
            build: company.build(),
            clock: desk.clock.clone(),
        }
    }
}

/// `page.mail`: an answer, a question and what merged, none of them read.
pub(crate) fn mail() -> Outcome<Signs> {
    let told = told()?;
    let route = Unread {
        talk: Arc::new(told.talk()),
        seen: Arc::clone(&told.seen),
    };
    Ok(route.serve(())?)
}

/// `page.talk`: the talk of the first task.
pub(crate) fn sample() -> Outcome<Talk> {
    let ask = Ask {
        task: Some("T-0001".parse()?),
        row: None,
        before: None,
        said: None,
    };
    Ok(told()?.talk().serve(ask)?)
}

/// The question whether the shop delivers on Sundays, which waits on the owner as the item 5 of their list.
fn sundays() -> Outcome<Awaited> {
    Ok(Awaited {
        n: 5,
        by: LEAD.into(),
        at: "2026-05-04T09:10:00+00:00".parse()?,
        what: "Offer delivery on Sundays?".into(),
        recommend: "yes".parse()?,
        link: None,
        run: None,
        details: None,
        button: None,
    })
}

/// `item` of the owner's list as the team lead's question about the calendar of the first task, which the message `ask`
/// carries.
pub(crate) fn asked(item: Awaited, ask: MessageId) -> Outcome<Vec<Record>> {
    let question = Question {
        difference: None,
        id: "Q-0001".parse()?,
        at: item.at,
        asker: LEAD.into(),
        about: About {
            task: "T-0001".parse()?,
            row: Some("Calendar".parse()?),
        },
        what: item.what.clone(),
        why: "One in five orders asks for a Sunday.".into(),
        choices: Vec::new(),
        recommend: None,
        because: String::new(),
        blocks: false,
        needs: Vec::new(),
        told: Vec::new(),
    };
    let put = PutToOwner {
        id: question.id,
        by: LEAD.into(),
        at: item.at,
        item: item.n,
        advice: String::new(),
    };
    let sent = Mail {
        at: &item.at.to_string(),
        from: (LEAD, "lead-1"),
        to: "owner",
        text: &item.what,
    };
    let sent = Sent {
        to: Vec::new(),
        notice: true,
        ..sent.sent(ask)?
    };
    let asked = Asked {
        question,
        to: "owner".into(),
        ask,
    };
    Ok(vec![
        Record::QuestionAsked(asked),
        Record::Sent(sent),
        Record::Awaited(item),
        Record::QuestionPutToOwner(put),
    ])
}

/// The company of the talk. Its first task has two sayings from elsewhere, one with a decision that was replaced, two
/// comments on the page, one answered and one at a row that nobody has, a question that waits on the owner, and what merged. A
/// note, that question, the merge and an end are of the row that is done.
fn told() -> Outcome<Told> {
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
            owes_word: false,
            reach: None,
            word: None,
            message: None,
            question: None,
            keeps: None,
            wanted: None,
        })
    };
    // The page shows no mail address.
    company.record(door(
        "Customers pay at the door, bills go to till@example.com.",
        None,
    )?)?;
    company.record(door("Customers pay at the door.", Some("P-0001"))?)?;

    let url = "https://github.com/acme/site/pull/12";
    let link = PrLinked {
        url: pull(url).into(),
        author: String::new(),
    };
    let named = PrRow {
        url: pull(url).into(),
        row: "Calendar".into(),
        beside: Vec::new(),
    };
    for body in [link.into(), named.into()] {
        company.log("T-0001", "2026-05-03T09:00:00+00:00", "local_dev", body)?;
    }
    let merged = PrSettled {
        url: pull(url).into(),
        state: PrState::Merged,
    };
    company.log(
        "T-0001",
        "2026-05-04T08:30:00+00:00",
        "local_dev",
        merged.into(),
    )?;
    let finished = |row: &str, dropped: Option<&str>| Finished {
        row: row.into(),
        dropped: dropped.map(str::to_owned),
        ..Finished::default()
    };
    let designed = RowsDesigned {
        rows: vec!["Calendar".into(), "Map".into()],
        of: "Delivery".into(),
        url: pull("https://github.com/acme/site/pull/11"),
        commit: HEAD.parse()?,
    };
    let split = finished("Delivery", Some("its design split it"));
    for (at, body) in [
        ("2026-05-02T12:00:00+00:00", designed.into()),
        ("2026-05-02T12:00:00+00:00", split.into()),
        (
            "2026-05-04T08:31:00+00:00",
            finished("Calendar", None).into(),
        ),
    ] {
        company.log("T-0001", at, "local_dev", body)?;
    }

    let note = Note {
        text:
            "The calendar shows each open day. The shop's hours come from one list now."
                .into(),
        files: vec![Attached {
            sum: Sum::from([7; 32]),
            name: FileName::from("calendar.png".to_owned()),
            kind: FileKind::Png,
            size: 48_200,
        }],
        row: Some("Calendar".into()),
        late: None,
    };
    company.log("T-0001", "2026-05-04T08:40:00+00:00", LEAD, note.into())?;

    let told = Told::of(company)?;
    let desk = &told.desk;
    desk.write("2026-05-04T08:00:00Z", "T-0002", "Where do the buses stop?")?;
    let (word, sent) = desk.write_at(
        Some("Calendar"),
        "2026-05-04T09:00:00Z",
        "T-0001",
        "When can I see the calendar?",
    )?;
    desk.read(&sent, "2026-05-04T09:01:00+00:00")?;
    let ready = "The calendar is ready: https://github.com/acme/site/pull/12 has it.";
    desk.answer(
        MEMBERS[1],
        (word, &sent),
        "2026-05-04T09:05:00+00:00",
        ready,
    )?;
    let next = desk.mail.room.read(Mailroom::next_id);
    desk.mail.room.add(asked(sundays()?, next)?)?;
    desk.write(
        "2026-05-04T09:20:00Z",
        "T-0001",
        "Print the day on the bill too.",
    )?;
    desk.write_at(
        Some("Map"),
        "2026-05-04T09:30:00Z",
        "T-0001",
        "Show the bus stop too.",
    )?;

    Ok(told)
}
