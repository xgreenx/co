//! A review that is taken goes on in its own conversation, over the seats, the staff log and the files of the chats.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    error::Error,
    fs,
    path::PathBuf,
    sync::{
        Arc,
        mpsc,
    },
    thread,
    time::Duration,
};

use co_core::{
    At,
    Build,
    Clock,
    ForWhom,
    Home,
    Presence,
    Refusal,
    Scope,
    daemon::StoreId,
};
use co_fixtures::tasks::{
    URL,
    pull,
};
use co_ledger::times::Waits;
use co_messages::{
    envelope::Received,
    members::{
        KeptStaff,
        Sits,
    },
    messages::{
        mailroom::Runners,
        record::{
            MessageId,
            Wake,
        },
    },
    msg::runs::Sitting as _,
};
use co_store::{
    action::Action,
    roster::{
        Began,
        Change,
        Holds,
        Roster,
    },
    settings::SettingsSet,
};
use co_watch::{
    calls::{
        CallBoard,
        Taken,
    },
    conversations::{
        Conversations,
        exchange::{
            Came,
            Chats,
            Exchange,
            LaidCalls,
            Next,
            Opened,
            Opens,
            Told,
        },
    },
    duty::{
        Duty as _,
        Tell,
        news::Bell,
    },
};
use tempfile::TempDir;

use crate::calls::{
    AUTHOR,
    FIRST,
    NOW,
    READY,
    Seats,
    asking,
    asks,
};

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

/// What a new conversation begins as.
const BEGINS: &str =
    r#"{"type":"user","sessionId":"{conversation}","cwd":"{cwd}","timestamp":"{at}"}"#;
/// The work of the author.
const WORK: &str = "developer/work/T-0001/Menu";
/// The work of the peer.
const OTHER: &str = "developer/work/T-0009/Wall";
/// What the author's conversation and the peer's hold at first.
const TALKS: [(&str, &str, &str); 2] = [
    (
        AUTHOR,
        "7d0c1f9e-5b2a-4c3d-8e4f-000000000001",
        r#"{"cwd":"/work/author","text":"the work"}"#,
    ),
    (
        FIRST,
        "7d0c1f9e-5b2a-4c3d-8e4f-000000000002",
        r#"{"cwd":"/work/first","text":"another row"}"#,
    ),
];

/// Chats at rest, each with its conversation of [`TALKS`], which go on as the seats say.
struct AtRest {
    board: CallBoard,
    staff: Arc<KeptStaff>,
    settings: Arc<SettingsSet>,
    clock: Arc<dyn Clock + Send + Sync>,
    /// Who took a row.
    row: Option<Next>,
}

impl Chats for AtRest {
    fn next(
        &self,
        _: &BTreeMap<String, Action>,
        _: &dyn Fn(&str) -> bool,
    ) -> Result<Vec<Next>, Refusal> {
        let moving = self
            .board
            .moving(&self.settings, &self.staff.members()?.roster)?;
        let next = moving.into_iter().map(|(session, took)| Next {
            session,
            action: Some(took.action),
            apart: took.apart,
            read: Vec::new(),
        });
        let mut next: Vec<Next> = next.chain(self.row.clone()).collect();
        let roster = self.staff.members()?.roster;
        let mut leaving = self.board.opens_left(&roster, self.clock.now());
        leaving.retain(|session| next.iter().all(|one| one.session != *session));
        next.extend(leaving.into_iter().map(|session| Next {
            session,
            action: None,
            apart: false,
            read: Vec::new(),
        }));
        Ok(next)
    }

    fn awaits(&self, _: &str) -> Result<(), Refusal> {
        Ok(())
    }

    fn keeps(&self, _: &str) -> Result<Option<String>, Refusal> {
        Ok(None)
    }

    fn conversation(&self, session: &str) -> Result<Option<String>, Refusal> {
        let own = TALKS.iter().find(|one| one.0 == session);
        Ok(own.map(|(_, conversation, _)| (*conversation).to_owned()))
    }

    fn folder(&self, _: &str) -> Result<Option<String>, Refusal> {
        Ok(None)
    }

    fn is_live(&self, _: &str) -> Result<bool, Refusal> {
        Ok(false)
    }

    fn free(&self, _: &Roster) -> Result<BTreeSet<String>, Refusal> {
        Ok(BTreeSet::new())
    }

    fn read_since(&self, _: &str, _: At) -> Result<Vec<MessageId>, Refusal> {
        Ok(Vec::new())
    }

    fn messages(&self, _: &[MessageId]) -> Result<Vec<Received>, Refusal> {
        Ok(Vec::new())
    }

    fn runs(&self, _: &str) -> Result<bool, Refusal> {
        Ok(false)
    }

    fn end(&self, _: &str) -> Result<(), Refusal> {
        Ok(())
    }
}

/// Each member takes its review itself.
struct Unopened;

impl Opens for Unopened {
    fn opens(&self, _: Came<'_>) -> Result<Opened, Refusal> {
        Ok(Opened::default())
    }

    fn lands(&self, _: Came<'_>, _: &LaidCalls) -> Result<(), Refusal> {
        Ok(())
    }
}

/// The seats of a request, and the chats of its author and of a peer.
struct Case {
    seats: Seats,
    home: TempDir,
    build: TempDir,
    duty: Exchange<AtRest>,
    told: Told,
}

impl Case {
    fn open() -> Outcome<Case> {
        let mut seats = Seats::of(READY);
        let (home, build) = (TempDir::new()?, TempDir::new()?);
        let set = "for = [\"developer\"]\nbegins = \"begins.jsonl\"\n";
        fs::write(build.path().join("exchange.toml"), set)?;
        fs::write(build.path().join("begins.jsonl"), BEGINS)?;
        let before = seats.duty.settings.now();
        let mut config = before.config.clone();
        config.routing.fresh_start = ForWhom::Members(vec!["developer".to_owned()]);
        let set = SettingsSet {
            build: Build::at(build.path()),
            config,
            limits: before.limits.clone(),
        };
        seats.duty.settings = set.into();
        let duty = Exchange {
            store: Arc::clone(&seats.desk.store),
            home: Home::at(home.path()),
            id: StoreId::of(home.path())?,
            build: Build::at(build.path()),
            chats: AtRest {
                board: seats.duty.board.clone(),
                staff: Arc::clone(&seats.duty.staff),
                settings: seats.duty.settings.now(),
                clock: Arc::clone(&seats.desk.duties.sends.clock),
                row: None,
            },
            opens: Box::new(Unopened),
            noted: Vec::new(),
            rung: Bell::hung().1,
            waits: false,
            looks_at: None,
        };
        let case = Case {
            seats,
            home,
            build,
            duty,
            told: Told::default(),
        };
        let at: At = "2026-12-17T09:30:00+00:00".parse()?;
        for (session, conversation, talk) in TALKS {
            let file = case.file(session)?;
            fs::create_dir_all(file.parent().ok_or("a folder")?)?;
            fs::write(file, talk)?;
            let began = Began {
                at,
                session: session.to_owned(),
                conversation: conversation.to_owned(),
                empty: true,
            };
            case.seats.desk.roster(Change::Began(began), "began");
        }
        for ((session, conversation, _), work) in TALKS.into_iter().zip([WORK, OTHER]) {
            let holds = Holds {
                at,
                session: session.to_owned(),
                conversation: conversation.to_owned(),
                actions: vec![work.parse()?],
                begun: false,
                given: Vec::new(),
            };
            case.seats.desk.roster(Change::Holds(holds), "holds");
        }
        Ok(case)
    }

    /// The author took the review and read it in its conversation, which is given too.
    fn read_by_the_author() -> Outcome<(Case, String)> {
        let mut case = Case::open()?;
        case.seats.is(AUTHOR, "developer", Presence::Idle);
        case.seats.is(FIRST, "developer", Presence::Working);
        case.seats.called();
        assert!(case.takes(AUTHOR)?.moves);
        assert_eq!(case.pass(1)?.len(), 1);
        assert_eq!(case.pass(2)?, []);
        let read = format!("{}\n{{\"text\":\"what was read\"}}", case.talk(AUTHOR)?);
        fs::write(case.file(AUTHOR)?, &read)?;
        Ok((case, read))
    }

    /// Where the chat of `session` reads its conversation.
    fn file(&self, session: &str) -> Outcome<PathBuf> {
        let mut talks = TALKS.iter();
        let (_, name, _) = talks.find(|one| one.0 == session).ok_or("a chat")?;
        let projects = Home::at(self.home.path()).claude_projects();
        Ok(projects.join("-dev").join(format!("{name}.jsonl")))
    }

    fn talk(&self, session: &str) -> Outcome<String> {
        Ok(fs::read_to_string(self.file(session)?)?)
    }

    fn stored(&self, action: &Action) -> Outcome<PathBuf> {
        let (home, build) = (Home::at(self.home.path()), Build::at(self.build.path()));
        let id = StoreId::of(self.home.path())?;
        Ok(Conversations::of(&home, &id, &build)?.stored(action))
    }

    fn roster(&self) -> Outcome<Arc<Roster>> {
        Ok(self.seats.duty.staff.members()?.roster)
    }

    /// The chat of `session` takes the seat of the request.
    fn takes(&self, session: &str) -> Result<Taken, String> {
        let name = TALKS.iter().find(|one| one.0 == session).map(|one| one.1);
        let name = name.ok_or("it is no chat of these")?;
        self.seats.taken_from(session, name, Some(URL))
    }

    /// The same, while another ask reads the staff.
    fn takes_while_read(&self, session: &str) -> Outcome<Taken> {
        let talk = TALKS.iter().find(|one| one.0 == session).ok_or("a chat")?;
        let seats = self.seats.takes();
        let took = self.while_read(move || {
            let runs = talk.1.to_owned();
            let took = seats.take(&asking(session), &runs, Some(pull(URL).into()));
            took.map_err(|why| why.to_string())
        })?;
        Ok(took?)
    }

    /// What `asks` gives while another ask reads the staff, which lets go of it only after `asks` began.
    fn while_read<T: Send>(&self, asks: impl FnOnce() -> T + Send) -> Outcome<T> {
        let staff = &self.seats.duty.staff;
        let (holding, held) = mpsc::channel();
        let (release, released) = mpsc::channel::<()>();
        let (telling, told) = mpsc::channel();
        thread::scope(|scope| {
            scope.spawn(move || {
                staff.read(|_, _| {
                    holding.send(()).ok();
                    released.recv().ok();
                })
            });
            held.recv()?;
            scope.spawn(move || telling.send(asks()).ok());
            // Nothing tells that it waits for the staff: one that does not is over within this time.
            let early = told.recv_timeout(Duration::from_millis(300));
            release.send(()).ok();
            Ok(early.or_else(|_| told.recv())?)
        })
    }

    /// What waits at the review and the chat of the peer would read now.
    fn reads_at_review(&self) -> Outcome<Vec<String>> {
        let sits = self.seats.takes().sits();
        let set = self.seats.desk.duties.sends.settings.now();
        self.reads_by(self.seats.duty.staff.runs(sits.as_deref(), &set)?)
    }

    /// The same, where `runners` tell who runs what.
    fn reads_by(&self, runners: Runners) -> Outcome<Vec<String>> {
        self.seats.desk.knows(runners);
        Ok(self.seats.desk.room.read(|mailroom| {
            let unread = mailroom.inbox(FIRST).unread();
            let there = unread.filter(|sent| sent.text.ends_with(" the take"));
            there.map(|sent| sent.text.clone()).collect()
        }))
    }

    /// The chat of `next` goes on with its row, which it took.
    fn goes_on(&mut self, next: Next, minutes: i64) -> Outcome {
        self.duty.chats.row = Some(next);
        let tells = self.pass(minutes)?;
        self.duty.chats.row = None;
        assert_eq!(tells.len(), 1, "{tells:?}");
        assert_eq!(self.pass(minutes + 1)?, []);
        Ok(())
    }

    /// One pass of the exchange, `minutes` after the seats' own time.
    fn pass(&mut self, minutes: i64) -> Outcome<Vec<Tell>> {
        let now: jiff::Timestamp = NOW.parse()?;
        let now = now + jiff::SignedDuration::from_mins(minutes);
        Ok(self.duty.pass(&mut self.told, now)?)
    }
}

/// The author of a request reviews it while no peer is free, and a peer goes on with that review. Breaks: offer the author no
/// seat before a conversation was begun for it; print the review into the conversation of the work; have the author review
/// where the work is known; count the take that reads the change as an ask for more time; or begin the peer's look anew where
/// the review has a conversation.
#[test]
fn a_taken_review_goes_on_in_its_own_conversation() -> Outcome {
    let mut case = Case::open()?;
    let review = Action::review("developer", pull(URL).into());
    case.seats.is(AUTHOR, "developer", Presence::Idle);
    case.seats.is(FIRST, "developer", Presence::Working);
    assert!(case.seats.called().contains(&AUTHOR.to_owned()));
    let took = case.takes(AUTHOR)?;
    assert!(took.moves);
    assert_eq!(took.action, Some(review.clone()));
    let again = case.takes(AUTHOR)?;
    assert!(again.moves, "it is not there yet");

    let tells = case.pass(1)?;
    let [tell] = &tells[..] else {
        return Err(format!("{tells:?}").into());
    };
    assert_eq!(tell.address, AUTHOR);
    let take = format!("`co pr take {URL}` prints");
    assert!(tell.text.contains(&take), "{}", tell.text);
    assert_eq!(
        fs::read_to_string(case.stored(&WORK.parse()?)?)?,
        TALKS[0].2
    );
    let begun = case.talk(AUTHOR)?;
    assert!(begun.contains(TALKS[0].1) && !begun.contains(TALKS[0].2));
    assert_eq!(case.roster()?.begun_for(AUTHOR), Some(&review));
    assert_eq!(case.pass(2)?, [], "it is there");

    let reads = case.takes(AUTHOR)?;
    assert!(!reads.moves);
    assert_eq!((&reads.said, reads.reads), (&took.said, Scope::Whole));
    let longer = case.takes(AUTHOR)?;
    assert!(longer.said.ends_with(" stays yours."), "{}", longer.said);
    assert!(case.takes(AUTHOR).is_err(), "it is asked once");

    // The author goes back to the work, and a peer goes on with the review.
    let back = Next {
        session: AUTHOR.to_owned(),
        action: Some(WORK.parse()?),
        apart: false,
        read: Vec::new(),
    };
    case.seats.leave(AUTHOR, URL)?;
    case.goes_on(back, 3)?;
    assert_eq!(case.talk(AUTHOR)?, TALKS[0].2);
    assert_eq!(fs::read_to_string(case.stored(&review)?)?, begun);
    case.seats.is(FIRST, "developer", Presence::Idle);
    case.seats.called();
    assert!(case.takes(FIRST)?.moves);
    assert_eq!(case.pass(5)?.len(), 1);
    assert_eq!(case.talk(FIRST)?, begun);
    assert!(!case.stored(&review)?.exists());
    assert!(!case.takes(FIRST)?.moves);
    Ok(())
}

/// The reader of a review gives it back and has nothing else to do, and a peer who asks in the same turn goes on in its conversation.
/// Breaks: give the seat away while the chat runs the review, and the peer reads all of it anew; call the role before it can take
/// the seat; leave the conversation in a chat that goes on with nothing; or start that chat for it.
#[test]
fn a_review_given_back_opens_once_its_conversation_is_stored() -> Outcome {
    let (mut case, read) = Case::read_by_the_author()?;
    let review = Action::review("developer", pull(URL).into());
    case.seats.is(FIRST, "developer", Presence::Idle);
    let said = case.seats.leave(AUTHOR, URL)?;
    assert!(said.contains("once your turn is over"), "{said}");
    let early = case.takes(FIRST).expect_err("the chat runs it still");
    assert!(early.contains("has left the chat"), "{early}");
    assert_eq!(case.seats.called(), [""; 0]);
    assert!(case.takes(FIRST).is_err(), "nor after a pass");

    assert_eq!(case.pass(3)?, [], "nothing starts the chat");
    assert_eq!(fs::read_to_string(case.stored(&review)?)?, read);
    assert!(!case.talk(AUTHOR)?.contains("what was read"));
    assert_eq!(case.pass(4)?, []);
    assert_eq!(case.seats.called(), [FIRST]);
    assert!(case.takes(FIRST)?.moves);
    assert_eq!(case.pass(5)?.len(), 1);
    assert_eq!(case.talk(FIRST)?, read);
    Ok(())
}

/// Breaks: let a seat wait for good for a chat that never leaves its review; or forget at a start of the daemon that it waits.
#[test]
fn a_review_given_back_opens_after_the_time_of_a_seat_at_the_latest() -> Outcome {
    let (mut case, _) = Case::read_by_the_author()?;
    case.seats.called();
    case.seats.is(FIRST, "developer", Presence::Idle);
    case.seats.leave(AUTHOR, URL)?;
    assert_eq!(case.seats.called(), [""; 0]);
    case.seats.duty.board = CallBoard::of(Waits::default().into());
    let now: jiff::Timestamp = NOW.parse()?;
    for (minutes, opens) in [(14, false), (16, true)] {
        let now = now + jiff::SignedDuration::from_mins(minutes);
        case.seats.desk.at(&now.to_string());
        let called = case.seats.called().contains(&FIRST.to_owned());
        assert_eq!(called, opens, "{minutes} minutes");
        assert_eq!(case.takes(FIRST).is_ok(), opens, "{minutes} minutes");
    }
    Ok(())
}

/// The daemon takes the review for the chat that came to it, and lays it there or fails to. Breaks: count a take that laid nothing
/// as the arrival, which costs the reader the time that it may ask for; or give that twice once the review stands there.
#[test]
fn a_take_that_laid_nothing_costs_its_reader_no_time() -> Outcome {
    for laid in [false, true] {
        let mut case = Case::open()?;
        case.seats.is(AUTHOR, "developer", Presence::Idle);
        case.seats.is(FIRST, "developer", Presence::Working);
        case.seats.called();
        let said = case.takes(AUTHOR)?.said;
        assert_eq!(case.pass(1)?.len(), 1);
        assert_eq!(case.takes(AUTHOR)?.said, said);
        let seats = case.seats.takes();
        let came = seats.takes_back_arrival(AUTHOR).ok_or("it came")?;
        if laid {
            seats.arrives(AUTHOR.to_owned(), came);
        }
        assert_eq!(case.takes(AUTHOR)?.said == said, !laid);
        assert_eq!(case.takes(AUTHOR).is_err(), laid, "it is asked once");
    }
    Ok(())
}

/// Breaks: let the author review in a conversation that knows more than the review; or lose that one.
#[test]
fn an_author_goes_on_in_no_review_that_knows_other_things() -> Outcome {
    let mut case = Case::open()?;
    let review = Action::review("developer", pull(URL).into());
    let holds = Holds {
        at: "2026-12-17T09:40:00+00:00".parse()?,
        session: FIRST.to_owned(),
        conversation: TALKS[1].1.to_owned(),
        actions: vec![review.clone(), "developer/review/acme/roof#9".parse()?],
        begun: false,
        given: Vec::new(),
    };
    case.seats.desk.roster(Change::Holds(holds), "holds");
    let other = Next {
        session: FIRST.to_owned(),
        action: Some(OTHER.parse()?),
        apart: false,
        read: Vec::new(),
    };
    case.goes_on(other, 1)?;
    let stored = case.stored(&review)?;
    assert_eq!(fs::read_to_string(&stored)?, TALKS[1].2);

    case.seats.is(AUTHOR, "developer", Presence::Idle);
    case.seats.is(FIRST, "developer", Presence::Working);
    case.seats.called();
    assert!(case.takes(AUTHOR)?.moves);
    assert_eq!(case.pass(3)?.len(), 1);
    assert!(!case.talk(AUTHOR)?.contains(TALKS[1].2));
    assert_eq!(case.roster()?.begun_for(AUTHOR), Some(&review));
    let beside = fs::read_dir(stored.parent().ok_or("a folder")?)?;
    let mut beside = beside.collect::<Result<Vec<_>, _>>()?.into_iter();
    let is_kept =
        |path: PathBuf| fs::read_to_string(path).is_ok_and(|talk| talk == TALKS[1].2);
    assert!(beside.any(|file| is_kept(file.path())));
    Ok(())
}

/// A peer whose conversation was given nothing yet reads there, unless one that knows the review is stored; the author never
/// does. Breaks: exchange an empty conversation for another empty one; begin the review anew beside the stored one; or have the
/// author read where only its own word says that nothing is known.
#[test]
fn a_review_begins_in_a_conversation_that_knows_nothing_yet() -> Outcome {
    let review = Action::review("developer", pull(URL).into());
    for (key, stored, moves) in [
        (FIRST, false, false),
        (FIRST, true, true),
        (AUTHOR, false, true),
    ] {
        let mut case = Case::open()?;
        let nothing = Holds {
            at: "2026-12-17T09:40:00+00:00".parse()?,
            session: key.to_owned(),
            conversation: TALKS
                .iter()
                .find(|one| one.0 == key)
                .ok_or("a chat")?
                .1
                .into(),
            actions: Vec::new(),
            begun: false,
            given: Vec::new(),
        };
        case.seats.desk.roster(Change::Holds(nothing), "holds");
        if stored {
            // Nobody on the staff runs it.
            let left = Holds {
                at: "2026-12-17T09:40:00+00:00".parse()?,
                session: "local_gone".to_owned(),
                conversation: "7d0c1f9e-5b2a-4c3d-8e4f-0000000000fe".to_owned(),
                actions: vec![review.clone()],
                begun: true,
                given: Vec::new(),
            };
            case.seats.desk.roster(Change::Holds(left), "holds");
        }
        for one in [AUTHOR, FIRST] {
            let does = match one == key {
                true => Presence::Idle,
                false => Presence::Working,
            };
            case.seats.is(one, "developer", does);
        }
        case.seats.called();
        assert_eq!(case.takes(key)?.moves, moves, "{key}, stored: {stored}");
        let ways = case.duty.chats.next(&BTreeMap::new(), &|_| true)?.len();
        assert_eq!(ways, usize::from(moves), "{key}, stored: {stored}");
    }
    Ok(())
}

/// Break: end the turn of a member whose chats are not exchanged, and it waits for a message that never comes.
#[test]
fn without_the_exchange_a_review_is_read_where_it_is_taken() -> Outcome {
    let mut case = Case::open()?;
    fs::remove_file(case.build.path().join("exchange.toml"))?;
    case.seats.is(AUTHOR, "developer", Presence::Idle);
    case.seats.is(FIRST, "developer", Presence::Working);
    assert!(!case.seats.called().contains(&AUTHOR.to_owned()));
    case.seats.is(FIRST, "developer", Presence::Idle);
    case.seats.called();
    assert!(!case.takes(FIRST)?.moves);
    assert_eq!(case.pass(1)?, []);
    Ok(())
}

/// Break: know the way to a review in memory alone, and a daemon that starts anew before the turn is over leaves the reader
/// waiting for a message that never comes.
#[test]
fn a_daemon_that_starts_anew_knows_who_goes_on_with_a_review() -> Outcome {
    let mut case = Case::open()?;
    case.seats.is(FIRST, "developer", Presence::Idle);
    case.seats.called();
    assert!(case.takes(FIRST)?.moves);
    let board = CallBoard::of(Waits::default().into());
    case.seats.duty.board = board.clone();
    case.duty.chats.board = board;
    case.seats.called();
    assert_eq!(case.pass(1)?.len(), 1, "nobody starts the chat");
    Ok(())
}

/// The staff log names another conversation than the one that asks. Break: end the turn there, though the exchange moves no
/// chat whose process runs another conversation than the log says.
#[test]
fn a_take_from_a_conversation_that_the_log_does_not_name_ends_no_turn() -> Outcome {
    let mut case = Case::open()?;
    case.seats.is(FIRST, "developer", Presence::Idle);
    case.seats.called();
    let other = "7d0c1f9e-5b2a-4c3d-8e4f-0000000000ff";
    let took = case.seats.taken_from(FIRST, other, Some(URL))?;
    assert!(
        !took.moves,
        "its turn ends, and no exchange starts it again"
    );
    Ok(())
}

/// Breaks: print a review into the conversation of a row that its reader went back to meanwhile, while its own lies in the
/// store; or know that it was taken again in memory alone.
#[test]
fn a_review_taken_again_from_the_row_comes_back_to_its_own_conversation() -> Outcome {
    for (key, other) in [(AUTHOR, FIRST), (FIRST, AUTHOR)] {
        let mut case = Case::open()?;
        case.seats.is(key, "developer", Presence::Idle);
        case.seats.is(other, "developer", Presence::Working);
        case.seats.called();
        assert!(case.takes(key)?.moves);
        assert_eq!(case.pass(1)?.len(), 1);
        assert_eq!(case.pass(2)?, []);
        assert!(!case.takes(key)?.moves);
        let review = case.talk(key)?;
        let row = match key {
            AUTHOR => WORK,
            _ => OTHER,
        };
        let back = Next {
            session: key.to_owned(),
            action: Some(row.parse()?),
            apart: false,
            read: Vec::new(),
        };
        case.goes_on(back, 3)?;
        assert_ne!(case.talk(key)?, review);
        let now: jiff::Timestamp = NOW.parse()?;
        let now = now + jiff::SignedDuration::from_mins(5);
        case.seats.desk.at(&now.to_string());
        let again = case.takes(key)?;
        assert!(again.moves, "{key} reads it over the memory of the row");

        case.seats.called();
        let board = CallBoard::of(Waits::default().into());
        case.seats.duty.board = board.clone();
        case.duty.chats.board = board;
        case.seats.called();
        assert_eq!(case.pass(6)?.len(), 1, "{key} waits for a start");
        assert_eq!(case.talk(key)?, review);
        assert_eq!(case.pass(7)?, []);
        assert!(!case.takes(key)?.moves, "{key} is there");
    }
    Ok(())
}

/// The daemon takes the review for a chat right after it wrote down that the chat came to it, while others read the staff.
/// Breaks: go by the staff as it was before the chat came, at a first look or at one that comes back to its stored
/// conversation; or say of a chat that is at its row that it is at the review.
#[test]
fn a_chat_that_just_came_to_a_review_is_there_while_others_read_the_staff() -> Outcome {
    let mut case = Case::open()?;
    case.seats.is(FIRST, "developer", Presence::Idle);
    case.seats.called();
    let took = case.takes(FIRST)?;
    assert!(took.moves);
    assert_eq!(case.pass(1)?.len(), 1);
    let there = case.takes_while_read(FIRST)?;
    assert!(!there.moves, "a first look");
    assert_eq!(there.said, took.said, "it is no ask for more time");

    let back = Next {
        session: FIRST.to_owned(),
        action: Some(OTHER.parse()?),
        apart: false,
        read: Vec::new(),
    };
    case.goes_on(back, 3)?;
    let now: jiff::Timestamp = NOW.parse()?;
    let now = now + jiff::SignedDuration::from_mins(5);
    case.seats.desk.at(&now.to_string());
    assert!(case.takes_while_read(FIRST)?.moves, "it is at its row");
    assert_eq!(case.pass(6)?.len(), 1);
    assert!(!case.takes_while_read(FIRST)?.moves, "a later look");
    Ok(())
}

/// Break: go by the staff as it was before a chat came to a review, in what the seats say or in who runs the review, and the review
/// is laid there without the asks that wait at it.
#[test]
fn what_waits_at_a_review_is_known_there_while_others_read_the_staff() -> Outcome {
    let review = Action::review("developer", pull(URL).into());
    for by_seats in [true, false] {
        let mut case = Case::open()?;
        case.seats.is(FIRST, "developer", Presence::Idle);
        case.seats.called();
        case.seats
            .sends(&review.to_string(), "before the take", asks())?;
        assert!(case.takes(FIRST)?.moves);
        assert_eq!(case.pass(1)?.len(), 1);
        let is_there = Sits {
            action: review.clone(),
            session: Some(FIRST.to_owned()),
            ahead: false,
        };
        let seats = case.seats.takes();
        // Each alone: whichever reads the staff first has it read anew for the other.
        let sits = match by_seats {
            true => case.while_read(move || seats.sits())?.ok_or("seats")?,
            false => vec![is_there],
        };
        let staff = Arc::clone(&case.seats.duty.staff);
        let set = case.seats.desk.duties.sends.settings.now();
        let runners = match by_seats {
            true => staff.runs(Some(&sits), &set)?,
            false => case.while_read(move || staff.runs(Some(&sits), &set))??,
        };
        let reads = case.reads_by(runners)?;
        assert_eq!(reads, ["before the take"], "by the seats: {by_seats}");
    }
    Ok(())
}

/// Break: give a review to a chat whose next row waits for its conversation, and the exchange for the row goes over the review.
#[test]
fn no_review_is_taken_while_a_row_waits_for_its_conversation() -> Outcome {
    let mut case = Case::open()?;
    case.seats.is(FIRST, "developer", Presence::Idle);
    case.seats.called();
    case.seats.ahead.waits(Some("T-0009/Wall".parse()?));
    let refused = case.takes(FIRST).expect_err("the row goes first");
    assert!(
        refused.contains("T-0009 Wall") && refused.contains("End your turn"),
        "{refused}"
    );
    case.seats.ahead.waits(None);
    assert!(case.takes(FIRST)?.moves);
    Ok(())
}

/// Breaks: have the conversation that a reader leaves read what waits at its review; nobody, once the chat is there; or, while
/// it is on its way, refuse a member's message to the review, or send what the watcher says of the request to the reader itself.
#[test]
fn what_waits_at_a_review_is_read_in_the_conversation_of_that_review() -> Outcome {
    let mut case = Case::open()?;
    let review = Action::review("developer", pull(URL).into());
    case.seats.is(FIRST, "developer", Presence::Idle);
    case.seats.called();
    assert_eq!(case.reads_at_review()?, [""; 0]);
    let there = review.to_string();
    case.seats.sends(&there, "before the take", asks())?;
    assert_eq!(case.reads_at_review()?, [""; 0]);
    assert!(case.takes(FIRST)?.moves);
    assert_eq!(case.reads_at_review()?, [""; 0], "it is not there yet");
    case.seats.sends(&there, "after the take", asks())?;
    let watcher = &case.seats.desk.duties.sends;
    let told = format!("{URL} got a commit after the take");
    watcher.send(FIRST, &told, true, Wake::Now)?;
    assert_eq!(case.reads_at_review()?, [""; 0]);
    assert_eq!(case.pass(1)?.len(), 1);
    assert_eq!(
        case.reads_at_review()?,
        ["before the take", "after the take", &told]
    );
    Ok(())
}
