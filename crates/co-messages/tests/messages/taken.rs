//! `msg.taken` through its served route: a mark ends the ask its member has open and reaches the sender in no message.

use std::collections::BTreeSet;

use co_core::{
    Never,
    PullRequestRef,
    WATCHER,
    company::OWNER_WORD,
};
use co_fixtures::member_name;
use co_messages::{
    envelope::{
        AnsweredBy,
        Kind,
        MergeAsk,
        MessageId,
        Outgoing,
        SendRoute,
    },
    messages::{
        mailroom::Mailroom,
        record::{
            ByItself,
            Record,
            Sent,
            Until,
        },
    },
    msg::taken::{
        TakenBy,
        TakenRoute,
        Takers as _,
    },
    queue::{
        Gate,
        Item,
        Resolve,
        Resolved,
    },
};
use jiff::SignedDuration;

use crate::resolve::{
    BOSS,
    Desk,
    LEAD,
    ME,
    OTHER,
};

impl Desk {
    /// `who` has the message `id`; the name of its sender.
    fn taken(&self, who: &'static str, id: MessageId) -> Result<String, String> {
        Desk::ask::<TakenRoute, _>(self.sending.clone(), who, &id)
            .map(|marked| marked.sender)
    }
}

/// Break: leave the mark out of the fold, and the ask stays open. Break: leave the sender's part out, and an ask parked
/// until the answer never returns.
#[test]
fn a_mark_ends_the_ask_with_no_message_and_its_sender_is_shown_it_for_an_hour() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let waits = desk.send(OTHER, "lead-1", "which base?");
    let ask = desk.send(LEAD, "me", "main moved");
    let park = Resolve::Park {
        item: waits,
        until: Until::Answer(ask),
        reason: "me knows".to_owned(),
    };
    assert_eq!(
        desk.resolve(LEAD, park),
        Ok(Resolved::Parked(Until::Answer(ask)))
    );
    assert_eq!((desk.open(ME).len(), desk.open(LEAD).len()), (1, 0));

    assert_eq!(desk.taken(ME, ask), Ok("lead-1".to_owned()));
    assert_eq!(desk.open(ME), []);
    let back = desk.open(LEAD);
    assert!(
        matches!(back[..], [Item::Ask { id, .. }] if id == waits),
        "the parked ask is back, and no message came: {back:?}"
    );
    let mark = TakenBy {
        id: ask,
        by: "me".to_owned(),
        at: desk.at(),
        acts: Vec::new(),
        missed: Vec::new(),
    };
    assert_eq!(desk.reading.taken(LEAD), Ok(vec![mark]));
    assert_eq!(desk.reading.taken(ME), Ok(vec![]));

    desk.wind(SignedDuration::from_mins(61));
    assert_eq!(desk.reading.taken(LEAD), Ok(vec![]));
}

/// Break: drop the check that the message reached the caller, and anybody ends anybody's ask in the sender's eyes.
#[test]
fn an_answer_is_marked_and_another_member_s_message_is_not() {
    let desk = Desk::new();
    let ask = desk.send(ME, "lead-1", "which base?");
    let answer = Resolve::Re {
        item: ask,
        to: "me".to_owned(),
        text: "main".to_owned(),
        notice: false,
        ask: None,
        files: Vec::new(),
        about: None,
    };
    let answer = desk.resolved(LEAD, answer).id;
    assert_eq!(
        desk.taken(OTHER, answer),
        Err(format!("{answer} is no message to you"))
    );
    for _ in 0..2 {
        assert_eq!(desk.taken(ME, answer), Ok("lead-1".to_owned()));
    }
    let shown = desk.reading.taken(LEAD).expect("the marks");
    assert_eq!(
        shown.iter().map(|mark| mark.id).collect::<Vec<_>>(),
        [answer]
    );
}

/// Break: look for the number from the chat as the last sender alone.
#[test]
fn an_ask_from_a_chat_that_was_handed_on_ends_with_what_brought_it() {
    let desk = Desk::new();
    let ask: MessageId = format!("M-{}", 900_001).parse().expect("an id");
    let sent = Sent {
        id: ask,
        sender: "S-0001".to_owned(),
        ..desk.room.logged(desk.send(LEAD, "me", "why is it red?"))
    };
    desk.room.add(vec![Record::Sent(sent)]).expect("an append");
    let hand = Resolve::Hand {
        item: ask,
        to: member_name("other"),
        text: "yours: you painted it".to_owned(),
    };
    desk.resolved(ME, hand);
    let chat = "S-0001".parse().expect("a number");
    assert!(desk.room.read(|mailroom| mailroom.owes_chat(chat)));
    let marks = desk
        .room
        .read(|mailroom| mailroom.marks_chats(&BTreeSet::from([chat]), desk.at()));
    desk.room.add(marks).expect("an append");
    assert_eq!(desk.room.read(Mailroom::chats_owed), BTreeSet::new());
}

/// Break: mark the owner's word, and it ends with no answer the owner reads.
#[test]
fn the_owner_s_word_is_answered_and_not_marked() {
    let desk = Desk::new();
    let word: MessageId = format!("M-{}", 900_001).parse().expect("an id");
    let sent = Sent {
        id: word,
        sender: "W-0001".to_owned(),
        ..desk.room.logged(desk.send(LEAD, "me", "which base?"))
    };
    desk.room.add(vec![Record::Sent(sent)]).expect("an append");
    let refused = desk.taken(ME, word).expect_err("refused");
    assert!(
        refused.contains(&format!("co msg send {OWNER_WORD} --re {word}")),
        "{refused}"
    );
    assert_eq!(desk.reading.taken("W-0001"), Ok(vec![]));
}

/// Break: mark a merge line, or the ask it was handed on as, and its pull request waits for no merge any more.
#[test]
fn a_merge_line_stands_until_its_merge_and_takes_no_mark() {
    let desk = Desk::new();
    let pr: PullRequestRef = "https://github.com/ada/company/pull/12"
        .parse()
        .expect("a PR");
    let line = Outgoing {
        address: "me".to_owned(),
        text: format!("Merge {pr}."),
        kind: Kind::Ask(AnsweredBy::Merge(MergeAsk {
            pr: pr.clone(),
            sha: "1".repeat(40),
            tested_on: "2".repeat(40),
            unnamed: None,
            by_itself: None,
        })),
        no_deadline: false,
        about: None,
        by_hand: false,
    };
    let line = Desk::ask::<SendRoute, _>(desk.sending.clone(), LEAD, &line)
        .expect("a merge line")
        .id;
    let refused = |who, id| {
        let refused = desk.taken(who, id).expect_err("refused");
        assert!(
            refused.starts_with(&format!("{id} is a merge line")),
            "{refused}"
        );
    };
    refused(ME, line);
    let hand = Resolve::Hand {
        item: line,
        to: member_name("other"),
        text: "yours: you merge there".to_owned(),
    };
    refused(OTHER, desk.resolved(ME, hand).id);
    assert!(desk.room.read(|mailroom| mailroom.waits_on(&pr)));
}

/// Break: look for the chat's number among the members, and its reader is told that nobody has that name.
#[test]
fn a_mark_alone_ends_the_ask_of_a_chat() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let like = desk.room.logged(desk.send(LEAD, "me", "Paint the door"));
    let chat = Sent {
        id: like.id.next(),
        sender: "S-0007".to_owned(),
        name: "chat".to_owned(),
        ..like
    };
    let ask = chat.id;
    desk.room
        .append(
            |_| Ok::<_, Never>((vec![Record::Sent(chat)], ())),
            |_, ()| (),
        )
        .expect("the chat's ask");
    let answer = |to: &str| Resolve::Re {
        item: ask,
        to: to.to_owned(),
        text: "Which door?".to_owned(),
        notice: false,
        ask: None,
        files: Vec::new(),
        about: None,
    };
    let whole = "S-0007 came from a chat, and nobody there reads a message: `co slack say S-0007 --body-file -` says \
                 something in its thread, and `co msg taken <id>` ends the ask of a task.";
    for to in ["S-0007", "chat"] {
        assert_eq!(desk.resolve(ME, answer(to)), Err(whole.to_owned()));
    }
    assert_eq!(desk.open(ME).len(), 2);
    desk.taken(ME, ask).expect("marked");
    assert_eq!(desk.open(ME).len(), 1);
}

/// Break: take an answer to the watcher for one that somebody reads.
#[test]
fn a_mark_alone_ends_the_ask_of_the_watcher() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let ask = Sent {
        sender: WATCHER.to_owned(),
        name: WATCHER.to_owned(),
        asks_back: true,
        ..desk.room.logged(desk.send(LEAD, "me", "It waits for you"))
    };
    let id = ask.id.next();
    desk.room
        .append(
            |_| Ok::<_, Never>((vec![Record::Sent(Sent { id, ..ask })], ())),
            |_, ()| (),
        )
        .expect("the watcher's ask");
    let answer = Resolve::Re {
        item: id,
        to: WATCHER.to_owned(),
        text: "Tomorrow.".to_owned(),
        notice: false,
        ask: None,
        files: Vec::new(),
        about: None,
    };
    let refused = desk.resolve(ME, answer).expect_err("nobody reads it");
    assert!(refused.contains("`co msg taken <id>`"), "{refused}");
    assert_eq!(desk.open(ME).len(), 2);
    desk.taken(ME, id).expect("marked");
    assert_eq!(desk.open(ME).len(), 1);
}

/// Break: answer the last line that is still open, and the one a later line of its author took back counts again.
#[test]
fn the_last_merge_line_of_a_member_takes_the_place_of_those_before_it() {
    let desk = Desk::new();
    let pr: PullRequestRef = "https://github.com/ada/company/pull/12"
        .parse()
        .expect("a PR");
    let send = |by_itself: Option<ByItself>| {
        let line = Outgoing {
            address: "me".to_owned(),
            text: format!("Merge {pr}."),
            kind: Kind::Ask(AnsweredBy::Merge(MergeAsk {
                pr: pr.clone(),
                sha: "1".repeat(40),
                tested_on: "2".repeat(40),
                unnamed: None,
                by_itself,
            })),
            no_deadline: false,
            about: None,
            by_hand: false,
        };
        let sent = Desk::ask::<SendRoute, _>(desk.sending.clone(), LEAD, &line);
        sent.expect("a merge line").id
    };
    let last = || -> Vec<MessageId> {
        let last = |mailroom: &Mailroom| {
            mailroom.last_merge_lines(&pr).map(|line| line.id).collect()
        };
        desk.room.read(last)
    };
    let first = send(Some(ByItself { after: Vec::new() }));
    assert_eq!(last(), [first]);
    let second = send(None);
    assert_eq!(last(), [second]);
    let answer = Resolve::Re {
        item: second,
        to: "lead-1".to_owned(),
        text: "not today".to_owned(),
        notice: true,
        ask: None,
        files: Vec::new(),
        about: None,
    };
    desk.resolved(ME, answer);
    assert_eq!(last(), []);
}

/// Breaks: let a notice answer the line, and its request leaves the list though nothing merged; keep the line open for
/// any answer, and a merger can't send it back.
#[test]
fn a_notice_leaves_a_merge_line_open_and_an_answer_ends_it() {
    let desk = Desk::new();
    desk.gate(BOSS, Gate::On).expect("the manager's gate");
    let pr: PullRequestRef = "https://github.com/ada/company/pull/12"
        .parse()
        .expect("a PR");
    let line = Outgoing {
        address: "me".to_owned(),
        text: format!("Merge {pr}."),
        kind: Kind::Ask(AnsweredBy::Merge(MergeAsk {
            pr: pr.clone(),
            sha: "1".repeat(40),
            tested_on: "2".repeat(40),
            unnamed: None,
            by_itself: None,
        })),
        no_deadline: false,
        about: None,
        by_hand: false,
    };
    let line = Desk::ask::<SendRoute, _>(desk.sending.clone(), LEAD, &line)
        .expect("a merge line")
        .id;
    let answer = |text: &str, notice| {
        let answer = Resolve::Re {
            item: line,
            to: "lead-1".to_owned(),
            text: text.to_owned(),
            notice,
            ask: None,
            files: Vec::new(),
            about: None,
        };
        desk.resolved(ME, answer).line
    };
    let open = || {
        (
            desk.room.read(|mailroom| mailroom.waits_on(&pr)),
            desk.open(ME).len(),
        )
    };
    assert_eq!(answer("I have it.", true), Some(line));
    assert_eq!(open(), (true, 1));
    assert_eq!(answer("Its base is red: send it again.", false), None);
    assert_eq!(open(), (false, 0));
}

/// Break: leave the handed ask out of what a notice answered, and a line its merger wants to look at merges by itself
/// once it is handed on.
#[test]
fn a_line_a_notice_answered_stays_a_person_s_to_merge_before_and_after_a_hand() {
    for noted_first in [true, false] {
        let desk = Desk::new();
        let pr: PullRequestRef = "https://github.com/ada/company/pull/12"
            .parse()
            .expect("a PR");
        let line = Outgoing {
            address: "me".to_owned(),
            text: format!("Merge {pr}."),
            kind: Kind::Ask(AnsweredBy::Merge(MergeAsk {
                pr: pr.clone(),
                sha: "1".repeat(40),
                tested_on: "2".repeat(40),
                unnamed: None,
                by_itself: Some(ByItself { after: Vec::new() }),
            })),
            no_deadline: false,
            about: None,
            by_hand: false,
        };
        let line = Desk::ask::<SendRoute, _>(desk.sending.clone(), LEAD, &line)
            .expect("a merge line")
            .id;
        let note = |who, item, to: &str| {
            let note = Resolve::Re {
                item,
                to: to.to_owned(),
                text: "Wait, I look at it.".to_owned(),
                notice: true,
                ask: None,
                files: Vec::new(),
                about: None,
            };
            desk.resolved(who, note);
        };
        let last = || {
            desk.room
                .read(|mailroom| mailroom.last_merge_lines(&pr).count())
        };
        assert_eq!(last(), 1);
        if noted_first {
            note(ME, line, "lead-1");
        }
        let hand = Resolve::Hand {
            item: line,
            to: member_name("other"),
            text: "read it first".to_owned(),
        };
        let handed = desk.resolved(ME, hand).id;
        if !noted_first {
            assert_eq!(last(), 1, "a hand alone keeps it");
            note(OTHER, handed, "me");
        }
        assert_eq!(last(), 0, "noted first: {noted_first}");
        assert!(desk.room.read(|mailroom| mailroom.waits_on(&pr)));
    }
}
