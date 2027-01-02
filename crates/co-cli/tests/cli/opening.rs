//! What the daemon opens for the chat of a reader, whose requests its own count as meanwhile, and the rules that it lays into
//! a chat before what opens the chat's action.

use std::{
    collections::BTreeSet,
    error::Error,
    fs,
    process,
    slice,
    sync::{
        Arc,
        Mutex,
        atomic::{
            AtomicUsize,
            Ordering,
        },
        mpsc,
    },
    thread,
    time::Duration,
};

use co_cli::cmd::{
    daemon::{
        opening::{
            OwnSeat,
            Reader,
            TakesReviews,
            WithOwnSeat,
            WithRules,
            WithSize,
        },
        relaying::{
            LaysAgain,
            Relaying,
        },
    },
    hook::long::Whole,
};
use co_core::{
    At,
    Body,
    Build,
    ChangeName,
    Config,
    Decision,
    Env,
    Home,
    HookRoom,
    PrRow,
    Refusal,
    ReposAdded,
    Scope,
    TakeSaid,
    Taken,
    daemon::{
        Caller,
        Handler as _,
        Reply,
        Request,
        Route as _,
    },
};
use co_fixtures::tasks::{
    REPO,
    URL,
    linked,
    pull,
    session,
    takes,
    verdict_of,
};
use co_ledger::decisions::{
    Draft,
    Ends,
    Ledger,
    Level,
    Reach,
};
use co_messages::{
    answer::{
        Answer as _,
        Identify,
    },
    envelope::Asking,
    messages::{
        left_open::Owed,
        record::{
            Record,
            Sent,
        },
    },
    msg::runs::{
        OwedAtRoute,
        Runs,
    },
};
use co_review::{
    fresh::{
        Relaid,
        RelaidRoute,
    },
    kept::mark,
    state::{
        Remembered,
        StateRoute,
    },
};
use co_session::shown::ShownCall;
use co_store::{
    action::{
        Action,
        NamedAction,
    },
    roster::{
        Began,
        Change,
        Holds,
        Roster,
    },
    settings::Settings,
};
use co_sys::Process;
use co_watch::{
    calls::Taken as TakenSeat,
    conversations::exchange::{
        Came,
        Crowded,
        LaidCalls,
        Opened,
        Opens,
    },
};
use serde::de::IgnoredAny;
use serde_json::value::to_raw_value;

use crate::{
    exchanged::{
        BEGAN,
        Case,
        DEV,
        Outcome,
        RUNS,
        Runs as Seated,
    },
    hearing::Company,
    pr::copies_of,
    stand_in::{
        Answer,
        StandIn,
    },
};

/// The author of the change that is reviewed.
const PEER: &str = "local_peer";
/// When the seat of its review was taken.
const TOOK: &str = "2026-01-01T08:00:00+00:00";

/// Knows nobody.
struct Nobody;

impl Identify for Nobody {
    fn asking(&self, _: &Caller) -> Result<Asking, Refusal> {
        Err(Refusal::new("nobody"))
    }
}

/// Breaks: take any other process for the member, or one that has the daemon's pid after it; or leave the member the seat
/// once the command is over.
#[test]
fn the_daemon_asks_as_a_member_only_while_it_runs_their_command()
-> Result<(), Box<dyn Error>> {
    let seat = OwnSeat::default();
    let named = WithOwnSeat {
        seat: seat.clone(),
        others: Arc::new(Nobody),
    };
    let pid = process::id().cast_signed();
    let version = Process(pid).version().ok_or("this process runs")?;
    let own = Caller {
        pid,
        pid_version: version,
    };
    let later = Caller {
        pid,
        pid_version: version.wrapping_add(1),
    };
    let above = Caller {
        pid: 1,
        pid_version: version,
    };
    let asking = Asking {
        name: "dry-peer".parse()?,
        member: "local_peer".parse()?,
        session: "local_peer".parse()?,
    };
    let roster = Roster::default();
    assert!(named.asking(&own).is_err());
    seat.during(asking.clone(), "c-1".to_owned(), || {
        assert_eq!(named.asking(&own).ok(), Some(asking.clone()));
        assert_eq!(named.conversation(&own, &roster).as_deref(), Some("c-1"));
        for other in [&later, &above] {
            assert!(named.asking(other).is_err());
            assert_eq!(named.conversation(other, &roster), None);
        }
    });
    assert!(named.asking(&own).is_err());
    assert_eq!(named.conversation(&own, &roster), None);
    Ok(())
}

/// Two chats are opened at once. Break: let the second one sit down beside the first, and the daemon asks as the wrong member.
#[test]
fn one_member_has_the_daemons_seat_at_a_time() -> Outcome {
    let seat = OwnSeat::default();
    let asking = Asking {
        name: "dry-peer".parse()?,
        member: "local_peer".parse()?,
        session: "local_peer".parse()?,
    };
    let (enters, entered) = mpsc::channel();
    thread::scope(|scope| {
        seat.during(asking.clone(), "c-1".to_owned(), || {
            scope.spawn(|| {
                seat.during(asking.clone(), "c-2".to_owned(), || enters.send(()))
            });
            // Nothing announces that it waits: this is a sample.
            let second = entered.recv_timeout(Duration::from_millis(50));
            assert!(second.is_err(), "it sat down beside the first");
        });
    });
    assert!(entered.try_recv().is_ok(), "it never sat down");
    Ok(())
}

/// Prints a review of `size` characters, and what is new to a chat that keeps a look at it; what each ask kept.
#[derive(Clone, Default)]
struct Prints {
    size: usize,
    reads: Option<TakenSeat>,
    asked: Arc<Mutex<Vec<BTreeSet<String>>>>,
}

impl LaysAgain for Prints {
    fn reads(&self, _: &str, _: &str) -> Result<Option<TakenSeat>, Refusal> {
        Ok(self.reads.clone())
    }

    fn lays_again(
        &self,
        _: Came<'_>,
        _: TakenSeat,
        stays: &BTreeSet<String>,
    ) -> Result<(Vec<ShownCall>, bool), Refusal> {
        self.asked.lock().expect("no panic").push(stays.clone());
        let printed = match stays.is_empty() {
            true => "w".repeat(self.size),
            false => "what is new".to_owned(),
        };
        if printed.is_empty() {
            return Ok((Vec::new(), false));
        }
        let command = "co pr take".to_owned();
        Ok((vec![ShownCall { command, printed }], !stays.is_empty()))
    }
}

/// A reviewer's conversation is compacted. Breaks: give nothing for an open review, or something for another conversation or a
/// review that is over; keep a start without a look, or one that leaves no room, with what the model's first answer brought, which
/// is compacted again at once; take what the model read after its first answer for the start; lay a review that has no room and not
/// say what to run; or measure a conversation of a review by the size of work.
#[test]
fn a_compacted_conversation_gets_its_open_review_again() -> Outcome {
    let case = Case::open()?;
    let action = Action::review("developer", pull(URL).into());
    let look = serde_json::to_string(&Whole("the change\n".to_owned()).to_string())?;
    let laid = format!(
        r#"{{"type":"user","message":{{"content":[{{"type":"tool_result","tool_use_id":"toolu_1n0","content":{look}}}]}}}}"#
    );
    // What another command printed is no part of a review.
    let other = laid.replace(&look, "\"a list\"").replace("1n0", "1n1");
    let reads = TakenSeat {
        change: pull(URL).into(),
        said: "yours".to_owned(),
        reads: Scope::Whole,
        action: Some(action.clone()),
        moves: false,
    };
    let asks =
        |size: usize, reads: Option<TakenSeat>, conversation: &str| -> Outcome<_> {
            let prints = Prints {
                size,
                reads,
                ..Prints::default()
            };
            let build = Build::at(case.folder.suite().root().join("settings"));
            let relaying = Relaying {
                store: Arc::clone(case.folder.shared()),
                settings: Settings::of(&build)?,
                identify: Arc::new(Seated),
                home: Home::at(case.home.path()),
                processes: case.chats().processes,
                opens: Box::new(prints.clone()),
            };
            let caller = Caller {
                pid: 1,
                pid_version: 1,
            };
            let ask = to_raw_value(&conversation)?;
            let answer = match relaying.handle(&caller, RelaidRoute::NAME, &ask) {
                Reply::Answer(answer) => answer,
                Reply::Refused(why) => return Err(why.into()),
            };
            let relaid: Option<Relaid> = serde_json::from_str(answer.get())?;
            let asked = prints.asked.lock().expect("no panic").clone();
            Ok((relaid, asked))
        };
    let relaid =
        |size: usize, conversation: &str| asks(size, Some(reads.clone()), conversation);
    case.runs()?;
    case.holds(&format!("{laid}\n{}", Case::call(60_000)))?;
    assert_eq!(asks(10, None, RUNS)?.0, None, "its member reads none");
    assert_eq!(relaid(10, "another")?.0, None);

    let start = BTreeSet::from([mark("the change\n")]);
    let (kept, asked) = relaid(10, RUNS)?;
    let kept = kept.ok_or("a review")?;
    assert_eq!(kept.keeps.as_deref(), Some("toolu_1n0"));
    assert_eq!(kept.calls[0].printed, "what is new");
    assert!(
        kept.says.contains("stands before the summary still"),
        "{}",
        kept.says
    );
    assert_eq!(asked, slice::from_ref(&start));

    let whole = |lines: &str| -> Outcome {
        case.holds(lines)?;
        let (relaid, asked) = relaid(10, RUNS)?;
        let relaid = relaid.ok_or("a review")?;
        assert_eq!(relaid.keeps, None, "{lines}");
        assert_eq!(relaid.calls[0].printed, "w".repeat(10), "{lines}");
        assert!(
            relaid.says.contains("stands whole behind this"),
            "{}",
            relaid.says
        );
        assert_eq!(asked.last(), Some(&BTreeSet::new()));
        Ok(())
    };
    let long = format!("{laid}\n{}", Case::call(390_000));
    whole(&long)?;
    let brought = other.replace("a list", &"w".repeat(1_500_000));
    whole(&format!("{laid}\n{}{brought}\n", Case::call(60_000)))?;
    whole(&format!("{other}\n{}", Case::call(60_000)))?;
    whole(&format!("{}{laid}\n", Case::call(60_000)))?;

    let (none, _) = relaid(4_000_000, RUNS)?;
    let none = none.ok_or("a review")?;
    assert_eq!((none.keeps, none.calls), (None, Vec::new()));
    assert!(none.says.contains("is too huge for it"), "{}", none.says);
    let (unread, _) = relaid(0, RUNS)?;
    let unread = unread.ok_or("a review")?;
    assert_eq!(unread.calls, Vec::new());
    let run = format!("Run `co pr take {URL}` before your next step");
    assert!(unread.says.contains(&run), "{}", unread.says);

    case.begins_for(&action)?;
    case.holds(&long)?;
    let (kept, _) = relaid(10, RUNS)?;
    let keeps = kept.ok_or("a review")?.keeps;
    assert_eq!(
        keeps.as_deref(),
        Some("toolu_1n0"),
        "a review has more room"
    );
    Ok(())
}

/// A reader's chat is compacted again and again in one review. Breaks: spend the time that its reader may ask for on it, or fail the
/// second time; lay a review for who has no seat, or take one for them; or refuse to print what a take asks for a third time.
#[test]
fn a_compaction_changes_nothing_of_its_readers_seat() -> Outcome {
    let case = Case::open()?;
    let change: ChangeName = "C-0001".parse()?;
    let action = Action::review("developer", change.clone());
    case.begins_for(&action)?;
    assert!(case.opens()?.reads(DEV, RUNS)?.is_none(), "it has no seat");
    let opener = case.opener(&change)?;
    let asking = Asking {
        name: "dry-developer".parse()?,
        member: DEV.parse()?,
        session: DEV.parse()?,
    };
    let takes = || -> Outcome<String> {
        let taken = opener
            .seats
            .take(&asking, &RUNS.to_owned(), Some(change.clone()))?;
        Ok(taken.said)
    };
    takes()?;
    for _ in 0..3 {
        let taken = opener.reads(DEV, RUNS)?.ok_or("its review")?;
        assert_eq!(taken.action.as_ref(), Some(&action));
        let (calls, _) = opener.lays_again(action.comes(), taken, &BTreeSet::new())?;
        assert!(!calls.is_empty());
        assert!(
            !calls[0].printed.contains("stays yours"),
            "{}",
            calls[0].printed
        );
    }
    assert_eq!(
        takes()?,
        format!("{change} stays yours."),
        "it may ask for time"
    );
    for _ in 0..2 {
        let said = takes()?;
        assert!(said.contains("you asked for more once"), "{said}");
    }
    Ok(())
}

impl Case {
    /// The daemon's own opener over the case, whose member has the seat of the review of `change`.
    fn opener(&self, change: &ChangeName) -> Outcome<TakesReviews> {
        self.has_seats_of(change, PEER, &[TOOK.parse()?])?;
        self.opens()
    }

    /// The member's processes run a conversation that was begun for `action`.
    fn begins_for(&self, action: &Action) -> Outcome {
        self.logs(Change::Began(Began {
            at: BEGAN.parse()?,
            session: DEV.to_owned(),
            conversation: RUNS.to_owned(),
            empty: true,
        }))?;
        self.logs(Change::Holds(Holds {
            at: BEGAN.parse()?,
            session: DEV.to_owned(),
            conversation: RUNS.to_owned(),
            actions: vec![action.clone()],
            begun: true,
            given: vec![action.clone()],
        }))
    }

    /// The daemon's own opener over the case.
    fn opens(&self) -> Outcome<TakesReviews> {
        let seats = self.seat_takes()?;
        let build = Build::at(self.folder.suite().root().join("settings"));
        let env = [("HOME", self.home.path()), ("CO_STORE", self.folder.root())];
        let env = env.map(|(name, value)| (name.into(), value.into()));
        Ok(TakesReviews {
            runs: Runs {
                room: Arc::clone(&self.room),
                staff: Arc::clone(&self.staff),
                seats: Arc::new(seats.clone()),
                settings: Settings::of(&build)?,
                turn: Arc::default(),
            },
            seats,
            reader: Reader {
                store: Arc::clone(self.folder.shared()),
                build,
                env: Env(env.into_iter().collect()),
                copies: copies_of(self.home.path(), self.home.path().join("copies")),
            },
            seat: OwnSeat::default(),
        })
    }
}

impl Case {
    /// The same opener, whose commands hear from the mailroom what waits at an action.
    pub(crate) fn opens_with_asks(&self) -> Outcome<TakesReviews> {
        let opener = self.opens()?;
        let (runs, seat) = (opener.runs.clone(), opener.seat.clone());
        let named = WithOwnSeat {
            seat,
            others: Arc::new(Nobody),
        };
        let pid = process::id().cast_signed();
        let own = Caller {
            pid,
            pid_version: Process(pid).version().ok_or("this process runs")?,
        };
        let stand_in = StandIn {
            home: self.home.path(),
            tasks: self.folder.root(),
        };
        stand_in.serve(move |asked: Request<NamedAction>| {
            if asked.route != OwedAtRoute::NAME {
                return Answer::refused("nobody knows");
            }
            let owed = named
                .asking(&own)
                .and_then(|asking| runs.answer(&asking, asked.ask));
            match owed {
                Ok(owed) => Answer::of(&owed),
                Err(why) => Answer::refused(&why.to_string()),
            }
        });
        Ok(opener)
    }
}

/// What the member's chat comes to.
trait Comes {
    /// The member's chat in its conversation.
    fn comes(&self) -> Came<'_>;
}

impl Comes for Action {
    fn comes(&self) -> Came<'_> {
        Came {
            session: DEV,
            conversation: RUNS,
            folder: "/work/dev",
            action: self,
        }
    }
}

/// Breaks: leave out the asks that wait at the review; or count an opening that was not laid as the reader's first take, or
/// one that was laid as none.
#[test]
fn a_review_is_opened_with_its_asks_and_costs_its_reader_no_time() -> Outcome {
    let case = Case::open()?;
    let change: ChangeName = "C-0001".parse()?;
    let action = Action::review("developer", change.clone());
    case.begins_for(&action)?;
    let opener = case.opener(&change)?;
    let id = case.room.read(|mailroom| mailroom.next_id());
    let ask = Sent {
        id,
        asks_back: true,
        ..Company::sent(PEER, "Does the page need a title?").at_piece(&action)
    };
    case.room.add(vec![Record::Sent(ask)])?;
    opener.runs.tell()?;
    assert_eq!(case.room.mark_read(DEV, &[id], BEGAN.parse()?)?, [id]);

    let asking = Asking {
        name: "dry-developer".parse()?,
        member: DEV.parse()?,
        session: DEV.parse()?,
    };
    let takes = || {
        let taken = opener
            .seats
            .take(&asking, &RUNS.to_owned(), Some(change.clone()));
        taken.map(|taken| taken.said).map_err(|why| why.to_string())
    };
    let opened = opener.opens(action.comes())?;
    let [call] = &opened.calls[..] else {
        return Err(format!("{:?}", opened.calls).into());
    };
    assert_eq!(call.command, "co change take C-0001");
    assert!(
        call.printed.contains("Does the page need a title?"),
        "{}",
        call.printed
    );
    drop(opened);

    let longer = Ok(format!("{change} stays yours."));
    let first = opener.opens(action.comes())?;
    assert!(
        !first.calls[0].printed.contains("stays yours"),
        "nothing was laid before: {}",
        first.calls[0].printed
    );
    opener.lands(action.comes(), &first.laid())?;
    assert_eq!(takes(), longer, "it stands there");
    let once = takes()?;
    assert!(once.contains("you asked for more once"), "{once}");
    Ok(())
}

impl Case {
    /// The member's rows `Page` and `Wire` are one piece, whose request a peer found a fault in and the owner decided
    /// something for; a daemon knows where that request stands where it `keeps` it, and that two asks wait there, the first
    /// longer than a hook's output.
    fn piece_waits(&self, keeps: bool) -> Outcome {
        self.has_two_rows()?;
        let (dev, peer) = (session(DEV), session(PEER));
        let Body::Taken(took) = takes("Wire") else {
            return Err("a take".into());
        };
        let said = TakeSaid {
            joins: Some("Page".to_owned()),
            ..TakeSaid::default()
        };
        let joins = Taken {
            repos: vec![REPO.parse()?],
            said,
            ..*took
        };
        self.folder.append(&self.task, &dev, joins.into(), None)?;
        self.folder.append(&self.task, &dev, linked(URL), None)?;
        let of = PrRow {
            url: pull(URL).into(),
            row: "Page".to_owned(),
            beside: vec!["Wire".to_owned()],
        };
        self.folder.append(&self.task, &dev, of.into(), None)?;
        self.folder.append(
            &self.task,
            &peer,
            Body::from(verdict_of("developer", Decision::Changes)),
            None,
        )?;
        let at: At = "2026-12-30T22:35:00+00:00".parse()?;
        let stand_in = StandIn {
            home: self.home.path(),
            tasks: self.folder.root(),
        };
        stand_in.serve(
            move |asked: Request<IgnoredAny>| match asked.route.as_str() {
                StateRoute::NAME => Answer::of(&keeps.then(|| Remembered {
                    text: "checks: failed: `ci`\n".to_owned(),
                    next: None,
                    at,
                    head: None,
                    facts: None,
                })),
                OwedAtRoute::NAME => Answer::of(&[
                    Owed {
                        id: "M-0006".parse().expect("an id"),
                        from: "dry-peer".to_owned(),
                        text: format!("{} Is it long?", "x".repeat(HookRoom::KEPT)),
                    },
                    Owed {
                        id: "M-0007".parse().expect("an id"),
                        from: "dry-peer".to_owned(),
                        text: "Is the page wide?".to_owned(),
                    },
                ]),
                _ => Answer::refused("nobody knows"),
            },
        );
        Ok(())
    }
}

impl Case {
    /// The owner decided `settles` for `row`.
    pub(crate) fn decides(&self, settles: &str, row: &str) -> Outcome {
        let level = Level::Task {
            task: self.task.parse()?,
            rows: [row.parse()?].into(),
        };
        let draft = Draft {
            said: "2026-12-17".parse()?,
            words: settles.to_owned(),
            settles: settles.to_owned(),
            task: Some(self.task.clone()),
            source: "chat:1".parse()?,
            supersedes: None,
            owes_word: false,
            reach: Some(Reach::of(level, Ends::Task)?),
            word: None,
            message: None,
            question: None,
            keeps: None,
            wanted: None,
        };
        let store = self.folder.store();
        let approvals = Config::load(&Build::compiled())?.approvals;
        let checked = draft.checked(&approvals, store)?;
        let (_, line) = Ledger::of(store)?.add(checked, BEGAN.parse()?)?;
        store.write(|write| write.add_rows(slice::from_ref(&line), "decision"))?;
        Ok(())
    }
}

/// A chat comes to a row that waited, with another one of its request. Breaks: leave out what its member read and did not answer,
/// however long, the finding that stands, what was decided for the row, its other row, or how its checks ended; give its author the
/// change as a reviewer reads it, or the form of a review; ask GitHub for a
/// request that the daemon does not keep, say that this one was run, or leave unsaid that it is still to run; leave out the command that
/// prints the code of its files; or write anything down before the chat holds it.
#[test]
fn a_row_is_opened_with_all_that_came_for_it() -> Outcome {
    for keeps in [true, false] {
        let case = Case::open()?;
        case.piece_waits(keeps)?;
        case.decides("the page is blue", "Page")?;
        let opener = case.opener(&"C-0001".parse()?)?;
        let action: Action = format!("developer/work/{}/Page", case.task).parse()?;
        let staff = || case.folder.store().read_log("staff");
        let before = (staff()?, case.room.read(|mailroom| mailroom.next_id()));
        let opened = opener.opens(action.comes())?;
        let after = (staff()?, case.room.read(|mailroom| mailroom.next_id()));
        assert_eq!(after, before, "nothing is written yet");
        let printed = &opened.calls[0].printed;
        for part in [
            "Is it long?",
            "Is the page wide?",
            "asks for changes",
            "the page is blue",
            "With it you took Wire",
            URL,
        ] {
            assert!(printed.contains(part), "{part}: {printed}");
        }
        let commands: Vec<&str> = opened
            .calls
            .iter()
            .map(|call| call.command.as_str())
            .collect();
        let (take, state) = (
            format!("co take {} Page", case.task),
            format!("co pr state {URL}"),
        );
        let ran = [take.as_str(), state.as_str()];
        let known = if keeps { 2 } else { 1 };
        assert_eq!(commands, ran[..known]);
        assert_eq!(opened.left, ran[known..]);
        for call in &opened.calls {
            for of_review in
                ["The review of ", "## The form of your review", "diff --git"]
            {
                assert!(!call.printed.contains(of_review), "{of_review}: {call:?}");
            }
        }
        let code = opened.marks.code.as_ref().ok_or("no code is named")?;
        let command = format!(" code --at {REPO}@HEAD src/page.ts`");
        assert!(code.contains(&command), "{code}");
        assert!(
            code.contains(&format!("the head of {URL} is not known")),
            "{code}"
        );
        assert!(printed.contains(&format!("{code}\n")), "{printed}");
        if keeps {
            let stands = &opened.calls[1].printed;
            assert!(stands.contains("checks: failed: `ci`"), "{stands}");
        }
        opener.lands(action.comes(), &opened.laid())?;
        let other: Action = format!("developer/work/{}/Wire", case.task).parse()?;
        assert!(case.roster()?.known_to(DEV, RUNS).contains(&other));
    }
    Ok(())
}

/// Break: open a row that its member gave back meanwhile, or one that goes on in another conversation.
#[test]
fn a_row_that_is_not_there_is_not_opened() -> Outcome {
    let case = Case::open()?;
    case.has_two_rows()?;
    let opener = case.opener(&"C-0001".parse()?)?;
    for row in ["Wire", "Roof"] {
        let action: Action = format!("developer/work/{}/{row}", case.task).parse()?;
        assert_eq!(opener.opens(action.comes())?.calls, [], "{row}");
    }
    Ok(())
}

/// Break: lay a review into a conversation that knows other work, though its chat goes on with it in another one.
#[test]
fn a_review_that_goes_on_elsewhere_is_not_opened() -> Outcome {
    let case = Case::open()?;
    case.runs()?;
    let change: ChangeName = "C-0001".parse()?;
    let action = Action::review("developer", change.clone());
    let opener = case.opener(&change)?;
    let Err(why) = opener.opens(action.comes()) else {
        return Err("it is opened".into());
    };
    assert!(
        why.to_string().ends_with("goes on in another conversation"),
        "{why}"
    );
    Ok(())
}

/// Opens each action with these calls, and counts how often they were written down.
#[derive(Default)]
struct Gives {
    calls: Vec<ShownCall>,
    landed: AtomicUsize,
}

impl Opens for Gives {
    fn opens(&self, _: Came<'_>) -> Result<Opened, Refusal> {
        Ok(Opened {
            calls: self.calls.clone(),
            ..Opened::default()
        })
    }

    fn lands(&self, _: Came<'_>, _: &LaidCalls) -> Result<(), Refusal> {
        self.landed.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }
}

/// What is laid in a chat whose transcript has one byte then.
trait Laid {
    fn laid(&self) -> LaidCalls;
}

impl Laid for Opened {
    fn laid(&self) -> LaidCalls {
        LaidCalls {
            marks: self.marks.clone(),
            length: 1,
            commands: Vec::new(),
            left: self.left.clone(),
            crowded: self.crowded,
        }
    }
}

/// How a review is done, at its take, and the rules of Rust for developers.
const RULES: &str = r#"
[[rule]]
name = "rust"
roles = ["developer"]
when = ["rust"]
say = { live = true, line = "The rules:", file = "~/rust/SKILL.md" }

[[rule]]
name = "review"
when = [{ call = 'co pr take' }]
say = { live = true, line = "How:", file = ["~/how/a.md", "~/how/b.md"] }

[[rule]]
name = "plain"
when = [{ call = 'co pr take' }]
say = { live = true, line = "No file." }
"#;

impl Case {
    /// What lies in the chat of the member that comes to `action`, which `calls` open: each command with what it printed. The
    /// chat holds it from then on.
    fn lays(&self, action: &str, calls: &[ShownCall]) -> Outcome<Vec<ShownCall>> {
        let opens = self.behind_rules(calls);
        let action: Action = action.parse()?;
        let opened = opens.opens(action.comes())?;
        opens.lands(action.comes(), &opened.laid())?;
        Ok(opened.calls)
    }

    /// Opens each action with `calls` behind its rules.
    fn behind_rules(&self, calls: &[ShownCall]) -> WithRules<Gives> {
        WithRules {
            opens: Gives {
                calls: calls.to_vec(),
                ..Gives::default()
            },
            store: Arc::clone(self.folder.shared()),
            build: Build::at(self.home.path()),
            home: Home::at(self.home.path()),
        }
    }
}

/// A company whose table is [`RULES`], with their files.
fn with_rules() -> Outcome<Case> {
    let case = Case::open()?;
    let home = case.home.path();
    fs::write(home.join("triggers.toml"), RULES)?;
    for (file, text) in [
        ("rust/SKILL.md", "No unwrap.\n"),
        ("how/a.md", "First.\n"),
        ("how/b.md", "Second.\n"),
    ] {
        let file = home.join(file);
        fs::create_dir_all(file.parent().ok_or("a folder")?)?;
        fs::write(file, text)?;
    }
    Ok(case)
}

fn shown(command: &str, printed: &str) -> ShownCall {
    ShownCall {
        command: command.to_owned(),
        printed: printed.to_owned(),
    }
}

/// Breaks: lay the texts behind the review; lay those of Rust where the change has none; lay them again in a conversation that
/// holds them; or lay them where the review was not opened, and the chat is told that its take was run.
#[test]
fn a_review_lies_behind_the_rules_that_its_reader_works_by() -> Outcome {
    let review = "developer/review/xgreenx/co#7";
    let how = shown("cat ~/how/a.md ~/how/b.md", "First.\nSecond.\n");
    let rust = shown("cat ~/rust/SKILL.md", "No unwrap.\n");
    let page = shown("co pr take 7", "diff --git a/a.ts b/a.ts\n");
    let code = shown("co pr take 7", "diff --git a/a.rs b/a.rs\n");

    let case = with_rules()?;
    assert_eq!(case.lays(review, &[])?, []);
    assert_eq!(
        case.lays(review, slice::from_ref(&page))?,
        [how.clone(), page.clone()]
    );
    assert_eq!(
        case.lays(review, slice::from_ref(&code))?,
        [rust.clone(), code.clone()]
    );
    assert_eq!(
        case.lays(review, slice::from_ref(&code))?,
        slice::from_ref(&code)
    );
    let fresh = with_rules()?;
    assert_eq!(
        fresh.lays(review, slice::from_ref(&code))?,
        [rust, how, code]
    );
    Ok(())
}

/// A chat that reviews is shortened at 600,000 tokens, and a text takes 400 of them for 1,000 bytes. Breaks: say of a review that fits that
/// it does not; take bytes for tokens; leave out what the chat holds, or what each begins with where no call tells; or say it of a row.
#[test]
fn a_review_that_fills_its_chat_says_how_large_it_is() -> Outcome {
    let review: Action = "developer/review/xgreenx/co#7".parse()?;
    let row: Action = "developer/work/T-0001/Page".parse()?;
    let crowded = |action: &Action, bytes: usize, held: Option<u64>| -> Outcome<_> {
        let case = with_rules()?;
        if let Some(held) = held {
            case.holds(&Case::call(held))?;
        }
        let printed = "a".repeat(bytes);
        let opens = WithSize {
            opens: Gives {
                calls: vec![shown("co pr take 7", &printed)],
                ..Gives::default()
            },
            store: Arc::clone(case.folder.shared()),
            build: Build::at(case.folder.suite().root().join("settings")),
            home: Home::at(case.home.path()),
        };
        Ok(opens.opens(action.comes())?.crowded)
    };
    let says = |laid, held| {
        Some(Crowded {
            laid,
            held,
            most: 600_000,
        })
    };
    assert_eq!(crowded(&review, 147_500, Some(480_000))?, None);
    assert_eq!(crowded(&row, 150_000, Some(480_000))?, None, "a row");
    assert_eq!(
        crowded(&review, 150_000, Some(480_000))?,
        says(60_000, 480_000)
    );
    assert_eq!(crowded(&review, 1_222_500, None)?, None);
    assert_eq!(
        crowded(&review, 1_225_000, None)?,
        says(490_000, Crowded::BEGINS)
    );
    Ok(())
}

/// Breaks: read the files of no row, or lay the rules of Rust for each.
#[test]
fn a_row_of_rust_begins_with_its_rules() -> Outcome {
    let case = with_rules()?;
    let plan = "| row | owner | files | state |\n|---|---|---|---|\n\
                | **Page. one** | dry-developer | src/page.ts | open |\n\
                | **Core. two** | dry-developer | crates/core/src/** | open |\n";
    fs::write(case.folder.root().join(&case.task).join("plan.md"), plan)?;
    let row = |name: &str| format!("developer/work/{}/{name}", case.task);
    assert_eq!(case.lays(&row("Page"), &[])?, []);
    let rules = [shown("cat ~/rust/SKILL.md", "No unwrap.\n")];
    assert_eq!(case.lays(&row("Core"), &[])?, rules);
    assert_eq!(case.lays(&row("Core"), &[])?, []);
    Ok(())
}

/// A rule says a line for the repository of the task. Breaks: leave it out behind the take, or say it again in a
/// conversation that holds it; say it for a row of the task's other repository, or one that leaves open where it is; or keep
/// silent of the only repository that a task has.
#[test]
fn a_row_of_a_repository_begins_with_what_its_rule_says() -> Outcome {
    let rule = format!(
        "[[rule]]\nname = \"site\"\nwhen = [{{ row = \"{REPO}\" }}]\n\
         say = {{ live = true, line = \"Keep the tour true.\" }}\n"
    );
    let plan = format!(
        "| row | owner | files | state |\n|---|---|---|---|\n\
         | **Page. one** | dry-developer | {REPO}: src/page.ts | open |\n\
         | **Shop. two** | dry-developer | acme/shop: src/page.ts | open |\n\
         | **Open. three** | dry-developer | the pages found | open |\n"
    );
    let take = [shown("co take", "you took it\n")];
    let said = [shown("co take", "you took it\n\nKeep the tour true.\n")];
    for (beside, row, is_told) in [
        (Some("acme/shop"), "Page", true),
        (Some("acme/shop"), "Shop", false),
        (Some("acme/shop"), "Open", false),
        (None, "Open", true),
    ] {
        let case = Case::open()?;
        fs::write(case.home.path().join("triggers.toml"), &rule)?;
        if let Some(repo) = beside {
            let added = ReposAdded {
                repos: vec![repo.to_owned()],
            };
            case.folder
                .append(&case.task, &session(DEV), added.into(), None)?;
        }
        fs::write(case.folder.root().join(&case.task).join("plan.md"), &plan)?;
        let action = format!("developer/work/{}/{row}", case.task);
        let first = if is_told { &said } else { &take };
        assert_eq!(&case.lays(&action, &take)?, first, "{beside:?} {row}");
        assert_eq!(case.lays(&action, &take)?, take, "{beside:?} {row}, again");
    }
    Ok(())
}

/// Break: give up the review with its rules, and the chat reads nothing of either.
#[test]
fn a_review_is_opened_where_the_rules_do_not_read() -> Outcome {
    let case = Case::open()?;
    let code = [shown("co pr take 7", "diff --git a/a.rs b/a.rs\n")];
    assert_eq!(case.lays("developer/review/xgreenx/co#7", &code)?, code);
    Ok(())
}

/// Breaks: write the marks of the rules first, and one that does not write leaves out that the chat holds its review; or
/// stop at that one, and the chat reads the other rules again.
#[test]
fn a_review_is_written_down_where_a_rule_s_mark_does_not_write() -> Outcome {
    let case = with_rules()?;
    let action: Action = "developer/review/xgreenx/co#7".parse()?;
    let opens = case.behind_rules(&[shown("co pr take 7", "diff --git a/a.rs b/a.rs\n")]);
    let mut laid = opens.opens(action.comes())?.laid();
    // No file can have this name.
    laid.marks.rules.insert(0, "x".repeat(300));
    opens.lands(action.comes(), &laid)?;
    assert_eq!(opens.opens.landed.load(Ordering::Relaxed), 1);
    assert_eq!(opens.opens(action.comes())?.calls.len(), 1);
    Ok(())
}
