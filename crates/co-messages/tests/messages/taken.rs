//! `msg.taken` through its served route: a mark ends the ask its member has open and reaches the sender in no message.

use co_core::company::OWNER_WORD;
use co_messages::envelope::MessageId;
use co_messages::messages::record::{Record, Sent, Until};
use co_messages::msg::taken::{TakenBy, TakenRoute, Takers as _};
use co_messages::queue::{Gate, Item, Resolve, Resolved};
use jiff::SignedDuration;

use crate::resolve::{BOSS, Desk, LEAD, ME, OTHER};

impl Desk {
    /// `who` has the message `id`; the name of its sender.
    fn taken(&self, who: &'static str, id: MessageId) -> Result<String, String> {
        Desk::ask::<TakenRoute, _>(self.sending.clone(), who, &id)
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
    assert_eq!(desk.resolve(LEAD, park), Ok(Resolved::Parked(Until::Answer(ask))));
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
        ask: false,
    };
    let answer = desk.resolved(LEAD, answer).id;
    assert_eq!(desk.taken(OTHER, answer), Err(format!("{answer} is no message to you")));
    for _ in 0..2 {
        assert_eq!(desk.taken(ME, answer), Ok("lead-1".to_owned()));
    }
    let shown = desk.reading.taken(LEAD).expect("the marks");
    assert_eq!(shown.iter().map(|mark| mark.id).collect::<Vec<_>>(), [answer]);
}

/// Break: mark the owner's word, and it ends with no answer the owner reads.
#[test]
fn the_owner_s_word_is_answered_and_not_marked() {
    let desk = Desk::new();
    let word: MessageId = format!("M-{}", 900_001).parse().expect("an id");
    let sent = Sent {
        id: word,
        sender: "W-0001".to_owned(),
        ..desk.logged(desk.send(LEAD, "me", "which base?"))
    };
    desk.room.add(vec![Record::Sent(sent)]).expect("an append");
    let refused = desk.taken(ME, word).expect_err("refused");
    assert!(
        refused.contains(&format!("co msg send {OWNER_WORD} --re {word}")),
        "{refused}"
    );
    assert_eq!(desk.reading.taken("W-0001"), Ok(vec![]));
}
