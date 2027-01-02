//! `page.work` of a row: whose conversation it tells, and each look that has to pass before a line of it leaves.

use std::fs;

use co_core::{
    Body,
    Left,
    Refusal,
    Stored,
    WATCHER,
};
use co_messages::messages::mailroom::Runners;
use co_page::work::{
    Ask,
    Chat,
    Doing,
    Lain,
    Lie,
    OfRow,
    Shown,
    Stands,
    Why,
    Work,
};
use co_store::{
    action::Action,
    roster::{
        Change,
        Lent,
    },
};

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

fn action() -> Action {
    ROW.parse().expect("an action")
}

/// `lie`, where the chat that runs the conversation does so since `second`.
fn since(lie: Lie, second: u32) -> Lie {
    match lie {
        Lie::Here(lain) => Lie::Here(Lain {
            runs: lain.runs.map(|_| at(second)),
            ..lain
        }),
        other => other,
    }
}

/// dev-1 works on the row Menu of T-0001, in a conversation that was begun for it. Nobody took Door; Prices of T-0004 is hidden.
trait Row: Sized {
    fn of_row() -> Self;
    /// `member` takes the row as `name`.
    fn takes(&self, second: u32, member: &str, name: &str);
    /// Whoever has the row gives it back.
    fn returns(&self, second: u32, member: &str);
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

    fn takes(&self, second: u32, member: &str, name: &str) {
        let mut next = taken("Menu");
        if let Body::Taken(next) = &mut next {
            (next.member, next.name) = (member.into(), name.into());
        }
        self.page.log("T-0001", second, member, next);
    }

    fn returns(&self, second: u32, member: &str) {
        let back = Left {
            name: "dev-1".into(),
            row: "Menu".into(),
            waits: Vec::new(),
            branch: None,
            done: "the head".into(),
            left: "the rest".into(),
            tried: String::new(),
            known: String::new(),
            changes: String::new(),
            because: None,
            back: Some("not mine".into()),
            handed_on: Stored::default(),
        };
        self.page.log("T-0001", second, member, back.into());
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
        *sent = sent.clone().at_piece(&action());
    });
    desk.sends(TOOK + 3, "dev-2", "How is the map?", |sent| {
        sent.to = vec![DEV.into()];
    });
    desk.sends(TOOK + 4, "W-0001", "Make it blue.", |sent| {
        *sent = sent.clone().at_piece(&action());
        sent.name = "the owner".into();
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
        // What the take calls it is from before that.
        desk.takes(TOOK + 1, DEV, "dev-1");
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
            desk.takes(TOOK + 5, "local_rev", "rev-1");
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

/// A message at the row has the row's key alone in `to`, whoever works there. Breaks: look for the names of members alone; leave out
/// what waited at the row before the take, however long, and what the work before this conversation never read, or count what that
/// read; or count a notice.
#[test]
fn what_lies_at_the_row_counts_from_before_the_take() {
    const DAY: u32 = 24 * 3600;
    let hidden = format!("Please read {HIDDEN}.");
    for (second, text, notice, read, told) in [
        (TOOK + 11, "Which colour?", false, false, Some(1)),
        (TOOK + DAY + 50, "Which colour?", false, false, Some(1)),
        (TOOK + 2, "Which colour?", false, true, Some(0)),
        (TOOK + 2, "Which colour?", false, false, Some(1)),
        (TOOK + 11, &*hidden, false, false, None),
        (TOOK + DAY + 50, &*hidden, false, false, None),
        (TOOK + DAY + 50, &*hidden, true, false, Some(1)),
        (TOOK + 2, &*hidden, false, true, Some(0)),
        (TOOK + 2, &*hidden, false, false, None),
    ] {
        for runs in [true, false] {
            let desk = Desk::of_row();
            // dev-1 gave it back, and dev-2 took it two days later, in another conversation.
            let took = TOOK + 2 * DAY;
            desk.returns(TOOK + 5, DEV);
            desk.takes(took, "local_two", "dev-2");
            let id = desk.sends(second, "dev-3", text, |sent| {
                *sent = sent.clone().at_piece(&action());
                sent.notice = notice;
            });
            if read {
                let mut runners = Runners::default();
                runners.runs(action(), DEV);
                desk.works.room.run(runners, None);
                let marked = desk.works.room.mark_read(DEV, &[id], at(TOOK + 3));
                assert_eq!(marked.expect("a mark"), [id]);
            }
            let lain = desk.found.lain((1, Some(at(took + 1))), "local_two", runs);
            desk.finds(vec![Ok(lain)]);
            let case = format!(
                "{text} at {second}, notice: {notice}, read: {read}, runs: {runs}"
            );
            match (desk.work(), told) {
                (Work::Chat(chat), Some(told)) => {
                    assert_eq!(chat.lines.len(), told, "{case}");
                }
                (work, None) => assert_eq!(work, Work::NotShown(Why::Hidden), "{case}"),
                (work, _) => panic!("{case}: {work:?}"),
            }
        }
    }
}

/// Break: show the conversation of a row that its member gave back, in which it may work on anything else; or call one that was just
/// taken a conversation of several pieces.
#[test]
fn a_row_that_nobody_works_on_has_no_chat() {
    let desk = Desk::of_row();
    desk.says(TOOK + 1, "I begin.");
    desk.finds(vec![Ok(Lie::Nowhere)]);
    assert_eq!(desk.work(), Work::Nobody);
    desk.finds(Vec::new());
    desk.chat();
    desk.returns(TOOK + 2, DEV);
    assert_eq!(desk.work(), Work::Nobody);
}

/// dev-1 gave the row back and wrote in a hidden task, while its chat still ran the conversation, which rev-1 goes on with. Break:
/// count hidden work, or an ask for it, up to the return alone.
#[test]
fn hidden_work_after_the_return_counts_while_the_conversation_goes_on() {
    let work = |last, asked, runs| {
        let desk = Desk::of_row();
        desk.returns(TOOK + 5, DEV);
        desk.takes(TOOK + 7, "local_rev", "rev-1");
        desk.says(last, "I go on.");
        if asked {
            let text = format!("Please read {HIDDEN}.");
            desk.sends(TOOK + 10, "dev-2", &text, |sent| sent.to = vec![DEV.into()]);
        } else {
            let body = verdict(HIDDEN).into();
            desk.page.log("T-0008", TOOK + 10, DEV, body);
        }
        let lain = desk.found.lain((1, Some(at(BEGAN))), "local_rev", runs);
        let lain = since(lain, TOOK + 20);
        desk.finds(vec![Ok(lain)]);
        desk.work()
    };
    for (asked, runs) in [(true, true), (true, false), (false, true), (false, false)] {
        let case = format!("asked: {asked}, runs: {runs}");
        let before = work(TOOK + 9, asked, runs);
        assert!(matches!(before, Work::Chat(_)), "{case}: {before:?}");
        for last in [TOOK + 10, TOOK + 15] {
            let after = work(last, asked, runs);
            assert_eq!(after, Work::NotShown(Why::Hidden), "{case}, {last}");
        }
    }
}

/// rev-1's chat got the conversation from dev-1's, which does hidden work elsewhere since. Breaks: count that work, and the row has no
/// chat as long as rev-1 writes in it; or leave out what dev-1 did before its chat lost the conversation.
#[test]
fn hidden_work_counts_until_another_chat_has_the_conversation() {
    for (second, shown) in [(TOOK + 9, false), (TOOK + 12, true)] {
        let desk = Desk::of_row();
        desk.returns(TOOK + 5, DEV);
        desk.takes(TOOK + 7, "local_rev", "rev-1");
        desk.says(TOOK + 30, "I go on.");
        desk.page.log("T-0008", second, DEV, verdict(HIDDEN).into());
        let lain = desk.found.lain((1, Some(at(BEGAN))), "local_rev", true);
        desk.finds(vec![Ok(since(lain, TOOK + 10))]);
        let work = desk.work();
        assert_eq!(matches!(work, Work::Chat(_)), shown, "{second}: {work:?}");
    }
}

/// rev-1's chat had the conversation for its summary alone. Break: tell what rev-1 wrote there as the work of dev-1.
#[test]
fn a_summary_by_somebody_else_is_no_work_on_the_row() {
    let desk = Desk::of_row();
    let lent = |second, actions: &[&str]| {
        desk.logs(Change::Lent(Lent {
            at: at(second),
            session: "local_rev".into(),
            folder: "/tmp".into(),
            actions: actions
                .iter()
                .map(|one| one.parse().expect("an action"))
                .collect(),
        }));
    };
    desk.says(TOOK + 1, "I begin.");
    lent(TOOK + 10, &[ROW]);
    desk.says(TOOK + 11, "The summary.");
    lent(TOOK + 12, &[]);
    desk.says(TOOK + 20, "I go on.");
    let told = desk.chat().lines.into_iter().map(|line| line.what);
    assert_eq!(
        told.collect::<Vec<_>>(),
        [desk.said("I begin."), desk.said("I go on.")]
    );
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
