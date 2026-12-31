//! A question at a research, from its send to the chat that reads it there.

use std::os::unix::fs::symlink;

use co_cli::cmd::daemon::questions::{
    Questions,
    TakeResearchRoute,
};
use co_core::daemon::{
    Caller,
    Handler as _,
    Reply,
    Route as _,
};
use co_messages::{
    answer::{
        Answer as _,
        Identify,
    },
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
use co_store::roster::Rest;
use co_watch::{
    calls::CalledSends,
    next::WaitingQuestions as _,
};
use serde_json::value::to_raw_value;

use super::*;
use crate::writes::{
    CALLER,
    Seat,
};

/// Who asks.
const LEAD: &str = "local_manager";

/// A caller of a member, from the conversation that its chat runs.
struct Own(&'static str);

impl Identify for Own {
    fn asking(&self, caller: &Caller) -> Result<Asking, Refusal> {
        Seat(Some(self.0)).asking(caller)
    }

    fn conversation(&self, _: &Caller, _: &Roster) -> Option<String> {
        Some(runs_of(self.0).to_owned())
    }
}

impl Way {
    /// The author is at work: its open request names no row, so one row alone may be done.
    fn has_rows(&self) -> Outcome {
        let mut plan = "| row | owner | state |\n|---|---|---|\n".to_owned();
        for row in [ROW, "Roof"] {
            let taken = "dry-developer (took; was free (developer))";
            plan.push_str(&format!("| **{row}. it** | {taken} | open |\n"));
            self.writes("08:00", takes(row))?;
        }
        let task = self.case.folder.root().join(&self.case.task);
        fs::write(task.join("plan.md"), plan)?;
        Ok(())
    }

    /// A command runs in the background of the chat of `member`, which rests.
    fn has_behind(&mut self, member: &str) -> Outcome {
        let process = Command::new("sh").args(["-c", "sleep 60 & wait"]).spawn()?;
        let pid = process.id();
        self.processes.push(Process(process));
        self.case.records(pid, (member, runs_of(member)), "idle")?;
        let kept = self.duty.home.cache("co/long-run").join(runs_of(member));
        fs::create_dir_all(&kept)?;
        let start = jiff::Timestamp::now();
        let command = format!(r#"{{"command":"pool","folder":"/w","start":"{start}"}}"#);
        fs::write(kept.join("toolu_1"), command)?;
        Ok(())
    }

    fn questions(&self, member: &'static str) -> Questions {
        Questions {
            looks: self.case.looks(),
            board: self.case.board.clone(),
            store: Arc::clone(self.case.folder.shared()),
            identify: Arc::new(Own(member)),
            exchanges: (self.duty.home.clone(), self.duty.id.clone()),
            build: self.duty.build.clone(),
        }
    }

    /// Why `member` does not take `research` on; none where it does.
    fn takes_on(
        &self,
        member: &'static str,
        research: &Action,
    ) -> Outcome<Option<String>> {
        let ask = to_raw_value(research)?;
        Ok(
            match self
                .questions(member)
                .handle(&CALLER, TakeResearchRoute::NAME, &ask)
            {
                Reply::Answer(_) => None,
                Reply::Refused(why) => Some(why),
            },
        )
    }

    /// What the lead is answered who asks `text` at `research`, and whether that rang for a free chat.
    fn asks(&self, research: &Action, text: &str) -> Outcome<(SentTo, bool)> {
        self.asks_as(("dry-manager", LEAD), research, text)
    }

    /// The same of the member `name` with this `session`.
    fn asks_as(
        &self,
        (name, session): (&str, &str),
        research: &Action,
        text: &str,
    ) -> Outcome<(SentTo, bool)> {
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
            name: name.parse()?,
            member: session.parse()?,
            session: session.parse()?,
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
    way.has_rows()?;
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

/// The author is at work on its row, and a command runs behind the chat of each other member. Breaks: leave the question to the end
/// of those commands with nobody told; have it name a command that takes nothing on; give it to two, or to a member with a row; or
/// lose what is asked at one question once the member takes on another.
#[test]
fn a_question_reaches_a_member_whose_chat_a_command_keeps() -> Outcome {
    let mut way = Way::open(false)?;
    way.has_rows()?;
    way.case.hires(THIRD, "dry-third")?;
    way.begins(THIRD, "the third's own")?;
    for member in [PEER, THIRD] {
        way.has_behind(member)?;
    }
    let research = |name: &str| -> Outcome<Action> {
        Ok(format!("developer/research/{}/{name}", way.case.task).parse()?)
    };
    let (fees, wire) = (research("Fees")?, research("Wire")?);
    assert_eq!(way.unread_by(PEER)?, [""; 0], "who works on what is known");
    assert!(way.takes_on(PEER, &fees)?.is_some(), "nothing waits there");

    way.asks(&fees, "Which fee?")?;
    let tells = way.goes("09:10", None)?;
    let [tell] = &tells[..] else {
        return Err(format!("{tells:?}").into());
    };
    assert_eq!(tell.address, PEER);
    assert!(
        tell.text.contains(&format!("`co take {fees}`")),
        "{}",
        tell.text
    );
    for (member, waits) in [(DEV, false), (PEER, true), (THIRD, true)] {
        let named = way.questions(member).unanswered(member)?;
        assert_eq!(named.contains(&fees), waits, "{member}: {named:?}");
    }
    assert!(way.takes_on(DEV, &fees)?.is_some(), "it has a row");
    assert_eq!(way.takes_on(PEER, &fees)?, None);
    assert_eq!(way.unread_by(PEER)?, ["Which fee?"]);
    assert!(way.takes_on(THIRD, &fees)?.is_some(), "the peer has it");
    assert_eq!(way.questions(THIRD).unanswered(THIRD)?, []);

    way.asks(&wire, "Which wire?")?;
    let tells = way.goes("09:20", None)?;
    let to: Vec<&str> = tells.iter().map(|tell| &*tell.address).collect();
    assert_eq!(to, [THIRD], "the peer still owes an answer");
    assert_eq!(way.takes_on(THIRD, &wire)?, None);
    assert_eq!(way.unread_by(THIRD)?, ["Which wire?"]);
    assert_eq!(way.unread_by(PEER)?, ["Which fee?"]);
    Ok(())
}

/// The peer's chat is on its way to the question: its process has ended, and the staff log does not say so yet. Break: name the
/// question to another member meanwhile, or let that one take it on, and two answer it.
#[test]
fn a_question_that_a_chat_is_on_its_way_to_is_nobody_else_s() -> Outcome {
    let mut way = Way::open(false)?;
    way.has_rows()?;
    way.case.hires(THIRD, "dry-third")?;
    way.begins(THIRD, "the third's own")?;
    let fees: Action = format!("developer/research/{}/Fees", way.case.task).parse()?;
    assert_eq!(way.unread_by(PEER)?, [""; 0], "who works on what is known");
    way.asks(&fees, "Which fee?")?;
    assert_eq!(
        way.questions(THIRD).unanswered(THIRD)?,
        slice::from_ref(&fees)
    );

    way.duty.chats.stop().left = Some(usize::MAX);
    way.duty
        .pass(&mut way.told.clone(), at("09:10")?.into())
        .ok();
    assert!(way.duty.chats.stop().stopped, "no process ended");
    way.duty.chats.stop().left = None;
    assert_eq!(way.case.roster()?.begun_for(PEER), None);
    assert_eq!(way.questions(THIRD).unanswered(THIRD)?, []);
    assert!(
        way.takes_on(THIRD, &fees)?.is_some(),
        "the peer's chat comes"
    );

    let tells = way.goes("09:11", None)?;
    let to: Vec<&str> = tells.iter().map(|tell| &*tell.address).collect();
    assert_eq!(to, [PEER]);
    assert_eq!(way.unread_by(PEER)?, ["Which fee?"]);
    Ok(())
}

/// Breaks: let who asks take its own question, which waits there for its asker; keep it from the only one of the role; read the
/// moves of the chats where no question waits; or take a move that ended since the folder was listed for one that does not read.
#[test]
fn who_asks_leaves_the_question_to_the_others_of_the_role() -> Outcome {
    let mut way = Way::open(false)?;
    way.has_rows()?;
    way.case.hires(THIRD, "dry-third")?;
    way.begins(THIRD, "the third's own")?;
    let fees: Action = format!("developer/research/{}/Fees", way.case.task).parse()?;
    assert_eq!(way.unread_by(PEER)?, [""; 0], "who works on what is known");

    let (home, id) = (&way.duty.home, &way.duty.id);
    let stored = Conversations::of(home, id, &way.duty.build)?.stored(&fees);
    let all = stored.ancestors().nth(4).ok_or("the store's folder")?;
    let moves = all.join(".moves");
    fs::create_dir_all(&moves)?;
    let broken = moves.join("local_gone.json");
    fs::write(&broken, "{")?;
    assert_eq!(way.questions(THIRD).unanswered(THIRD)?, [], "nothing waits");
    way.asks_as(("dry-peer", PEER), &fees, "Which fee?")?;
    assert!(way.questions(THIRD).unanswered(THIRD).is_err());
    assert_eq!(way.questions(PEER).unanswered(PEER)?, [], "it asks");
    fs::remove_file(&broken)?;
    symlink("nowhere", &broken)?;
    assert_eq!(
        way.questions(THIRD).unanswered(THIRD)?,
        slice::from_ref(&fees)
    );

    let why = way.takes_on(PEER, &fees)?.ok_or("its own question")?;
    assert!(why.contains("you ask at"), "{why}");
    assert_eq!(way.takes_on(THIRD, &fees)?, None);
    Ok(())
}

/// The author rests, and nobody wrote down which conversation the third runs. Breaks: name the question to its asker nowhere, though
/// the exchange would bring it there; or have it wait for one that cannot come.
#[test]
fn who_asks_answers_where_no_other_of_the_role_comes() -> Outcome {
    let way = Way::open(false)?;
    way.case.logs(Change::Hired {
        at: jiff::Timestamp::now().into(),
        session: THIRD.to_owned(),
        name: "dry-third".to_owned(),
        role: "developer".to_owned(),
        harness: "claude".to_owned(),
    })?;
    let fees: Action = format!("developer/research/{}/Fees", way.case.task).parse()?;
    assert_eq!(way.unread_by(PEER)?, [""; 0], "who works on what is known");
    way.asks_as(("dry-peer", PEER), &fees, "Which fee?")?;
    assert_eq!(
        way.questions(PEER).unanswered(PEER)?,
        [],
        "the author comes"
    );
    way.case.logs(Change::Rest(Rest {
        at: jiff::Timestamp::now().into(),
        name: "dry-developer".to_owned(),
        by: LEAD.to_owned(),
        why: "the night".to_owned(),
        size: None,
    }))?;
    assert_eq!(
        way.questions(PEER).unanswered(PEER)?,
        slice::from_ref(&fees)
    );
    assert_eq!(way.takes_on(PEER, &fees)?, None);
    Ok(())
}
