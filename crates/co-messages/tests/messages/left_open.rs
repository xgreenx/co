//! What a member left open by message: its unanswered asks, the requests it holds and a call it read.

use co_core::{
    At,
    PullRequestRef,
};
use co_messages::{
    messages::{
        WATCHER,
        left_open::LeftOpen,
        record::{
            PrHold,
            Record,
        },
        room::Room,
    },
    msg::acted::AskedAct,
};

use crate::mailroom::{
    Log,
    id,
    read,
    sent,
};

const DEV: &str = "local_dev";
const LEAD: &str = "local_lead";
const PR: &str = "https://github.com/acme/shop/pull/12";

/// A room, asked for what a member left open.
trait Asked {
    /// What `member` left open in it.
    fn left(&self, member: &str) -> LeftOpen;
}

impl Asked for Room {
    fn left(&self, member: &str) -> LeftOpen {
        self.read(|mailroom| mailroom.left_open(member))
    }
}

/// Breaks: let one rest that owes an answer to an ask it read, that waits for an answer, or that has one to read; or keep
/// one from it for an ask that it has not read, which is what wakes it.
#[test]
fn a_member_rests_while_no_message_needs_what_it_knows() {
    const PEER: &str = "local_peer";
    let room = Log::started().opened();
    let rests = |member: &str| room.read(|mailroom| mailroom.at_rest(member));
    assert!(rests(PEER));
    room.add(vec![sent(5, LEAD, PEER)]).expect("an append");
    assert!(rests(PEER), "it has not read the ask");
    room.add(vec![read(5, PEER)]).expect("an append");
    assert!(!rests(PEER), "it owes an answer");
    let answers = |n: u32, from: &str, to: &str, ask: u32| {
        let Record::Sent(mut answer) = sent(n, from, to) else {
            unreachable!("a message")
        };
        answer.answer = true;
        answer.reply = Some(id(ask));
        Record::Sent(answer)
    };
    room.add(vec![answers(6, PEER, LEAD, 5), sent(7, PEER, LEAD)])
        .expect("an append");
    assert!(!rests(PEER), "it waits for an answer");
    room.add(vec![answers(8, LEAD, PEER, 7)])
        .expect("an append");
    assert!(!rests(PEER), "the answer waits for it");
    room.add(vec![read(8, PEER)]).expect("an append");
    assert!(rests(PEER));
}

/// Breaks: name an ask that was answered, or one that the member owes; or somebody else's hold.
#[test]
fn a_member_hears_of_its_own_asks_and_holds() {
    let log = Log::started();
    let room = log.opened();
    let before = room.left(LEAD).asks;
    let Record::Sent(mut answer) = sent(6, DEV, LEAD) else {
        unreachable!("a message")
    };
    answer.answer = true;
    answer.reply = Some(id(5));
    room.add(vec![sent(5, LEAD, DEV), sent(7, LEAD, DEV)])
        .expect("an append");
    room.add(vec![Record::Sent(answer)]).expect("an append");
    let hold = PrHold {
        pr: PR.parse().expect("a pull request"),
        by: LEAD.to_owned(),
        at: "2026-12-17T16:00:00+00:00".parse::<At>().expect("a moment"),
        reason: "see my message".to_owned(),
        finder: None,
    };
    room.add(vec![Record::PrHeld(hold)]).expect("an append");
    let open = room.left(LEAD);
    assert_eq!(open.asks, [before, vec![id(7)]].concat());
    let said = open.to_string();
    let tells = format!(
        " You keep {PR} from merging until your `co pr unhold {PR}`: see my message"
    );
    assert!(
        said.contains(&id(7).to_string()) && said.ends_with(&tells),
        "{said}"
    );
    assert_eq!(room.left(DEV).holds, []);
}

/// Breaks: count a call that the member has not read; or any ask that links a request, from whomever.
#[test]
fn a_call_that_was_read_is_a_review_under_way() {
    let log = Log::started();
    let room = log.opened();
    let call = |n: u32, sender: &str| {
        let Record::Sent(mut call) = sent(n, sender, DEV) else {
            unreachable!("a message")
        };
        call.text = format!("{PR} waits for your review.");
        if sender == WATCHER {
            let pr: PullRequestRef = PR.parse().expect("a pull request");
            call.asks_back = true;
            call.acts = vec![AskedAct::Verdict(pr.into())];
        }
        Record::Sent(call)
    };
    room.add(vec![call(5, LEAD), read(5, DEV)])
        .expect("an append");
    assert!(!room.left(DEV).reviews, "a member's own words");
    room.add(vec![call(6, WATCHER)]).expect("an append");
    assert!(!room.left(DEV).reviews, "unread");
    room.add(vec![read(6, DEV)]).expect("an append");
    assert!(room.left(DEV).reviews);
}
