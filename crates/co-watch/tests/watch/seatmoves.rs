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
    Decision,
    Home,
    Limit,
    Never,
    Presence,
    Refusal,
    Scope,
    StaffLimits,
    Subject,
    TakeSaid,
    Taken as RowTaken,
    Verdict,
    daemon::StoreId,
};
use co_fixtures::{
    clock::Hands,
    tasks::{
        URL,
        commit_id,
        pull,
        verdict_of,
    },
};
use co_ledger::times::Waits;
use co_messages::{
    envelope::Received,
    members::KeptStaff,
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
    assignments::{
        Goes,
        Room,
    },
    roster::{
        Assigned,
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
        Idle,
        KnowsIdle,
        Taken,
    },
    conversations::{
        Conversations,
        exchange::{
            Came,
            Chats,
            Exchange,
            Kept,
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
    prs::Hears as _,
};
use tempfile::TempDir;

use crate::calls::{
    AUTHOR,
    FIRST,
    Idling,
    NEXT,
    NOW,
    READY,
    Seats,
    Sizes,
    TASK,
    Told as OnGitHub,
    asking,
    asks,
    moved_at,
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
    staff: Arc<KeptStaff>,
    settings: Arc<SettingsSet>,
    /// Who took a row.
    row: Option<Next>,
}

impl Chats for AtRest {
    fn next(
        &self,
        _: &BTreeMap<String, Action>,
        _: &dyn Fn(&str) -> bool,
    ) -> Result<Vec<Next>, Refusal> {
        let have = self.staff.assignments(&self.settings)?;
        let next = [AUTHOR, FIRST].into_iter().filter_map(|session| {
            let ahead = have.next(session)?;
            Some(Next {
                session: session.to_owned(),
                action: ahead.kept_by.clone(),
                room: match ahead.goes {
                    Some(Goes::Itself { room }) => room,
                    Some(Goes::Along) | None => Room::Any,
                },
                read: Vec::new(),
            })
        });
        Ok(next.chain(self.row.clone()).collect())
    }

    fn awaits(&self, _: &str) -> Result<(), Refusal> {
        Ok(())
    }

    fn keeps(&self, _: &str) -> Result<Option<Kept>, Refusal> {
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
    /// The peer has nothing in hand, and the author is at work.
    fn with_idle_peer(peer: Presence) -> Outcome<Case> {
        let mut case = Case::open()?;
        case.seats.duty.idle = Arc::new(Idling(BTreeSet::from([FIRST.to_owned()])));
        case.seats.is(AUTHOR, "developer", Presence::Working);
        case.seats.is(FIRST, "developer", peer);
        Ok(case)
    }

    fn open() -> Outcome<Case> {
        let mut seats = Seats::of(READY);
        let (home, build) = (TempDir::new()?, TempDir::new()?);
        let set = "for = [\"developer\"]\nbegins = \"begins.jsonl\"\n";
        fs::write(build.path().join("exchange.toml"), set)?;
        fs::write(build.path().join("begins.jsonl"), BEGINS)?;
        let before = seats.duty.settings.now();
        let config = before.config.clone();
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
                staff: Arc::clone(&seats.duty.staff),
                settings: seats.duty.settings.now(),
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
        let free = self.seats.takes().open();
        let set = self.seats.duty.settings.now();
        self.reads_by(self.seats.duty.staff.runs(free.as_deref(), &set)?)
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

/// Break: give the author of a design its review in a conversation of its own, as of any other request.
#[test]
fn an_author_gets_no_seat_on_their_own_design() -> Outcome {
    let mut case = Case::open()?;
    case.seats.is(AUTHOR, "developer", Presence::Idle);
    case.seats.is(FIRST, "developer", Presence::Working);
    case.seats.calls_designer("developer");
    assert!(!case.seats.called().contains(&AUTHOR.to_owned()));
    let refused = case.takes(AUTHOR).err().ok_or("no seat")?;
    assert!(refused.contains(URL), "{refused}");
    Ok(())
}

/// The author of a request reviews it, and a peer goes on with that review. Breaks: offer the author no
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
    let once = case.takes(AUTHOR)?.said;
    assert!(once.contains("you asked for more once"), "{once}");

    // The author goes back to the work, and a peer goes on with the review.
    let back = Next {
        session: AUTHOR.to_owned(),
        action: WORK.parse()?,
        room: Room::Any,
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

/// The author at rest beside a peer at rest. Breaks: call the author only once no peer is free; or put either of them first, and
/// the length of their conversations no longer says who hears of it first.
#[test]
fn an_author_is_called_beside_a_free_peer() -> Outcome {
    for (sizes, first) in [
        ([(AUTHOR, 1), (FIRST, 2)], AUTHOR),
        ([(AUTHOR, 2), (FIRST, 1)], FIRST),
    ] {
        let mut case = Case::open()?;
        case.seats.duty.sizes = Arc::new(Sizes::of(&sizes));
        case.seats.is(AUTHOR, "developer", Presence::Idle);
        let called = case.seats.called();
        let mut developers = called
            .iter()
            .filter(|to| [AUTHOR, FIRST].contains(&to.as_str()));
        assert_eq!(
            developers.next().map(String::as_str),
            Some(first),
            "{called:?}"
        );
        assert!(case.takes(AUTHOR)?.moves);
    }
    Ok(())
}

/// Breaks: ask an author whose limits allow no review; or let them take the seat.
#[test]
fn an_author_who_takes_no_reviews_is_not_called() -> Outcome {
    let mut case = Case::open()?;
    let before = case.seats.duty.settings.now();
    let limits = StaffLimits {
        limits: vec![Limit {
            member: "dry-developer".parse()?,
            never: Never::Reviews,
            reason: "a test".to_owned(),
        }],
        ..StaffLimits::default()
    };
    let set = SettingsSet {
        build: before.build.clone(),
        config: before.config.clone(),
        limits,
    };
    case.seats.duty.settings = set.into();
    case.seats.duty.sends.settings = case.seats.duty.settings.clone();
    case.seats.is(AUTHOR, "developer", Presence::Idle);
    case.seats.is(FIRST, "developer", Presence::Working);
    assert!(!case.seats.called().contains(&AUTHOR.to_owned()));
    assert!(case.takes(AUTHOR).is_err());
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
        let once = case.takes(AUTHOR)?.said;
        assert_eq!(once.contains("you asked for more once"), laid, "{once}");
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
        action: OTHER.parse()?,
        room: Room::Any,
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

/// Break: leave a reader in a conversation that knows nothing yet, where it has to type the take itself.
#[test]
fn a_review_is_laid_also_for_a_chat_that_knows_nothing_yet() -> Outcome {
    let review = Action::review("developer", pull(URL).into());
    for (key, stored) in [(FIRST, false), (FIRST, true), (AUTHOR, false)] {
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
        assert!(case.takes(key)?.moves, "{key}, stored: {stored}");
        let ways = case.duty.chats.next(&BTreeMap::new(), &|_| true)?.len();
        assert_eq!(ways, 1, "{key}, stored: {stored}");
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
    case.seats.duty.board = board;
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
            action: row.parse()?,
            room: Room::Any,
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
        case.seats.duty.board = board;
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
        action: OTHER.parse()?,
        room: Room::Any,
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

/// Break: go by the staff as it was before a chat came to a review, and the review is laid there without the asks that wait at
/// it.
#[test]
fn what_waits_at_a_review_is_known_there_while_others_read_the_staff() -> Outcome {
    let review = Action::review("developer", pull(URL).into());
    let mut case = Case::open()?;
    case.seats.is(FIRST, "developer", Presence::Idle);
    case.seats.called();
    case.seats
        .sends(&review.to_string(), "before the take", asks())?;
    assert!(case.takes(FIRST)?.moves);
    assert_eq!(case.pass(1)?.len(), 1);
    let staff = Arc::clone(&case.seats.duty.staff);
    let set = case.seats.duty.settings.now();
    let runners = case.while_read(move || staff.runs(Some(&[]), &set))??;
    assert_eq!(case.reads_by(runners)?, ["before the take"]);
    Ok(())
}

/// Breaks: give a review to a chat whose next row waits for its conversation, and the exchange for the row goes over the review;
/// or go to a review that the duty gives in the same turn, and nothing ever brings the chat to its row.
#[test]
fn a_row_that_waits_for_its_conversation_goes_before_a_review() -> Outcome {
    let mut case = Case::open()?;
    case.seats.is(FIRST, "developer", Presence::Idle);
    case.seats.called();
    let name = FIRST.replace("local_", "dry-");
    let taken = RowTaken {
        role: "developer".to_owned(),
        member: FIRST.to_owned(),
        name: name.clone(),
        row: "Wall".to_owned(),
        repos: Vec::new(),
        word: None,
        leaves: Some(TALKS[1].1.to_owned()),
        said: TakeSaid::default(),
    };
    let plan = |owner: &str| {
        let plan = format!(
            "| row | owner | state |\n|---|---|---|\n| Wall | {owner} | open |\n"
        );
        let path = case.seats.desk.tasks.root().join(TASK).join("plan.md");
        fs::write(path, plan)
    };
    plan(&format!("{name} (took; was free (developer))"))?;
    case.seats.write(FIRST, taken);
    let refused = case.takes(FIRST).expect_err("the row goes first");
    assert!(
        refused.contains("T-0001 Wall") && refused.contains("End your turn"),
        "{refused}"
    );
    let given = Assigned {
        at: "2026-12-17T10:06:00+00:00".parse()?,
        action: Action::review("developer", pull(URL).into()),
        session: FIRST.to_owned(),
        group: vec!["developer".to_owned()],
    };
    case.seats.desk.roster(given.clone().into(), "seats");
    let next = || case.duty.chats.next(&BTreeMap::new(), &|_| true);
    let to = |next: Vec<Next>| next.into_iter().map(|one| one.action.to_string());
    let row = ["developer/work/T-0001/Wall"];
    assert!(to(next()?).eq(row), "the row goes first");
    // The row is let go.
    plan("free (developer)")?;
    assert!(to(next()?).eq([given.action.to_string()]));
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

/// Breaks: only offer a review to who has nothing in hand; ring them before it lies in their chat, and a turn begins that keeps
/// the chat as it is; or give it again to who gave it back.
#[test]
fn a_free_member_gets_a_review_without_a_command() -> Outcome {
    let mut case = Case::with_idle_peer(Presence::Idle)?;
    let talk = case.talk(FIRST)?;
    let called = case.seats.called();
    assert!(!called.contains(&FIRST.to_owned()), "{called:?}");
    assert_eq!(case.seats.reader().as_deref(), Some(FIRST));
    assert_eq!((case.seats.open(FIRST), case.seats.unread(FIRST)), (1, 0));
    let tells = case.pass(1)?;
    let told: Vec<&str> = tells.iter().map(|tell| tell.address.as_str()).collect();
    assert_eq!(told, [FIRST]);
    assert_ne!(case.talk(FIRST)?, talk);
    assert_eq!(case.pass(2)?, [], "it is there");
    assert!(!case.takes(FIRST)?.moves);

    case.seats.leave(FIRST, URL)?;
    case.seats.called();
    assert_eq!(case.seats.reader(), None, "it gave it back");
    case.seats.hears(FIRST);
    assert_eq!(case.seats.reader(), None, "its turn ends");
    Ok(())
}

/// A look at who has nothing in hand that takes five minutes.
struct SlowLook(Hands);

impl KnowsIdle for SlowLook {
    fn idle(&self, roster: &Roster) -> Result<Idle, Refusal> {
        self.0.pass(jiff::SignedDuration::from_mins(5));
        Idling(BTreeSet::from([FIRST.to_owned()])).idle(roster)
    }

    fn ends(&self, _: &Roster, _: &str) -> Result<bool, Refusal> {
        Ok(true)
    }
}

/// Break: give the seat the time at which its pass began, and a chat whose conversation began since then counts as one that came
/// to the review: it never goes there, and nobody tells it.
#[test]
fn a_chat_that_begins_during_a_pass_still_goes_to_its_review() -> Outcome {
    let mut case = Case::with_idle_peer(Presence::Idle)?;
    case.seats.duty.idle = Arc::new(SlowLook(case.seats.desk.now.clone()));
    let began = Began {
        at: "2026-12-17T10:07:00+00:00".parse()?,
        session: FIRST.to_owned(),
        conversation: TALKS[1].1.to_owned(),
        empty: true,
    };
    case.seats.desk.roster(Change::Began(began), "began");
    case.seats.called();
    assert_eq!(case.seats.reader().as_deref(), Some(FIRST));
    let tells = case.pass(6)?;
    let told: Vec<&str> = tells.iter().map(|tell| tell.address.as_str()).collect();
    assert_eq!(told, [FIRST]);
    Ok(())
}

/// Break: take the first take at a review that was laid in the second of its seat for an ask for more time, and the reader's own
/// ask gets none.
#[test]
fn a_review_laid_in_the_second_of_its_seat_costs_its_reader_no_time() -> Outcome {
    let mut case = Case::with_idle_peer(Presence::Idle)?;
    case.seats.called();
    assert_eq!(case.pass(0)?.len(), 1);
    let stays = |said: &str| said.ends_with("stays yours.");
    assert!(!stays(&case.takes(FIRST)?.said), "it reads the review");
    assert!(stays(&case.takes(FIRST)?.said), "it asks for longer");
    let once = case.takes(FIRST)?.said;
    assert!(once.contains("you asked for more once"), "{once}");
    Ok(())
}

/// Break: open a review again as the turn ends for who let its time pass, and it waits for them once more.
#[test]
fn who_let_the_time_of_a_review_pass_gets_it_no_more_as_a_turn_ends() -> Outcome {
    let mut case = Case::with_idle_peer(Presence::Idle)?;
    case.seats.called();
    assert_eq!(case.seats.reader().as_deref(), Some(FIRST));
    case.seats.desk.at("2026-12-17T10:20:00Z");
    case.seats.called();
    assert_eq!(case.seats.reader(), None);
    case.seats.hears(FIRST);
    assert_eq!(case.seats.reader(), None);
    Ok(())
}

/// Breaks: tell the last reader nothing of a review while something keeps its chat; or, where its chat goes to another review first,
/// never bring it to this one.
#[test]
fn a_last_reader_hears_of_each_review_that_is_not_opened_for_it() -> Outcome {
    let other = URL.replace("/pull/9", "/pull/10");
    for (is_idle, rings) in [(true, 1), (false, 2)] {
        let mut case = Case::with_idle_peer(Presence::Idle)?;
        if !is_idle {
            case.seats.duty.idle = Arc::new(Idling::default());
        }
        case.seats.requests_like(&READY, AUTHOR, 10..=10);
        for url in [URL, &other] {
            let approve = Verdict {
                subject: Subject::PullRequest(pull(url)).into(),
                name: "dry-peer".to_owned(),
                ..verdict_of("developer", Decision::Approve)
            };
            case.seats.write(FIRST, approve);
        }
        case.seats.called();
        assert_eq!(case.seats.open(FIRST), 0);

        let pushed = OnGitHub { sha: NEXT, ..READY };
        case.seats.requests_like(&pushed, AUTHOR, 10..=10);
        for url in [URL, &other] {
            case.seats.duty.news.hear(&moved_at(url));
        }
        let called = case.seats.called();
        let heard = called.iter().filter(|to| *to == FIRST).count();
        assert_eq!((heard, case.seats.open(FIRST)), (rings, 2), "{called:?}");

        let mut read = BTreeSet::new();
        for minutes in [1, 3] {
            assert_eq!(case.pass(minutes)?.len(), 1, "{read:?}");
            assert_eq!(case.pass(minutes + 1)?, [], "{read:?}");
            let roster = case.roster()?;
            let [action] = roster.came_for(FIRST)[..] else {
                return Err("one review".into());
            };
            let (change, _) = action.reviewed().ok_or("a review")?;
            let pr = change.pull_request().ok_or("a request")?;
            let now = NOW.parse::<jiff::Timestamp>()?;
            let now = now + jiff::SignedDuration::from_mins(minutes + 1);
            case.seats.desk.tasks.clock().set(now);
            let approve = Verdict {
                subject: Subject::PullRequest(pr.clone()).into(),
                sha: Some(commit_id(NEXT)),
                name: "dry-peer".to_owned(),
                ..verdict_of("developer", Decision::Approve)
            };
            read.insert(pr.to_string());
            case.seats.write(FIRST, approve);
        }
        assert_eq!(read, BTreeSet::from([URL.to_owned(), other.clone()]));
    }
    Ok(())
}

/// Break: have who heard of an open review at work type the take once it is free.
#[test]
fn who_heard_of_a_review_at_work_gets_it_once_free() -> Outcome {
    let mut case = Case::with_idle_peer(Presence::Working)?;
    case.seats.called();
    assert_eq!(case.seats.reader(), None);
    case.seats.is(FIRST, "developer", Presence::Idle);
    case.seats.called();
    assert_eq!(case.seats.reader().as_deref(), Some(FIRST));
    Ok(())
}

/// Breaks: keep a turn going for a review that its member would have to take; or give one to who has work in hand.
#[test]
fn a_member_whose_turn_ends_gets_the_open_review() -> Outcome {
    for is_idle in [true, false] {
        let mut case = Case::with_idle_peer(Presence::Working)?;
        case.seats.called();
        if !is_idle {
            case.seats.duty.idle = Arc::new(Idling::default());
        }
        // Whoever was told before has had the time to take it.
        case.seats.desk.at("2026-12-17T10:20:00Z");
        let heard = case.seats.hears(FIRST);
        assert_eq!(heard.is_none(), is_idle, "{heard:?}");
        let reader = case.seats.reader();
        assert_eq!(reader.as_deref() == Some(FIRST), is_idle, "{reader:?}");
        assert_eq!(case.pass(1)?.len(), usize::from(is_idle));
    }
    Ok(())
}
