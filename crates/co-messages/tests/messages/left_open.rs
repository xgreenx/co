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
            Parked,
            PrHold,
            Record,
            Until,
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

/// Breaks: let one rest that has just read an ask; or keep one from it for an ask that it read long ago, that it has not
/// read, which is what wakes it, or that it parked, for an ask of its own that nobody answers, or for an answer to read.
#[test]
fn a_member_rests_while_it_has_no_ask_in_hand() {
    const PEER: &str = "local_peer";
    let room = Log::started().opened();
    let rests_since = |since: &str| {
        let since = since.parse().expect("a moment");
        room.read(|mailroom| mailroom.at_rest(PEER, since))
    };
    let rests = || rests_since("2026-12-01T00:00:00+00:00");
    let add = |record: Record| room.add(vec![record]).expect("an append");
    assert!(rests());
    add(sent(5, LEAD, PEER));
    assert!(rests(), "it has not read the ask");
    add(read(5, PEER));
    assert!(!rests(), "it owes an answer");
    assert!(
        rests_since("2027-01-01T00:00:00+00:00"),
        "it read the ask long ago"
    );
    add(sent(7, PEER, LEAD));
    add(Record::Parked(Parked {
        id: id(5),
        by: PEER.to_owned(),
        at: "2026-12-17T16:00:00+00:00".parse().expect("a moment"),
        until: Until::Answer(id(7)),
        reason: "Waits for the lead.".to_owned(),
    }));
    assert!(rests(), "it parked the ask, and its own waits for the lead");
    let Record::Sent(mut answer) = sent(8, LEAD, PEER) else {
        unreachable!("a message")
    };
    answer.answer = true;
    add(Record::Sent(answer));
    assert!(rests(), "an answer to another ask wakes it");
}

/// Breaks: call a member done that has a message to read or an ask in hand; or keep it from that for an ask that it parked,
/// for a notice, or for an ask of its own.
#[test]
fn a_member_has_done_all_that_reached_it() {
    const PEER: &str = "local_peer";
    let room = Log::started().opened();
    let done = || room.read(|mailroom| mailroom.has_done(PEER));
    let add = |record: Record| room.add(vec![record]).expect("an append");
    let Record::Sent(mut notice) = sent(5, LEAD, PEER) else {
        unreachable!("a message")
    };
    notice.notice = true;
    add(Record::Sent(notice));
    add(sent(6, PEER, LEAD));
    assert!(done(), "it waits for another");
    add(sent(7, LEAD, PEER));
    assert!(!done(), "it has not read the ask");
    add(read(7, PEER));
    assert!(!done(), "it owes an answer");
    add(Record::Parked(Parked {
        id: id(7),
        by: PEER.to_owned(),
        at: "2026-12-17T16:00:00+00:00".parse().expect("a moment"),
        until: Until::Answer(id(6)),
        reason: "Waits for the lead.".to_owned(),
    }));
    assert!(done(), "it parked the ask");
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

/// Breaks: leave out one that is parked, or its sender and words; name one that it has not read; or bring back one that it
/// answered.
#[test]
fn a_member_hears_of_each_ask_that_it_read_and_has_not_answered() {
    let room = Log::started().opened();
    let add = |record: Record| room.add(vec![record]).expect("an append");
    let owed = || {
        let owed = room.left(DEV).owed.into_iter();
        owed.map(|owed| owed.id).collect::<Vec<_>>()
    };
    let before = owed();
    let Record::Sent(mut ask) = sent(5, LEAD, DEV) else {
        unreachable!("a message")
    };
    ask.name = "lead-1".to_owned();
    ask.text = "Which bolts?\nBy noon.".to_owned();
    add(Record::Sent(ask));
    assert_eq!(owed(), before, "it has not read it");
    add(read(5, DEV));
    add(Record::Parked(Parked {
        id: id(5),
        by: DEV.to_owned(),
        at: "2026-12-17T16:00:00+00:00".parse().expect("a moment"),
        until: Until::Settled(PR.parse().expect("a pull request")),
        reason: "It merges first.".to_owned(),
    }));
    assert_eq!(owed(), [before.clone(), vec![id(5)]].concat());
    let said = room.left(DEV).to_string();
    let words = format!("\n{} from lead-1:\n> Which bolts?\n> By noon.", id(5));
    assert!(said.ends_with(&words), "{said}");
    let Record::Sent(mut answer) = sent(6, DEV, LEAD) else {
        unreachable!("a message")
    };
    answer.answer = true;
    answer.reply = Some(id(5));
    add(Record::Sent(answer));
    assert_eq!(owed(), before, "it is done");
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
