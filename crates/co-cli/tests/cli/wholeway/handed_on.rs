//! A piece of work that goes from member to member, with the daemon's own opener and mailroom behind each chat.

use co_core::{
    Left,
    PushRef,
    Stored,
    Summed,
};
use co_fixtures::tasks::linked;

use super::*;

/// Who writes to the piece.
const LEAD: &str = "local_manager";
/// Where the work of its second member stands.
const STANDS: &str =
    "branch `page` at 1a2b3c4, with 1 changed and not committed, in /work/peer/page";
/// The rows that its first two members go on with.
const NEXT: [&str; 2] = ["Wire", "Roof"];

/// The member `name` gives the row back.
fn back(name: &str) -> Left {
    Left {
        name: name.to_owned(),
        row: ROW.to_owned(),
        waits: Vec::new(),
        branch: None,
        done: String::new(),
        left: String::new(),
        tried: String::new(),
        known: String::new(),
        changes: String::new(),
        because: None,
        back: Some("another one goes on".to_owned()),
        handed_on: Stored::default(),
    }
}

/// `co` lets the row of the member `name` go, whose request was sent back while they are on the next piece.
fn sent_back(name: &str) -> Left {
    Left {
        back: None,
        because: Some(
            "is on the next piece while its reviewers ask for changes".to_owned(),
        ),
        left: "answer the changes".to_owned(),
        done: STANDS.to_owned(),
        branch: Some(PushRef {
            repo: pull(URL).repo,
            branch: "page".to_owned(),
        }),
        handed_on: [(pull(URL).into(), name.to_owned())]
            .into_iter()
            .collect::<BTreeMap<_, _>>()
            .into(),
        ..back(name)
    }
}

impl Way {
    /// The rows of the task stand in the plan with these holders.
    fn holds(&self, holders: [Option<&str>; 3]) -> Outcome {
        let mut plan = "| row | owner | state |\n|---|---|---|\n".to_owned();
        for (row, holder) in [ROW, NEXT[0], NEXT[1]].iter().zip(holders) {
            let owner = match holder {
                Some(name) => format!("{name} (took; was free (developer))"),
                None => "free (developer)".to_owned(),
            };
            plan.push_str(&format!("| **{row}. it** | {owner} | open |\n"));
        }
        let folder = &self.case.folder;
        fs::write(folder.root().join(&self.case.task).join("plan.md"), plan)?;
        Ok(())
    }

    /// `member` takes `row` at `time`, for which its chat leaves the conversation that it runs.
    fn takes(&self, (member, name): (&str, &str), row: &str, time: &str) -> Outcome {
        let Body::Taken(took) = takes(row) else {
            return Err("a take".into());
        };
        let took = Taken {
            member: member.to_owned(),
            name: name.to_owned(),
            leaves: Some(runs_of(member).to_owned()),
            ..*took
        };
        self.writes_as(member, time, took)
    }

    /// The lead writes `text` to whoever works on `piece`: an ask where it `asks`, else a notice.
    fn leads(&self, time: &str, piece: &Action, text: &str, asks: bool) -> Outcome {
        let sent = Sent {
            sender: LEAD.to_owned(),
            name: "dry-manager".to_owned(),
            notice: !asks,
            asks_back: asks,
            ..self.written(time, text)?.at_piece(piece)
        };
        self.case.room.add(vec![Record::Sent(sent)])?;
        Ok(())
    }
}

/// A piece goes through three members. Messages and a decision come while it lies stored; its second member reads them, leaves the
/// ask among them unanswered, sums the work up and hands it in; its request is sent back, and more comes before the third takes
/// it. Breaks: keep any of it from the third, where the second one's work stands and what the review found among it, also
/// beside a summary; bring it a message that the conversation has read; or name what waits twice.
#[test]
fn a_piece_handed_on_twice_brings_all_that_came_for_it_once() -> Outcome {
    let mut way = Way::open(false)?;
    way.case.hires(THIRD, "dry-third")?;
    way.begins(THIRD, "the third's own")?;
    way.duty.opens = Box::new(way.case.opens_with_asks()?);
    let piece: Action = format!("developer/work/{}/{ROW}", way.case.task).parse()?;
    let (dev, peer) = ("dry-developer", "dry-peer");
    let stored = way.stored(&piece)?;

    way.holds([Some(dev), None, None])?;
    way.writes("08:00", takes(ROW))?;
    way.writes("09:10", back(dev))?;
    way.holds([None, Some(dev), None])?;
    way.takes((DEV, dev), NEXT[0], "09:11")?;
    way.goes("09:12", None)?;
    assert!(fs::read_to_string(&stored)?.contains("the work"));
    way.leads("09:13", &piece, "The title is short.", false)?;
    way.leads("09:14", &piece, "Is the page wide?", true)?;
    way.case.decides("the page is blue", ROW)?;

    way.holds([Some(peer), Some(dev), None])?;
    way.takes((PEER, peer), ROW, "09:20")?;
    way.goes("09:21", None)?;
    let came = ["The title is short.", "Is the page wide?"];
    assert_eq!(way.unread_by(PEER)?, came);
    let [heard, ..] = way.hears_as(PEER)?;
    way.turn(PEER, "09:22", &heard)?;
    way.writes_as(PEER, "09:23", linked(URL))?;
    let its_row = PrRow {
        url: pull(URL).into(),
        row: ROW.to_owned(),
        beside: Vec::new(),
    };
    way.writes_as(PEER, "09:24", its_row)?;
    let changes = verdict_of("team-lead", Decision::Changes);
    way.writes_as("local_team-lead", "09:25", changes)?;
    way.writes_as("co-watch", "09:30", sent_back(peer))?;
    let summed = Summed {
        row: ROW.to_owned(),
        text: "The page is half done.".to_owned(),
    };
    way.writes_as(PEER, "09:30", summed)?;
    way.holds([None, Some(dev), Some(peer)])?;
    way.takes((PEER, peer), NEXT[1], "09:31")?;
    way.goes("09:32", None)?;
    let before = fs::read_to_string(&stored)?;
    way.leads("09:33", &piece, "The footer is gone.", false)?;
    way.case.decides("the page has a frame", ROW)?;

    way.holds([Some("dry-third"), Some(dev), Some(peer)])?;
    way.takes((THIRD, "dry-third"), ROW, "09:40")?;
    way.goes("09:41", None)?;
    let chat = fs::read_to_string(way.file(THIRD))?;
    let laid = chat.strip_prefix(&before).ok_or("its conversation")?;
    for waits in [
        "Is the page wide?",
        "⟪the page is blue⟫",
        "⟪the page has a frame⟫",
        STANDS,
        "Branch: page of ",
        "asks for changes in words",
        "The page is half done.",
    ] {
        assert_eq!(laid.matches(waits).count(), 1, "{waits}: {laid}");
    }
    assert_eq!(way.unread_by(THIRD)?, ["The footer is gone."]);
    assert!(
        !laid.contains("The footer is gone."),
        "it is read by itself"
    );
    assert!(
        !laid.contains("The title is short."),
        "it was read and asks nothing"
    );
    for read in ["the work", "The title is short."] {
        assert_eq!(chat.matches(read).count(), 1, "{read}");
    }
    assert_eq!(way.holding("the work")?, 1, "one conversation went along");
    way.hears_as(THIRD)?;
    assert_eq!(way.unread_by(THIRD)?, [""; 0]);
    Ok(())
}
