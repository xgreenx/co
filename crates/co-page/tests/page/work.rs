//! `page.work` of a row: whose conversation it tells, and each look that has to pass before a line of it leaves.

use std::fs;

use co_core::{
    Body,
    Refusal,
    WATCHER,
};
use co_page::work::{
    Ask,
    Chat,
    Doing,
    Lie,
    OfRow,
    Shown,
    Stands,
    Why,
    Work,
};
use co_store::roster::Change;

use crate::{
    day::{
        HIDDEN,
        at,
        taken,
        verdict,
    },
    review::{
        Desk,
        SECRET,
    },
};

const DEV: &str = "local_dev";
const ROW: &str = "developer/work/T-0001/Menu";
/// The second at which dev-1 took the row.
const TOOK: u32 = 100;
/// That at which its conversation began.
const BEGAN: u32 = 1;

/// dev-1 works on the row Menu of T-0001, in a conversation that was begun for it. Nobody took Door; Prices of T-0004 is hidden.
trait Row: Sized {
    fn of_row() -> Self;
    fn plan(&self, task: &str, rows: &str);
    fn row(&self, row: &str) -> Result<Work, Refusal>;
    fn work(&self) -> Work;
    fn chat(&self) -> Chat;
}

impl Row for Desk {
    fn of_row() -> Desk {
        let desk = Desk::open();
        desk.plan(
            "T-0001",
            "| **Menu**. the menu | dev-1 (took; was free (developer)) | open |\n| **Door**. the door | free (developer) | open |\n",
        );
        desk.plan("T-0004", "| **Prices**. all | dev-1 | open |\n");
        desk.page.log("T-0001", TOOK, DEV, taken("Menu"));
        desk.runs(DEV, &[ROW]);
        desk
    }

    fn plan(&self, task: &str, rows: &str) {
        let file = self.page.home.path().join("tasks").join(task);
        let plan = format!("| subtask | owner | state |\n|---|---|---|\n{rows}");
        fs::write(file.join("plan.md"), plan).expect("a plan");
    }

    fn row(&self, row: &str) -> Result<Work, Refusal> {
        self.asks(Ask::Row(OfRow {
            row: row.parse().expect("a row"),
        }))
    }

    fn work(&self) -> Work {
        self.row("T-0001/Menu").expect("an answer")
    }

    fn chat(&self) -> Chat {
        match self.work() {
            Work::Chat(chat) => chat,
            other => panic!("no chat: {other:?}"),
        }
    }
}

/// Breaks: leave the words at the row out, tell those of a message about other work, repeat the owner's comment, or show a key.
#[test]
fn the_work_on_a_row_is_what_was_asked_and_what_was_done() {
    let desk = Desk::of_row();
    desk.says(TOOK + 1, "I begin.");
    desk.sends(TOOK + 2, "dev-2", "Which colour?", |sent| {
        (sent.to, sent.address) = (vec![ROW.into(), DEV.into()], ROW.into());
    });
    desk.sends(TOOK + 3, "dev-2", "How is the map?", |sent| {
        sent.to = vec![DEV.into()];
    });
    desk.sends(TOOK + 4, "W-0001", "Make it blue.", |sent| {
        sent.name = "the owner".into();
        (sent.to, sent.address) = (vec![ROW.into(), DEV.into()], ROW.into());
    });
    desk.did(
        TOOK + 5,
        r#"{"type":"tool_use","name":"Bash","input":{"command":"cat key","description":"Look"}}"#,
    );
    desk.says(TOOK + 6, SECRET);

    let chat = desk.chat();
    assert_eq!(chat.who, "dev-1");
    assert_eq!(chat.stands, Stands::Runs(at(BEGAN)));
    assert_eq!(chat.since, Some(at(BEGAN)));
    let told: Vec<Doing> = chat.lines.into_iter().map(|line| line.what).collect();
    let asked = |text: Option<&str>| Doing::Asked {
        by: desk.shown("dev-2"),
        text: text.map(|text| desk.shown(text)),
    };
    assert_eq!(
        told,
        [
            desk.said("I begin."),
            asked(Some("Which colour?")),
            asked(None),
            Doing::Ran {
                text: Some(desk.shown("Look"))
            },
            Doing::Said { text: Shown::Held },
        ]
    );
}

/// Breaks: say of a row that nobody took, that ended or that is hidden what holds of another; or tell a page that a hidden row, or
/// one that is not there, is either.
#[test]
fn a_row_without_work_to_show_says_which() {
    let desk = Desk::of_row();
    let row = |row: &str| desk.row(row).expect("an answer");
    assert_eq!(row("T-0001/Door"), Work::Nobody);
    for hidden in ["T-0004/Prices", "T-0008/Till", "T-0001/Gone", "T-0099/Any"] {
        assert_eq!(row(hidden), Work::NotShown(Why::Hidden), "{hidden}");
    }
    desk.plan("T-0001", "| **Menu**. the menu | dev-1 | done |\n");
    assert_eq!(row("T-0001/Menu"), Work::Over);
}

/// Break: show the one conversation of a lead, or look for a transcript of another program's member.
#[test]
fn a_lead_and_a_member_of_another_program_are_not_shown() {
    for (role, harness, why) in [
        ("team-lead", "claude", Some(Why::Lead)),
        ("developer", "codex", Some(Why::Elsewhere)),
        ("developer", "claude", None),
    ] {
        let desk = Desk::of_row();
        desk.logs(Change::Hired {
            at: at(BEGAN),
            session: DEV.into(),
            name: "dev-1".into(),
            role: role.into(),
            harness: harness.into(),
        });
        let mut body = taken("Menu");
        if let Body::Taken(taken) = &mut body {
            taken.role = role.into();
        }
        desk.page.log("T-0001", TOOK + 1, DEV, body);
        let work = desk.work();
        match why {
            Some(why) => assert_eq!(work, Work::NotShown(why), "{role} in {harness}"),
            None => assert!(matches!(work, Work::Chat(_)), "{work:?}"),
        }
    }
}

/// Break: show a conversation that took up another piece, a hidden one too, or one that nobody says was begun for this one.
#[test]
fn a_conversation_of_two_pieces_is_not_shown() {
    for actions in [
        &[ROW, "developer/work/T-0004/Prices"][..],
        &[ROW, "developer/research/T-0001/Fees"],
        &["developer/work/T-0001/Door"],
    ] {
        let desk = Desk::of_row();
        desk.says(TOOK + 1, "I begin.");
        desk.runs(DEV, actions);
        assert_eq!(desk.work(), Work::NotShown(Why::Several), "{actions:?}");
    }
}

/// Breaks: tell a line of a conversation that lies where another one did as the read began, or that is on its way then.
#[test]
fn an_exchange_during_the_read_gives_no_line() {
    let desk = Desk::of_row();
    desk.says(TOOK + 1, "I begin.");
    let lain = |inode, runs| desk.found.lain((inode, Some(at(BEGAN))), DEV, runs);
    let moving = "it is on its way; ask again";
    for looks in [
        vec![Ok(lain(1, true)), Ok(lain(2, true))],
        vec![Ok(lain(1, true)), Ok(lain(1, false))],
        vec![Ok(lain(1, true)), Ok(Lie::Gone)],
        vec![Ok(lain(1, true)), Err(moving)],
        vec![Err(moving), Ok(lain(1, true))],
    ] {
        desk.finds(looks.clone());
        let refused = desk.row("T-0001/Menu").expect_err("it moved").to_string();
        assert!(refused.contains("ask again"), "{looks:?}: {refused}");
    }
    desk.finds(vec![Ok(lain(1, true))]);
    assert_eq!(desk.chat().lines.len(), 1);
}

/// Break: call a conversation that rests one that runs, or tell messages that reached its member elsewhere since.
#[test]
fn a_conversation_that_rests_says_since_when() {
    let desk = Desk::of_row();
    desk.says(TOOK + 1, "I begin.");
    desk.finds(vec![Ok(desk.found.lain((1, Some(at(BEGAN))), DEV, false))]);
    desk.sends(TOOK + 9, "dev-2", "How is the map?", |sent| {
        sent.to = vec![DEV.into()];
    });
    let chat = desk.chat();
    assert_eq!(chat.stands, Stands::Rests(Some(at(TOOK + 1))));
    assert_eq!(chat.lines.len(), 1);
}

/// dev-1 writes in a hidden task while it has the row, and rev-1 takes the row on with its conversation. Breaks: look at whoever has it
/// now alone, count what was written before the take or after the row went on, or forget it once the conversation rests.
#[test]
fn hidden_work_of_anybody_who_had_the_row_hides_it() {
    for (second, shown) in [(TOOK - 1, true), (TOOK + 1, false), (TOOK + 6, true)] {
        for runs in [true, false] {
            let desk = Desk::of_row();
            let mut next = taken("Menu");
            if let Body::Taken(next) = &mut next {
                (next.member, next.name) = ("local_rev".into(), "rev-1".into());
            }
            desk.page.log("T-0001", TOOK + 5, "local_rev", next);
            desk.page.log("T-0008", second, DEV, verdict(HIDDEN).into());
            desk.finds(vec![Ok(desk.found.lain(
                (1, Some(at(BEGAN))),
                "local_rev",
                runs,
            ))]);
            let work = desk.work();
            let case = format!("at {second}, runs: {runs}: {work:?}");
            match work {
                Work::Chat(chat) => {
                    assert!(shown, "{case}");
                    assert_eq!(chat.who, "rev-1");
                }
                other => {
                    assert!(!shown, "{case}");
                    assert_eq!(other, Work::NotShown(Why::Hidden));
                }
            }
        }
    }
}

/// The ask came before the take, and the chat carried it into the new conversation. Breaks: look at the messages since the take
/// alone, or at those at the row alone.
#[test]
fn a_hidden_ask_that_its_member_had_in_hand_hides_the_row() {
    for (second, by, notice, shown) in [
        (TOOK - 50, "dev-2", false, false),
        (TOOK + 1, WATCHER, false, false),
        (TOOK + 1, WATCHER, true, true),
    ] {
        let desk = Desk::of_row();
        let text = format!("Please read {HIDDEN}.");
        desk.sends(second, by, &text, |sent| {
            (sent.to, sent.notice) = (vec![DEV.into()], notice);
        });
        let work = desk.work();
        assert_eq!(matches!(work, Work::Chat(_)), shown, "{second}: {work:?}");
    }
}

/// A page names its piece by plain fields, and the answer comes to it through JSON twice. Breaks: take a row for a review, or both at
/// once; or lose whether a conversation rests, one without a line too.
#[test]
fn a_question_and_its_answer_read_back() {
    let ask = |fields: &str| serde_json::from_str::<Ask>(fields);
    let row = ask(r#"{"row":"T-0001/Menu"}"#).expect("a row");
    assert!(matches!(row, Ask::Row(_)), "{row:?}");
    let review = r#"{"change":"https://github.com/acme/shop/pull/9","reader":"rev-1"}"#;
    let review = ask(review).expect("a review");
    assert!(matches!(review, Ask::Review(_)), "{review:?}");
    for unfit in [
        "{}",
        r#"{"row":"Menu"}"#,
        r#"{"reader":"rev-1"}"#,
        r#"{"row":"T-0001/Menu","reader":"rev-1"}"#,
    ] {
        ask(unfit).expect_err(unfit);
    }

    let desk = Desk::of_row();
    for stands in [
        Stands::Runs(at(BEGAN)),
        Stands::Rests(Some(at(TOOK))),
        Stands::Rests(None),
    ] {
        let work = Work::Chat(Chat {
            stands,
            ..desk.chat()
        });
        let text = serde_json::to_string(&work).expect("a text");
        let read: Work = serde_json::from_str(&text).expect("an answer");
        assert_eq!(read, work, "{text}");
    }
}
