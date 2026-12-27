//! The stop hook's look at what a reply asks of the owner, with an `sh` script standing in for the judge's claude and a
//! scripted daemon for the owner's list.

use std::{
    collections::BTreeMap,
    error::Error,
    fs,
    slice,
};

use crate::msg::Scripted;
use co_cli::cmd::hook::{
    lines::Lines,
    unlisted::{
        FILE,
        Outcome,
        Unjudged,
        Unlisted,
        Went,
    },
};
use co_core::{
    Build,
    Env,
    Home,
    MANAGER,
    TEAM_LEAD,
};
use co_fixtures::Program;
use co_messages::{
    awaited::Item,
    question::Mine,
};
use tempfile::TempDir;

/// The conversation the replies end the turns of.
const CONVERSATION: &str = "0f1e2d3c-1111-4222-8333-444455556666";
/// What the reply asks of the owner.
const ASKED: &str = "Which of the two should deliver, the mill or the farm?";

/// A member's home, and a build folder that says whose turns are held.
struct Desk {
    root: TempDir,
}

impl Desk {
    /// The desk of a member of `role`, where managers and team leads are held.
    fn of(role: &str) -> Result<Desk, Box<dyn Error>> {
        let root = tempfile::tempdir()?;
        fs::write(
            root.path().join(FILE),
            format!("holds = [\"{MANAGER}\", \"{TEAM_LEAD}\"]\n"),
        )?;
        root.path()
            .join("claude")
            .script("#!/bin/sh\ncat > \"$HOME/stdin\"\ncat \"$HOME/printed\"\n")?;
        let desk = Desk { root };
        Lines::of(&desk.home()).renew(CONVERSATION, Some(role))?;
        Ok(desk)
    }

    fn home(&self) -> Home {
        Home::at(self.root.path())
    }

    fn unlisted(&self, reply: &str) -> Result<Option<Unlisted>, Box<dyn Error>> {
        let build = Build::at(self.root.path());
        Ok(Unlisted::of(
            &build,
            self.home(),
            CONVERSATION.parse()?,
            reply.to_owned(),
        )?)
    }

    /// How a turn that ends with `reply` goes where the judge prints `answer`.
    fn ends(&self, reply: &str, answer: &str) -> Result<Outcome, Box<dyn Error>> {
        let printed = format!(
            r#"{{"type":"result","is_error":false,"result":"{answer}","total_cost_usd":0.01}}"#
        );
        fs::write(self.root.path().join("printed"), printed)?;
        Ok(self.judged(reply, &[])??)
    }

    /// The look at `reply`, by a member that has asked `mine`.
    fn judged(
        &self,
        reply: &str,
        mine: &[Mine],
    ) -> Result<Result<Outcome, Unjudged>, Box<dyn Error>> {
        self.judged_over(&[], reply, mine)
    }

    /// The same over the owner's list `items`.
    fn judged_over(
        &self,
        items: &[Item],
        reply: &str,
        mine: &[Mine],
    ) -> Result<Result<Outcome, Unjudged>, Box<dyn Error>> {
        let daemon = Scripted::new().then(&items).then(&mine);
        let path = format!("{}:/bin:/usr/bin", self.root.path().display());
        let env = Env(BTreeMap::from([
            ("HOME".into(), self.root.path().into()),
            ("PATH".into(), path.into()),
        ]));
        let unlisted = self.unlisted(reply)?.ok_or("a manager is held")?;
        Ok(unlisted.judged(&daemon, &env, &self.root.path().join("room")))
    }
}

/// A compaction between two replies changes nothing. Break: forget what the turn was held on; the judge reads "Noted." alone and the question is lost.
#[test]
fn a_question_holds_the_turn_until_the_list_covers_it_and_a_short_reply_does_not_end_it()
-> Result<(), Box<dyn Error>> {
    let desk = Desk::of(MANAGER)?;
    let ask = format!("ASK: {ASKED}");

    let held = desk.ends(&format!("The page is live. {ASKED}"), &ask)?;
    assert_eq!(
        (held.went, held.sentences),
        (Went::Held, vec![ASKED.to_owned()])
    );

    Lines::of(&desk.home()).renew(CONVERSATION, Some(MANAGER))?;
    let still = desk.ends("Noted.", &ask)?;
    assert_eq!(
        (still.went, still.sentences),
        (Went::Held, vec![ASKED.to_owned()])
    );
    let read = fs::read_to_string(desk.root.path().join("stdin"))?;
    assert!(
        read.contains(&format!("<reply>\n{ASKED}\nNoted.\n</reply>")),
        "{read}"
    );

    let ended = desk.ends("It stands on your list as 12.", "NONE")?;
    assert_eq!((ended.went, ended.sentences), (Went::Ended, Vec::new()));
    Ok(())
}

/// A wrong stop never traps the turn. Break: judge the same reply again.
#[test]
fn the_same_reply_again_ends_the_turn_and_asks_no_judge() -> Result<(), Box<dyn Error>> {
    let desk = Desk::of(MANAGER)?;
    let ask = format!("ASK: {ASKED}");
    assert_eq!(desk.ends(ASKED, &ask)?.went, Went::Held);

    let again = desk.ends(ASKED, &ask)?;
    assert_eq!((again.went, again.spent), (Went::Repeated, None));

    let next = desk.ends("All is done.", "NONE")?;
    assert_eq!(next.went, Went::Ended);
    let read = fs::read_to_string(desk.root.path().join("stdin"))?;
    assert!(!read.contains(ASKED), "{read}");
    Ok(())
}

/// Breaks: count no holds, and a manager who words each reply anew is held for good; or count on after the end, and the
/// next question holds nobody.
#[test]
fn a_question_that_stays_off_the_list_holds_three_replies_in_a_row()
-> Result<(), Box<dyn Error>> {
    let desk = Desk::of(MANAGER)?;
    let ask = format!("ASK: {ASKED}");
    for reply in [ASKED, "Two.", "Three."] {
        assert_eq!(desk.ends(reply, &ask)?.went, Went::Held, "{reply}");
    }
    let fourth = desk.ends("Four.", &ask)?;
    assert_eq!(
        (fourth.went, fourth.sentences),
        (Went::Repeated, vec![ASKED.to_owned()])
    );
    assert_eq!(desk.ends(ASKED, &ask)?.went, Went::Held);
    Ok(())
}

/// Breaks: leave the lead's own questions out of what the judge reads, or tell a lead to put it on the list, which is a
/// manager's alone.
#[test]
fn a_lead_is_told_to_ask_and_what_it_asked_counts_as_listed() -> Result<(), Box<dyn Error>>
{
    let desk = Desk::of(TEAM_LEAD)?;
    let held = desk.ends(ASKED, &format!("ASK: {ASKED}"))?;
    let unlisted = desk.unlisted(ASKED)?.ok_or("a lead is held")?;
    let told = unlisted
        .goes_on(held.went, &held.sentences, &held.listed)
        .ok_or("the turn goes on")?;
    assert!(told.contains(&format!("> {ASKED}\n")), "{told}");
    assert!(
        told.contains("`co ask <task>") && !told.contains("co wait add"),
        "{told}"
    );

    let asked = Mine {
        id: "Q-0007".parse()?,
        what: ASKED.to_owned(),
    };
    fs::write(
        desk.root.path().join("printed"),
        r#"{"type":"result","is_error":false,"result":"NONE","total_cost_usd":0.01}"#,
    )?;
    assert_eq!(desk.judged("I asked it.", &[asked])??.went, Went::Ended);
    let read = fs::read_to_string(desk.root.path().join("stdin"))?;
    assert!(
        read.contains(&format!("<list>\nQ-0007: {ASKED}\n</list>")),
        "{read}"
    );
    Ok(())
}

/// Breaks: hand the judge an item's title alone; hold the turn for what an item covers; or tell its member of that
/// without its number.
#[test]
fn a_question_that_an_item_asks_already_holds_nobody_and_is_named()
-> Result<(), Box<dyn Error>> {
    let desk = Desk::of(MANAGER)?;
    let item: Item = serde_json::from_str(
        r#"{"n":201,"what":"Order the queue","recommend":"yes","since":"2026-12-17T10:00:00+00:00","details":{
            "task":"T-0001","step":"The first ten are live.","why":"Ten wait.","act":["Say which row starts next"],
            "because":"It is short.","choices":[],"takes":"a minute","undo":"by a word"}}"#,
    )?;
    let print = |answer: &str| {
        let printed = format!(
            r#"{{"type":"result","is_error":false,"result":"{answer}","total_cost_usd":0.01}}"#
        );
        fs::write(desk.root.path().join("printed"), printed)
    };
    let next = "Nothing starts until you say so.";
    print(&format!("ON 201: {next}"))?;
    let ended = desk.judged_over(slice::from_ref(&item), next, &[])??;
    let listed = vec![("201".to_owned(), next.to_owned())];
    assert_eq!((ended.went, &ended.listed), (Went::Ended, &listed));
    let read = fs::read_to_string(desk.root.path().join("stdin"))?;
    let line = "201: Order the queue | task: T-0001 | stands: The first ten are live. | the owner does: Say which row starts next\n";
    assert!(read.contains(line), "{read}");

    let both = format!("{next} {ASKED}");
    print(&format!("ON 201: {next}\\nASK: {ASKED}"))?;
    let held = desk.judged_over(&[item], &both, &[])??;
    let unlisted = desk.unlisted(&both)?.ok_or("a manager is held")?;
    let told = unlisted
        .goes_on(held.went, &held.sentences, &held.listed)
        .ok_or("the turn goes on")?;
    assert!(
        told.contains(&format!("Not this, which item 201 asks already: {next}\n")),
        "{told}"
    );
    Ok(())
}

#[test]
fn a_judge_that_fails_holds_nobody() -> Result<(), Box<dyn Error>> {
    let desk = Desk::of(MANAGER)?;
    fs::write(desk.root.path().join("printed"), "no result")?;

    assert!(matches!(desk.judged(ASKED, &[])?, Err(Unjudged::Judge(_))));
    Ok(())
}

/// Break: hold every role.
#[test]
fn only_a_role_the_table_names_is_held() -> Result<(), Box<dyn Error>> {
    assert!(Desk::of(MANAGER)?.unlisted(ASKED)?.is_some());
    assert!(Desk::of("developer")?.unlisted(ASKED)?.is_none());
    let desk = Desk::of(MANAGER)?;
    fs::remove_file(desk.root.path().join(FILE))?;
    assert!(desk.unlisted(ASKED)?.is_none());
    Ok(())
}
