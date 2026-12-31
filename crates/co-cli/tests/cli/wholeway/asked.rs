//! A question at a research, from its send to the chat that reads it there.

use co_messages::{
    answer::Answer as _,
    doubles::{
        NoSecret,
        OpenPrs,
        Unasked,
    },
    envelope::{
        AnsweredBy,
        Asking,
        Kind,
        Outgoing,
        SentTo,
    },
    send::Sending,
};
use co_watch::calls::CalledSends;

use super::*;

/// Who asks.
const LEAD: &str = "local_manager";

impl Way {
    /// What the lead is answered who asks `text` at `research`, and whether that rang for a free chat.
    fn asks(&self, research: &Action, text: &str) -> Outcome<(SentTo, bool)> {
        let takes = self.case.seat_takes()?;
        let (offers, news) = Bell::hung();
        let called = CalledSends {
            sending: Sending {
                room: takes.sends.room,
                staff: takes.sends.staff,
                secrets: Arc::new(NoSecret),
                settlements: Arc::new(OpenPrs),
                hearing: Arc::new(Unasked),
                clock: takes.sends.clock,
                settings: takes.sends.settings,
            },
            board: takes.board,
            news: takes.news,
            offers,
        };
        let asking = Asking {
            name: "dry-manager".parse()?,
            member: LEAD.parse()?,
            session: LEAD.parse()?,
        };
        let ask = Outgoing {
            address: research.to_string(),
            text: text.to_owned(),
            kind: Kind::Ask(AnsweredBy::Words),
            about: None,
        };
        let sent = called.answer(&asking, ask)?;
        // Without the bell a wait ends at once, by a ring that came or by none.
        drop(called);
        let mut news = news.taken().ok_or("the news")?;
        Ok((sent, news.wait().is_ok()))
    }
}

/// The author is at work on its row, and the peer rests at the question that it answered. Breaks: leave a question at a new
/// research to the next look of a duty that rests; tell its sender that nobody comes; keep the peer where nothing waits any
/// more; or bring the question to a chat that works.
#[test]
fn a_question_at_a_new_research_goes_to_who_rests_at_an_answered_one() -> Outcome {
    let mut way = Way::open(false)?;
    // The author's open request names no row, so one row alone may be done.
    let mut plan = "| row | owner | state |\n|---|---|---|\n".to_owned();
    for row in [ROW, "Roof"] {
        let taken = "dry-developer (took; was free (developer))";
        plan.push_str(&format!("| **{row}. it** | {taken} | open |\n"));
        way.writes("08:00", takes(row))?;
    }
    let task = way.case.folder.root().join(&way.case.task);
    fs::write(task.join("plan.md"), plan)?;
    let research = |name: &str| -> Outcome<Action> {
        Ok(format!("developer/research/{}/{name}", way.case.task).parse()?)
    };
    let (fees, wire) = (research("Fees")?, research("Wire")?);
    assert_eq!(way.unread_by(PEER)?, [""; 0], "who works on what is known");

    for (time, asked, text) in [
        ("09:10", &fees, "Which fee?"),
        ("09:20", &wire, "Which wire?"),
    ] {
        let (sent, rang) = way.asks(asked, text)?;
        assert!(rang && sent.to.is_empty(), "{asked}: {sent:?}");
        let comes: Vec<String> = sent.comes.iter().map(ToString::to_string).collect();
        assert_eq!(comes, ["dry-developer", "dry-peer"]);
        let tells = way.goes(time, None)?;
        let [tell] = &tells[..] else {
            return Err(format!("{tells:?}").into());
        };
        assert_eq!(tell.address, PEER);
        assert_eq!(way.case.roster()?.begun_for(PEER), Some(asked));
        assert_eq!(way.unread_by(PEER)?, [text]);
        let [heard, ..] = way.hears_as(PEER)?;
        way.turn(PEER, time, &heard)?;

        let answer = Sent {
            to: vec![LEAD.to_owned()],
            address: LEAD.to_owned(),
            answer: true,
            reply: Some(sent.id),
            ..way.written(time, "The first one.")?
        };
        way.case.room.add(vec![Record::Sent(answer)])?;
    }
    Ok(())
}
