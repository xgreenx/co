//! Which conversation is asked for a summary before its cache ends, when, and how often.

use std::{
    collections::BTreeSet,
    error::Error,
    fs::{
        self,
        OpenOptions,
    },
    io::Write as _,
    sync::{
        Arc,
        LazyLock,
    },
    time::Duration,
};

use co_core::{
    ActionSummed,
    Body,
    Build,
    Event,
    Home,
    Left,
    PrLinked,
    PrSettled,
    PrState,
    Refusal,
    Stored,
    Summed,
    TakeSaid,
    Taken,
    daemon::StoreId,
};
use co_fixtures::{
    pr,
    tasks::{
        URL,
        pull,
        takes,
    },
};
use co_store::{
    action::Action,
    roster::{
        Change,
        Holds,
        Lent,
        Rest,
        RestEnd,
    },
};
use co_watch::{
    cacheends::{
        CacheEnds,
        Idling,
    },
    duty::{
        Duty as _,
        Passed,
    },
};
use tempfile::TempDir;

use crate::duties::Desk;

const DEVELOPER: &str = "local_developer";
const NAME: &str = "7d0c1f9e-5b2a-4c3d-8e4f-000000000001";
const WORK: &str = "developer/work/T-0001/A";
/// A request of the team lead.
const REQUEST: &str = pr!(10);
/// The review of that request.
static REVIEW: LazyLock<String> =
    LazyLock::new(|| Action::review("developer", pull(REQUEST).into()).to_string());
const RULE: &str =
    "for = []\nafter = 13\nlatest = 15\n[rest]\nover = 100000\ncached = \"1h\"\n";
const MINUTE: Duration = Duration::from_secs(60);

/// The chats that a test says are idle.
struct Idle(BTreeSet<String>);

impl Idling for Idle {
    fn idle(&self, sessions: &BTreeSet<&str>) -> Result<BTreeSet<String>, Refusal> {
        let idle = sessions.iter().filter(|one| self.0.contains(**one));
        Ok(idle.map(|one| (*one).to_owned()).collect())
    }
}

/// The developer's chat with a conversation that has a row and a review.
struct Case {
    desk: Desk,
    home: TempDir,
    build: TempDir,
}

type Outcome<T = ()> = Result<T, Box<dyn Error>>;

impl Case {
    /// Its last call read 200,000 tokens at 09:00.
    fn open() -> Outcome<Case> {
        let case = Case {
            desk: Desk::planned(&[("A. Check the alert", "dry-developer", "open")]),
            home: TempDir::new()?,
            build: TempDir::new()?,
        };
        case.rules("summed_before = \"10m\"\n")?;
        let linked = PrLinked {
            url: pull(REQUEST).into(),
            author: String::new(),
        };
        case.writes_as("local_team-lead", "08:00:00", linked.into())?;
        case.writes_as(DEVELOPER, "08:00:00", takes("A"))?;
        case.given(DEVELOPER, NAME, &[WORK, &REVIEW])?;
        case.turn("08:59:00", "09:00:00", 200_000)?;
        Ok(case)
    }

    /// The company's rule, with `more` at its end.
    fn rules(&self, more: &str) -> Outcome {
        Ok(fs::write(
            self.build.path().join("fresh.toml"),
            format!("{RULE}{more}"),
        )?)
    }

    fn given(&self, session: &str, conversation: &str, actions: &[&str]) -> Outcome {
        let actions: Result<Vec<Action>, _> =
            actions.iter().map(|action| action.parse()).collect();
        let holds = Change::Holds(Holds {
            at: "2026-12-17T08:00:00+00:00".parse()?,
            session: session.to_owned(),
            conversation: conversation.to_owned(),
            actions: actions?,
            begun: false,
            given: Vec::new(),
        });
        self.desk.roster(holds, "holds");
        Ok(())
    }

    /// A prompt from the company came at `asked`, and a tool was called at `answered`, where the last call of the model read
    /// `tokens`.
    fn turn(&self, asked: &str, answered: &str, tokens: u32) -> Outcome {
        let folder = self.home.path().join(".claude/projects/-dev");
        fs::create_dir_all(&folder)?;
        let mut transcript = OpenOptions::new()
            .append(true)
            .create(true)
            .open(folder.join(format!("{NAME}.jsonl")))?;
        writeln!(
            transcript,
            r#"{{"type":"user","uuid":"p-{asked}","timestamp":"2026-12-17T{asked}Z","origin":{{"kind":"plugin"}},"message":{{"content":"Go on."}}}}"#
        )?;
        writeln!(
            transcript,
            r#"{{"type":"user","uuid":"r-{asked}","timestamp":"2026-12-17T{answered}Z","message":{{"content":[{{"type":"tool_result","content":"done"}}]}}}}"#
        )?;
        self.calls(answered, tokens)
    }

    /// A tool was called at `time`, where the call of the model read `tokens`.
    fn calls(&self, time: &str, tokens: u32) -> Outcome {
        let transcript = self.home.path().join(".claude/projects/-dev");
        let transcript = transcript.join(format!("{NAME}.jsonl"));
        let mut transcript = OpenOptions::new().append(true).open(transcript)?;
        Ok(writeln!(
            transcript,
            r#"{{"type":"assistant","uuid":"a-{time}","timestamp":"2026-12-17T{time}Z","message":{{"content":[{{"type":"tool_use"}}],"usage":{{"input_tokens":{tokens}}}}}}}"#
        )?)
    }

    /// The developer's summary of its row, and of its review where that is `whole`, at `time`.
    fn sums_up(&self, time: &str, whole: bool) -> Outcome {
        self.desk.at(&format!("2026-12-17T{time}Z"));
        let row = Summed {
            row: "A".to_owned(),
            text: "The lock is built.".to_owned(),
        };
        let review = ActionSummed {
            action: REVIEW.clone(),
            text: "The door is read.".to_owned(),
        };
        let mut bodies: Vec<Body> = vec![row.into()];
        bodies.extend(whole.then(|| review.into()));
        for body in bodies {
            self.writes(time, body)?;
        }
        Ok(())
    }

    fn writes(&self, time: &str, body: Body) -> Outcome {
        self.writes_as(DEVELOPER, time, body)
    }

    fn writes_as(&self, session: &str, time: &str, body: Body) -> Outcome {
        let event = Event {
            at: format!("2026-12-17T{time}+00:00").parse()?,
            session: session.to_owned(),
            body,
        };
        let log = self.desk.store.root().join("T-0001/events.jsonl");
        let mut log = OpenOptions::new().append(true).open(log)?;
        Ok(writeln!(log, "{}", event.to_json()?)?)
    }

    /// One pass at `time`, while the developer's chat is `idle`: what it is told, and how long the duty sleeps then.
    fn pass(&self, time: &str, idle: bool) -> Outcome<(Vec<String>, Duration)> {
        let now = format!("2026-12-17T{time}Z");
        self.desk.at(&now);
        let mut duty = CacheEnds {
            chats: Arc::new(Idle(
                idle.then(|| DEVELOPER.to_owned()).into_iter().collect(),
            )),
            store: Arc::clone(&self.desk.store),
            home: Home::at(self.home.path()),
            id: StoreId::of(self.home.path())?,
            build: Build::at(self.build.path()),
            next: None,
        };
        let passed = self.desk.duties.turn(&mut duty);
        let Passed::Told(ids) = passed else {
            return Err(format!("the turn did not run: {passed:?}").into());
        };
        let sent = ids.into_iter().map(|id| self.desk.room.logged(id));
        let told = sent.map(|sent| {
            assert_eq!(sent.to, [DEVELOPER]);
            sent.text
        });
        Ok((told.collect(), duty.every(now.parse()?)))
    }
}

/// Breaks: ask as a turn ends, or once the cache is gone; ask a chat in the middle of a turn; leave out an action, or ask
/// once for each; or look again only an hour after a chat was at work.
#[test]
fn an_idle_chat_is_asked_shortly_before_its_cache_ends() -> Outcome {
    let case = Case::open()?;
    assert_eq!(case.pass("09:40:00", true)?, (Vec::new(), 10 * MINUTE));
    assert_eq!(case.pass("09:51:00", false)?, (Vec::new(), MINUTE));
    let (told, _) = case.pass("09:52:00", true)?;
    let [text] = &told[..] else {
        return Err(format!("{told:?}").into());
    };
    assert!(text.contains("ends at 2026-12-17T10:00:00+00:00"), "{text}");
    for action in [WORK, &REVIEW] {
        let command = format!("\n- `co summary {action} --body-file -`");
        assert!(text.contains(&command), "{text}");
    }
    let late = Case::open()?;
    assert_eq!(late.pass("10:00:00", true)?, (Vec::new(), 50 * MINUTE));
    Ok(())
}

/// Breaks: take the ask for news, and a chat that rests, or that wrote nothing, is asked every hour; or ask no more after new
/// work.
#[test]
fn a_pause_brings_one_ask() -> Outcome {
    let case = Case::open()?;
    assert_eq!(case.pass("09:51:00", true)?.0.len(), 1);
    assert_eq!(case.pass("09:52:00", true)?.0.len(), 0);
    case.turn("09:51:01", "09:52:30", 201_000)?;
    assert_eq!(case.pass("10:43:00", true)?.0.len(), 0);
    case.turn("10:44:00", "10:45:00", 210_000)?;
    assert_eq!(case.pass("11:36:00", true)?.0.len(), 1);
    Ok(())
}

/// Breaks: ask for no short conversation; ask for what stands written already; count a summary of one action for all; or keep one that new work made old.
#[test]
fn a_summary_stands_until_the_next_prompt() -> Outcome {
    let whole = Case::open()?;
    whole.sums_up("09:00:00", true)?;
    assert_eq!(whole.pass("09:51:00", true)?.0.len(), 0);
    let short = Case::open()?;
    short.turn("09:00:10", "09:00:20", 9_000)?;
    assert_eq!(short.pass("09:51:00", true)?.0.len(), 1);
    let half = Case::open()?;
    half.sums_up("09:00:00", false)?;
    assert_eq!(half.pass("09:51:00", true)?.0.len(), 1);
    let old = Case::open()?;
    old.sums_up("08:58:00", true)?;
    assert_eq!(old.pass("09:51:00", true)?.0.len(), 1);
    Ok(())
}

/// Breaks: count prompts alone, though a message reaches a chat at work beside a tool's result; take the calls that wrote the
/// summaries for work after them; or let an ask that nobody answered hold for a turn that went on for hours.
#[test]
fn work_after_the_summary_in_the_same_turn_makes_it_old() -> Outcome {
    let own = Case::open()?;
    own.turn("09:05:00", "11:00:00", 300_000)?;
    own.sums_up("09:10:00", true)?;
    assert_eq!(own.pass("11:51:00", true)?.0.len(), 1);

    let asked = Case::open()?;
    assert_eq!(asked.pass("09:51:00", true)?.0.len(), 1);
    asked.turn("09:51:01", "09:52:00", 200_000)?;
    asked.sums_up("09:52:00", false)?;
    let (told, _) = asked.pass("10:43:00", true)?;
    assert_eq!(told.len(), 0, "{told:?}");
    asked.calls("11:00:00", 300_000)?;
    let (told, _) = asked.pass("11:51:00", true)?;
    let [text] = &told[..] else {
        return Err(format!("{told:?}").into());
    };
    assert!(text.contains(WORK) && text.contains(&*REVIEW), "{text}");

    let apart = Case::open()?;
    apart.sums_up("09:00:00", false)?;
    apart.calls("09:00:10", 200_000)?;
    apart.sums_up("09:00:11", true)?;
    assert_eq!(apart.pass("09:51:00", true)?.0.len(), 0);
    Ok(())
}

/// Breaks: ask where the company does not say when; ask for what is over, or for a review that no task keeps; or ask a chat for what another one was given since.
#[test]
fn nobody_is_asked_for_what_needs_no_summary() -> Outcome {
    let silent = Case::open()?;
    silent.rules("")?;
    assert_eq!(silent.pass("09:51:00", true)?, (Vec::new(), 60 * MINUTE));
    let over = Case::open()?;
    let merged = PrSettled {
        url: pull(REQUEST).into(),
        state: PrState::Merged,
    };
    over.writes("09:10:00", merged.into())?;
    over.desk
        .plan(&[("A. Check the alert", "dry-developer", "done")]);
    assert_eq!(over.pass("09:51:00", true)?.0.len(), 0);
    let unlinked = Case::open()?;
    unlinked.given(DEVELOPER, NAME, &["developer/review/acme/other#7"])?;
    assert_eq!(unlinked.pass("09:51:00", true)?.0.len(), 0);
    let given_on = Case::open()?;
    given_on.given(
        "local_manager",
        "7d0c1f9e-5b2a-4c3d-8e4f-000000000002",
        &[WORK, &REVIEW],
    )?;
    assert_eq!(given_on.pass("09:51:00", true)?.0.len(), 0);
    Ok(())
}

/// Who let a row go says nothing of how far it is, so the ask reaches its chat still. Breaks: ask only who has the row; or ask who
/// gave it back as it is.
#[test]
fn a_row_let_go_until_an_answer_is_asked_about_still() -> Outcome {
    for (back, asked) in [(None, true), (Some("Not mine."), false)] {
        let case = Case::open()?;
        let left = Left {
            name: "dry-developer".to_owned(),
            row: "A".to_owned(),
            waits: vec!["Q-0001".to_owned()],
            branch: None,
            done: String::new(),
            left: String::new(),
            tried: String::new(),
            known: String::new(),
            changes: String::new(),
            because: None,
            back: back.map(str::to_owned),
            handed_on: Stored::default(),
        };
        case.writes("08:59:30", left.into())?;
        case.desk
            .plan(&[("A. Check the alert", "free (developer)", "open")]);
        let (told, _) = case.pass("09:51:00", true)?;
        assert_eq!(told.concat().contains(WORK), asked, "{back:?}: {told:?}");
    }
    Ok(())
}

/// Breaks: let the ask for one action make the summary of another one old, so that a chat at rest is asked for the two in turns
/// without end; or let that summary stand once there was new work.
#[test]
fn an_ask_for_one_action_leaves_the_summary_of_another_standing() -> Outcome {
    let case = Case::open()?;
    case.sums_up("09:00:00", false)?;
    let (told, _) = case.pass("09:51:00", true)?;
    let [text] = &told[..] else {
        return Err(format!("{told:?}").into());
    };
    assert!(!text.contains(WORK) && text.contains(&*REVIEW), "{text}");
    case.turn("09:51:01", "09:52:00", 200_000)?;
    let review = ActionSummed {
        action: REVIEW.clone(),
        text: "The door is read.".to_owned(),
    };
    case.writes("09:52:01", review.into())?;
    let (told, _) = case.pass("10:43:00", true)?;
    assert_eq!(told.len(), 0, "{told:?}");

    case.turn("10:44:00", "10:45:00", 210_000)?;
    let (told, _) = case.pass("11:36:00", true)?;
    let [text] = &told[..] else {
        return Err(format!("{told:?}").into());
    };
    assert!(text.contains(WORK) && text.contains(&*REVIEW), "{text}");
    Ok(())
}

/// Breaks: ask a chat for a summary that `co summary` refuses, as of a row that another member took since, or of the
/// review of its own request.
#[test]
fn nobody_is_asked_for_what_it_may_not_write() -> Outcome {
    let case = Case::open()?;
    let taken = Taken {
        role: "team-lead".to_owned(),
        member: "local_lead".to_owned(),
        name: "lead".to_owned(),
        row: "A".to_owned(),
        repos: Vec::new(),
        word: None,
        leaves: None,
        said: TakeSaid::default(),
    };
    case.writes("09:10:00", taken.into())?;
    let own = Action::review("developer", pull(URL).into()).to_string();
    case.given(DEVELOPER, NAME, &[WORK, &REVIEW, &own])?;
    let (told, _) = case.pass("09:51:00", true)?;
    let [text] = &told[..] else {
        return Err(format!("{told:?}").into());
    };
    assert!(
        !text.contains(&own) && !text.contains(WORK) && text.contains(&*REVIEW),
        "{text}"
    );
    Ok(())
}

/// Break: ask a member at rest, which wakes it for a summary; or ask it no more once its rest ended.
#[test]
fn a_member_at_rest_is_asked_for_no_summary() -> Outcome {
    let case = Case::open()?;
    case.desk.hire(DEVELOPER, "dry-developer", "developer");
    let at = "2026-12-17T09:30:00+00:00".parse()?;
    let name = "dry-developer".to_owned();
    let by = "local_team-lead".to_owned();
    let rest = Rest {
        at,
        name: name.clone(),
        by: by.clone(),
        why: "a test".to_owned(),
        size: None,
    };
    case.desk.roster(Change::Rest(rest), "rest");
    assert_eq!(case.pass("09:51:00", true)?.0, Vec::<String>::new());
    let end = RestEnd { at, name, by };
    case.desk.roster(Change::RestEnd(end), "rest");
    assert_eq!(case.pass("09:52:00", true)?.0.len(), 1);
    Ok(())
}

/// Break: count a call behind the last summary of the turn that the ask began for new work.
#[test]
fn a_call_behind_the_last_summary_brings_no_further_ask() -> Outcome {
    let case = Case::open()?;
    let mut asked = Vec::new();
    for (hour, minute) in [(9, 51), (10, 42), (11, 33), (12, 24)] {
        let at = |second: u32| format!("{hour:02}:{minute}:{second:02}");
        let told = case.pass(&at(0), true)?.0.len();
        asked.push(told);
        if told > 0 {
            case.turn(&at(5), &at(20), 200_000)?;
            case.sums_up(&at(21), true)?;
            case.calls(&at(40), 200_000)?;
        }
    }
    assert_eq!(asked, [1, 0, 0, 0]);
    Ok(())
}

/// Breaks: leave the own conversation of a chat that has a lent one unasked, as nobody looks again until long after its cache
/// ended.
#[test]
fn a_chat_with_a_lent_conversation_is_looked_at_again_in_time() -> Outcome {
    let case = Case::open()?;
    let lent = |actions: Vec<Action>| -> Outcome {
        let lent = Change::Lent(Lent {
            at: "2026-12-17T09:51:00+00:00".parse()?,
            session: DEVELOPER.to_owned(),
            folder: "/dev".to_owned(),
            actions,
        });
        case.desk.roster(lent, "lent");
        Ok(())
    };
    lent(vec!["developer/work/T-0002/B".parse()?])?;
    let (told, sleeps) = case.pass("09:51:30", true)?;
    assert_eq!(
        told,
        Vec::<String>::new(),
        "another conversation lies there"
    );
    lent(Vec::new())?;
    assert!(
        sleeps < Duration::from_secs(8 * 60 + 30),
        "its own cache ends at 10:00, and the next look is in {sleeps:?}"
    );
    assert_eq!(case.pass("09:54:00", true)?.0.len(), 1);
    Ok(())
}
