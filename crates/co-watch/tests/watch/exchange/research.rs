//! Which free chat goes to the questions of its role.

use super::*;
use co_watch::conversations::research::Offers;

const ASKED: &str = "developer/research/T-0001/Bell";

impl Case {
    /// The chats that `free` ones go on with at [`ASKED`], where `kept` stays as it is.
    fn offers(&self, free: &[&Chat], kept: Option<&Chat>) -> Outcome<Vec<Next>> {
        let roster = self.folder.store().reading().roster()?;
        let offers = Offers {
            roster: &roster,
            waiting: vec![ASKED.parse()?],
            free: free.iter().map(|chat| chat.session.to_owned()).collect(),
        };
        Ok(
            offers
                .next(|session| Ok(kept.is_some_and(|kept| kept.session == session)))?,
        )
    }
}

/// Breaks: send two chats to one question; send one that is at work or that something keeps; offer it again while a chat has it;
/// or keep it with a chat that went on to a row, and nobody answers. The next question goes on in the same conversation.
#[test]
fn a_free_chat_answers_in_a_conversation_of_its_own_and_another_goes_on_there() -> Outcome
{
    let mut case = Case::open()?;
    assert_eq!(case.offers(&[], None)?, []);
    let both = [&WORKER, &READER];
    let [next] = <[Next; 1]>::try_from(case.offers(&both, Some(&WORKER))?).expect("one");
    assert_eq!(next.session, READER.session);
    let [next] = <[Next; 1]>::try_from(case.offers(&both, Some(&READER))?).expect("one");
    assert_eq!(next.session, WORKER.session);

    case.next(ASKED)?;
    let tells = case.pass("2026-12-17T12:00:00Z")?;
    assert!(
        tells[0].text.contains("answer each with"),
        "{}",
        tells[0].text
    );
    assert_eq!(case.knows()?, [ASKED]);
    assert_eq!(case.offers(&both, None)?, [], "the worker has it");
    let (_, asked) = found(&case.file())?;

    case.next(BELL)?;
    case.pass("2026-12-17T13:00:00Z")?;
    let [next] = <[Next; 1]>::try_from(case.offers(&[&READER], None)?).expect("one");
    assert_eq!(next.session, READER.session);
    case.next_of(&READER, ASKED)?;
    case.pass("2026-12-17T14:00:00Z")?;
    let file = READER.transcript(&Home::at(case.home.path()));
    assert_eq!(found(&file)?.1, asked, "the conversation of the first one");
    assert_eq!(case.offers(&both, None)?, []);
    Ok(())
}
