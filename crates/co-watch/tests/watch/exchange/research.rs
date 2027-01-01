//! Which free chat goes to the questions of its role.

use super::*;
use co_messages::messages::mailroom::AskedResearch;
use co_store::roster::Answers;
use co_watch::conversations::research::Offers;

const ASKED: &str = "developer/research/T-0001/Bell";

/// Who asks at [`ASKED`], and which chats of the role it could go to.
#[derive(Default)]
struct Stands<'c> {
    /// Those that are free.
    free: &'c [&'c Chat],
    /// Those that are at work.
    busy: &'c [&'c Chat],
    /// Those that asked.
    askers: &'c [&'c Chat],
    /// Those that the exchange cannot begin with.
    unmoved: &'c [&'c Chat],
    /// Those that a command in the background keeps as they are.
    kept: &'c [&'c Chat],
    /// Those that a person stopped.
    stopped: &'c [&'c Chat],
    /// The one that is on its way there.
    going: Option<&'c Chat>,
}

impl Case {
    /// The chats of `free` that go on with [`ASKED`], where `kept` stays as it is and `going` is on its way there.
    fn offers(
        &self,
        free: &[&Chat],
        kept: &[&Chat],
        going: Option<&Chat>,
    ) -> Outcome<Vec<String>> {
        self.goes(Stands {
            free,
            kept,
            going,
            ..Stands::default()
        })
    }

    /// The chats that go on with [`ASKED`] as it `stands`.
    fn goes(&self, stands: Stands<'_>) -> Outcome<Vec<String>> {
        let Stands {
            free,
            busy,
            askers,
            unmoved,
            kept,
            stopped,
            going,
        } = stands;
        let sessions = |chats: &[&Chat]| -> BTreeSet<String> {
            chats.iter().map(|chat| chat.session.to_owned()).collect()
        };
        let roster = self.folder.store().reading().roster()?;
        let asked: Action = ASKED.parse()?;
        let going = going.map(|chat| (chat.session.to_owned(), asked.clone()));
        let offers = Offers {
            roster: &roster,
            waiting: vec![AskedResearch {
                action: asked,
                askers: sessions(askers),
            }],
            able: &sessions(&[free, busy].concat()),
            free: sessions(free),
            going: &going.into_iter().collect(),
        };
        let keeps = |session: &str| {
            let is_in = |chats: &[&Chat]| chats.iter().any(|one| one.session == session);
            Ok(match is_in(stopped) {
                true => Some(Kept::Other("a person stopped it".to_owned())),
                false => is_in(kept).then_some(Kept::Background),
            })
        };
        let begins = |session: &str| unmoved.iter().all(|one| one.session != session);
        let next = offers.next(keeps, begins)?;
        assert!(next.iter().all(|next| next.room == Room::Apart));
        Ok(next.into_iter().map(|next| next.session).collect())
    }

    /// The chat of `chat` goes on with [`ASKED`] in a conversation that knows nothing else.
    fn asks(&self, chat: &Chat) -> Outcome {
        self.next_of(chat, ASKED)?;
        self.set(|state| {
            state
                .next
                .iter_mut()
                .for_each(|next| next.room = Room::Apart)
        });
        Ok(())
    }
}

/// Breaks: send two chats to one question; send one that is at work, or that something keeps while another is ready; name none where each is kept, and nobody looks again soon; or turn from the one that is on its
/// way to the first of the staff.
#[test]
fn one_free_chat_goes_to_a_question() -> Outcome {
    let case = Case::open()?;
    let both = [&WORKER, &READER];
    assert!(case.offers(&[], &[], None)?.is_empty());
    assert_eq!(case.offers(&both, &[&WORKER], None)?, [READER.session]);
    assert_eq!(case.offers(&both, &[&READER], None)?, [WORKER.session]);
    assert_eq!(case.offers(&[&READER], &both, None)?, [READER.session]);
    for going in both {
        assert_eq!(case.offers(&both, &[], Some(going))?, [going.session]);
    }
    let went_on = case.offers(&[&READER], &[], Some(&WORKER))?;
    assert_eq!(went_on, [READER.session], "the worker took a row meanwhile");
    Ok(())
}

/// Breaks: name a question to a chat that a person stopped, while the member of another one can take it on.
#[test]
fn a_question_goes_to_a_stopped_chat_last() -> Outcome {
    let case = Case::open()?;
    let both: &[&Chat] = &[&WORKER, &READER];
    let stands = |stopped, kept| Stands {
        free: both,
        stopped,
        kept,
        ..Stands::default()
    };
    assert_eq!(case.goes(stands(&[&WORKER], both))?, [READER.session]);
    assert_eq!(case.goes(stands(&[&READER], both))?, [WORKER.session]);
    assert_eq!(case.goes(stands(both, &[]))?, [WORKER.session]);
    Ok(())
}

/// Breaks: leave the member of a kept chat without a word, and the question lies until the command ends; say it at each pass;
/// or wake a member whose turn runs or whom a person stopped.
#[test]
fn a_member_whose_chat_a_command_keeps_hears_of_the_question_once() -> Outcome {
    let mut case = Case::open()?;
    let passes = |case: &mut Case, keeps: Kept, now: &str| -> Outcome<Vec<Tell>> {
        case.asks(&WORKER)?;
        case.set(|state| state.keeps = Some(keeps));
        case.pass(now)
    };
    for (keeps, now) in [
        (Kept::Turn, "2026-12-17T12:00:00Z"),
        (
            Kept::Other("a person stopped it".to_owned()),
            "2026-12-17T12:01:00Z",
        ),
    ] {
        assert_eq!(passes(&mut case, keeps, now)?, []);
    }
    let tells = passes(&mut case, Kept::Background, "2026-12-17T12:02:00Z")?;
    let [tell] = &tells[..] else {
        return Err(format!("{tells:?}").into());
    };
    assert_eq!(tell.address, WORKER.session);
    assert!(
        tell.text.contains(&format!("`co take {ASKED}`")),
        "{}",
        tell.text
    );
    assert!(case.duty.waits, "the chat goes there once nothing runs");
    for (keeps, now) in [
        (Kept::Turn, "2026-12-17T12:03:00Z"),
        (Kept::Background, "2026-12-17T12:04:00Z"),
    ] {
        assert_eq!(passes(&mut case, keeps, now)?, []);
    }
    Ok(())
}

/// Breaks: choose one that cannot be moved, at each pass anew, while another is free; or one that is kept before it is known
/// whether it can be moved.
#[test]
fn a_question_passes_over_a_chat_that_cannot_be_moved() -> Outcome {
    let mut case = Case::open()?;
    let both: &[&Chat] = &[&WORKER, &READER];
    let stands = |unmoved, kept| Stands {
        free: both,
        unmoved,
        kept,
        ..Stands::default()
    };
    assert_eq!(case.goes(stands(&[&WORKER], &[]))?, [READER.session]);
    assert_eq!(case.goes(stands(&[&WORKER], both))?, [READER.session]);
    assert!(case.goes(stands(both, &[]))?.is_empty());

    case.set(|state| state.up = true);
    case.pass("2026-12-17T12:00:00Z")?;
    assert_eq!(case.chats.0.lock().expect("no panic").begin.len(), 2);
    // As after a clear: its new conversation has no transcript yet.
    fs::remove_file(case.file())?;
    case.pass("2026-12-17T12:01:00Z")?;
    let begin = case.chats.0.lock().expect("no panic").begin.clone();
    assert_eq!(begin, [READER.session]);
    Ok(())
}

/// Breaks: have who asks answer itself while another of the role could come, free or at work; or leave the question where the
/// role has nobody else.
#[test]
fn who_asks_does_not_answer_itself() -> Outcome {
    let case = Case::open()?;
    let both: &[&Chat] = &[&WORKER, &READER];
    let asked = |free, busy, askers| Stands {
        free,
        busy,
        askers,
        ..Stands::default()
    };
    let worker: &[&Chat] = &[&WORKER];
    assert_eq!(case.goes(asked(both, &[], worker))?, [READER.session]);
    assert!(case.goes(asked(worker, &[&READER], worker))?.is_empty());
    assert_eq!(case.goes(asked(worker, &[], worker))?, [WORKER.session]);
    assert_eq!(case.goes(asked(both, &[], both))?, [WORKER.session]);
    let alone = Stands {
        unmoved: &[&READER],
        ..asked(both, &[], worker)
    };
    assert_eq!(case.goes(alone)?, [WORKER.session], "the other never comes");
    Ok(())
}

/// Breaks: offer a question again while a chat has it; keep it with one that went on to a row, and nobody answers; begin a
/// new conversation for the next one who answers; or have another one come before who worked on it last, though that one is free.
#[test]
fn another_chat_goes_on_in_the_conversation_of_the_question() -> Outcome {
    let mut case = Case::open()?;
    let both = [&WORKER, &READER];
    case.asks(&WORKER)?;
    let tells = case.pass("2026-12-17T12:00:00Z")?;
    assert!(
        tells[0].text.contains("answer each with"),
        "{}",
        tells[0].text
    );
    assert_eq!(case.knows()?, [ASKED]);
    assert!(
        case.offers(&both, &[], None)?.is_empty(),
        "the worker has it"
    );
    let (_, asked) = found(&case.file())?;

    case.next(BELL)?;
    case.pass("2026-12-17T13:00:00Z")?;
    assert_eq!(case.offers(&[&READER], &[], None)?, [READER.session]);
    case.asks(&READER)?;
    case.pass("2026-12-17T14:00:00Z")?;
    let file = READER.transcript(&Home::at(case.home.path()));
    assert_eq!(found(&file)?.1, asked, "the conversation of the first one");
    assert!(case.offers(&both, &[], None)?.is_empty());

    let elsewhere = holds_line(READER.session, READER.conversation, &[READS])?;
    case.logs(&[elsewhere])?;
    assert_eq!(case.offers(&both, &[], None)?, [READER.session]);
    assert_eq!(case.offers(&both, &[&READER], None)?, [WORKER.session]);
    assert_eq!(case.offers(&[&WORKER], &[], None)?, [WORKER.session]);
    Ok(())
}

/// Break: go on in a conversation that a row was taken in, and the question is offered into the same one without an end.
#[test]
fn a_conversation_that_took_a_row_answers_no_more() -> Outcome {
    let mut case = Case::open()?;
    case.asks(&WORKER)?;
    case.pass("2026-12-17T12:00:00Z")?;
    case.logs(&[holds_line(
        WORKER.session,
        WORKER.conversation,
        &[ASKED, BELL],
    )?])?;
    assert_eq!(case.offers(&[&WORKER], &[], None)?, [WORKER.session]);
    case.asks(&WORKER)?;
    case.pass("2026-12-17T13:00:00Z")?;
    assert_eq!(case.knows()?, [ASKED]);
    assert!(case.offers(&[&WORKER], &[], None)?.is_empty());
    Ok(())
}

/// The exchange looked before another member took the question on in its own conversation. Break: go by that look alone, and two
/// chats answer it.
#[test]
fn a_chat_stays_where_another_member_took_the_question_on() -> Outcome {
    let mut case = Case::open()?;
    let talk = found(&case.file())?;
    case.asks(&WORKER)?;
    let answers = Change::Answers(Answers {
        at: "2026-12-17T11:59:00+00:00".parse()?,
        session: READER.session.to_owned(),
        conversation: READER.conversation.to_owned(),
        researches: vec![ASKED.parse()?],
    });
    let knows = holds_line(READER.session, READER.conversation, &[READS, ASKED])?;
    case.logs(&[knows, answers.line()?])?;
    assert_eq!(case.pass("2026-12-17T12:00:00Z")?, []);
    assert_eq!(found(&case.file())?, talk);
    assert_eq!(case.chats.0.lock().expect("no panic").ended, 0);
    assert!(!case.is_under_way()?);
    Ok(())
}
