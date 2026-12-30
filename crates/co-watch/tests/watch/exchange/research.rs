//! Which free chat goes to the questions of its role.

use super::*;
use co_watch::conversations::research::Offers;

const ASKED: &str = "developer/research/T-0001/Bell";

impl Case {
    /// The chats of `free` that go on with [`ASKED`], where `kept` stays as it is and `going` is on its way there.
    fn offers(
        &self,
        free: &[&Chat],
        kept: &[&Chat],
        going: Option<&Chat>,
    ) -> Outcome<Vec<String>> {
        let roster = self.folder.store().reading().roster()?;
        let asked: Action = ASKED.parse()?;
        let going = going.map(|chat| (chat.session.to_owned(), asked.clone()));
        let offers = Offers {
            roster: &roster,
            waiting: vec![asked],
            free: free.iter().map(|chat| chat.session.to_owned()).collect(),
            going: &going.into_iter().collect(),
        };
        let keeps = |session: &str| Ok(kept.iter().any(|kept| kept.session == session));
        let next = offers.next(keeps)?;
        assert!(next.iter().all(|next| next.apart));
        Ok(next.into_iter().map(|next| next.session).collect())
    }

    /// The chat of `chat` goes on with [`ASKED`] in a conversation that knows nothing else.
    fn asks(&self, chat: &Chat) -> Outcome {
        self.next_of(chat, ASKED)?;
        self.set(|state| state.next.iter_mut().for_each(|next| next.apart = true));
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

/// Breaks: offer a question again while a chat has it; keep it with one that went on to a row, and nobody answers; or begin a
/// new conversation for the next one who answers.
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
