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

/// Breaks: count a call that the member has not read, or that it parked; or any ask that links a request, from whomever.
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
    let parked = Parked {
        id: id(6),
        by: DEV.to_owned(),
        at: "2026-12-17T16:00:00+00:00".parse().expect("a moment"),
        until: Until::Answer(id(5)),
        reason: "Waits for its author.".to_owned(),
    };
    room.add(vec![Record::Parked(parked)]).expect("an append");
    assert!(!room.left(DEV).reviews, "parked");
}
