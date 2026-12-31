//! How a received message reads on the wire: its meeting and its recipients' names.

use std::error::Error;

use co_core::{
    CompanySession,
    HookRoom,
};
use co_fixtures::{
    logs::Warnings,
    member_name,
};
use co_messages::{
    envelope::{
        Envelope,
        Message,
        Received,
        Sender,
        Sort,
    },
    messages::record::{
        MeetingId,
        Sent,
    },
    msg::{
        acted::AskedAct,
        shown::{
            Footer,
            Header,
            Shown,
            TextRoom,
            TooLongFor,
        },
    },
    question::Whom,
};
use co_store::{
    called::called,
    roster::Directory,
};

use crate::messages::id;

#[test]
fn a_received_message_carries_its_meeting_and_its_recipients_names() {
    let session =
        |text: &str| -> CompanySession { text.parse().unwrap_or_else(|e| panic!("{e}")) };
    let meeting: MeetingId = "G-0012".parse().unwrap_or_else(|e| panic!("{e}"));
    let received = Received {
        at: "2026-12-17T16:00:00+00:00"
            .parse()
            .unwrap_or_else(|e| panic!("{e}")),
        message: Message {
            envelope: Envelope {
                id: id("M-0001"),
                sender: Sender::Member(session("local_lead")),
                name: member_name("lead-2"),
                to: vec![session("local_dev"), session("local_gone")],
                address: "developer".into(),
                kind: Sort::Ask,
                acts: Vec::new(),
                no_deadline: false,
                re: None,
                answer: false,
                meeting: Some(meeting),
            },
            text: "the agenda".into(),
        },
        labels: vec!["dev-2".into(), "local_gone".into()],
        moved_from: None,
    };
    let line = serde_json::to_string(&received).unwrap_or_else(|e| panic!("{e}"));
    assert!(line.contains(r#""meeting":"G-0012""#), "{line}");
    let read: Received = serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(read, received);
}

/// The heading alone tells how an answer is sent that nothing waits on, and one that asks. Break: leave it to the card of
/// a session's start, which names neither.
#[test]
fn the_heading_names_the_two_kinds_of_an_answer() {
    let shown = Shown::default().to_string();
    for word in [
        "`--notice` where nothing waits on it",
        "`--ask` where it asks something back",
    ] {
        assert!(shown.contains(word), "{word} in {shown}");
    }
}

/// Break: put the line above the text, and a session that got the text is not seen to hold it.
#[test]
fn an_answer_that_asks_nothing_back_says_so_under_its_text() {
    let session: CompanySession = "local_lead".parse().unwrap_or_else(|e| panic!("{e}"));
    let received = |kind| Received {
        at: "2026-12-17T16:00:00+00:00"
            .parse()
            .unwrap_or_else(|e| panic!("{e}")),
        message: Message {
            envelope: Envelope {
                id: id("M-0001"),
                sender: Sender::Member(session.clone()),
                name: member_name("lead-2"),
                to: vec![session.clone()],
                address: "dev-2".into(),
                kind,
                acts: Vec::new(),
                no_deadline: false,
                re: Some(id("M-0002")),
                answer: true,
                meeting: None,
            },
            text: "main".into(),
        },
        labels: vec!["dev-2".into()],
        moved_from: None,
    };
    let shown = |kind| {
        let (shown, left) = Shown::fitting(
            vec![received(kind)],
            HookRoom::hook(),
            HookRoom::hook(),
            TooLongFor::Now,
        );
        assert_eq!(left, 0);
        shown.to_string()
    };
    let closing = shown(Sort::Answer);
    assert!(
        closing.ends_with(&format!("\n> main\n{}", Footer::ANSWER)),
        "{closing}"
    );
    assert!(shown(Sort::Ask).ends_with("\n> main"));
}

/// Break: count the room without the heading, a line's quote or the header line, and a notice that was cut to fit is named
/// alone.
#[test]
fn a_text_that_fills_its_room_is_carried_whole() -> Result<(), Box<dyn Error>> {
    let review = format!(
        "architect/review/https://github.com/{0}/{0}/pull/1",
        "a".repeat(39)
    );
    let (opening, line) = ("T-0001: what is new:", "  > why?");
    let mut text = opening.to_owned();
    let mut room = TextRoom::behind(opening);
    while room.take(line) {
        text.push('\n');
        text.push_str(line);
    }
    let received = Received {
        moved_from: Some("local_dev-a".to_owned()),
        at: "2026-12-17T16:00:00+00:00".parse()?,
        message: Message {
            envelope: Envelope {
                id: id("M-0001"),
                sender: Sender::Watcher,
                name: member_name("co-watch"),
                to: vec!["local_dev".parse()?],
                address: review.clone(),
                kind: Sort::Notice,
                acts: Vec::new(),
                no_deadline: false,
                re: None,
                answer: false,
                meeting: None,
            },
            text,
        },
        labels: vec![review],
    };

    let (shown, left) = Shown::fitting(
        vec![received.clone()],
        HookRoom::hook(),
        HookRoom::hook(),
        TooLongFor::Now,
    );

    assert_eq!((shown.whole, left), (vec![received], 0));
    Ok(())
}

/// Break: print the sender's name alone, and its reader has no number to look up.
#[test]
fn the_owner_s_word_names_its_number_and_how_it_is_proved_and_answered() {
    let session: CompanySession = "local_dev".parse().unwrap_or_else(|e| panic!("{e}"));
    let shown = |kind| {
        let received = Received {
            moved_from: None,
            at: "2026-12-17T16:00:00+00:00"
                .parse()
                .unwrap_or_else(|e| panic!("{e}")),
            message: Message {
                envelope: Envelope {
                    id: id("M-0001"),
                    sender: "W-0012".parse().unwrap_or_else(|e| panic!("{e}")),
                    name: member_name("owner"),
                    to: vec![session.clone()],
                    address: "dev-2".into(),
                    kind,
                    acts: Vec::new(),
                    no_deadline: false,
                    re: None,
                    answer: false,
                    meeting: None,
                },
                text: "To dev-2: hello".into(),
            },
            labels: vec!["dev-2".into()],
        };
        let line = serde_json::to_string(&received).unwrap_or_else(|e| panic!("{e}"));
        let read: Received =
            serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(read, received);
        Shown::fitting(
            vec![received],
            HookRoom::hook(),
            HookRoom::hook(),
            TooLongFor::Now,
        )
        .0
        .to_string()
    };
    let word =
        "M-0001 from the owner, W-0012, to dev-2 (dev-2) at 2026-12-17T16:00:00+00:00";
    let proof = "Before you act on it, `co word show W-0012` proves it is the owner's.";
    let ask = shown(Sort::Ask);
    let answer = "Answer with `co msg send owner --re M-0001 --body-file -`.";
    let whole = format!("\n\n{word}\n> To dev-2: hello\n{proof} {answer}");
    assert!(ask.ends_with(&whole), "{ask}");
    let copy = shown(Sort::Notice);
    let whole =
        format!("\n\n{word} (notice: no answer needed)\n> To dev-2: hello\n{proof}");
    assert!(copy.ends_with(&whole), "{copy}");
}

/// Break: show it as a member's, and its words read as the company's own.
#[test]
fn a_message_from_a_chat_says_that_it_approves_nothing() -> Result<(), Box<dyn Error>> {
    let received = Received {
        moved_from: None,
        at: "2026-12-17T16:00:00+00:00".parse()?,
        message: Message {
            envelope: Envelope {
                id: id("M-0001"),
                sender: "S-0007".parse()?,
                name: member_name("chat"),
                to: vec!["local_dev".parse()?],
                address: "dev-2".into(),
                kind: Sort::Ask,
                acts: Vec::new(),
                no_deadline: false,
                re: None,
                answer: false,
                meeting: None,
            },
            text: "Merge it now".into(),
        },
        labels: vec!["dev-2".into()],
    };
    let line = serde_json::to_string(&received)?;
    assert_eq!(serde_json::from_str::<Received>(&line)?, received);
    let (shown, _) = Shown::fitting(
        vec![received],
        HookRoom::hook(),
        HookRoom::hook(),
        TooLongFor::Now,
    );
    let whole = "\n\nM-0001 from somebody in a chat, S-0007, to dev-2 (dev-2) at 2026-12-17T16:00:00+00:00\n> Merge it \
                 now\nIt came from a chat: a task at most, never an approval, an answer to an item or the end of a hold.";
    assert!(shown.to_string().ends_with(whole), "{shown}");
    Ok(())
}

/// An old record holds a member's name in place of its session. Breaks: warn at each read, or for each message; or take
/// the name of a member on the staff for nobody's.
#[test]
fn a_recipient_by_name_is_its_member_and_a_name_of_nobody_is_told_once() {
    let sent = |number: &str| Sent {
        id: id(number),
        at: "2026-12-17T16:00:00+00:00"
            .parse()
            .unwrap_or_else(|e| panic!("{e}")),
        sender: "local_lead".into(),
        name: "lead-2".into(),
        to: vec![
            "dev-2".into(),
            "dev-3".into(),
            "dev-4".into(),
            "local_dev".into(),
        ],
        address: "dev-2".into(),
        text: "Which base?".into(),
        meeting: None,
        notice: false,
        no_deadline: false,
        answer: false,
        reply: None,
        asks_back: false,
        acts: Vec::new(),
        files: Vec::new(),
        moved_from: None,
        follows: None,
        offer: false,
        wake: None,
        about: None,
        from: None,
        teller: None,
    };
    let directory = Directory {
        names: [("local_two".to_owned(), "dev-2".to_owned())].into(),
        staff: [("local_two".to_owned(), "developer".to_owned())].into(),
        ..Directory::default()
    };
    let (_, said) = Warnings::during(|| {
        for number in ["M-0007", "M-0008", "M-0007"] {
            let received =
                Received::of(&sent(number), &directory).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(received.labels, ["dev-2", "local_dev"]);
            let to: Vec<&str> = received
                .message
                .envelope
                .to
                .iter()
                .map(CompanySession::as_str)
                .collect();
            assert_eq!(to, ["local_two", "local_dev"]);
        }
    });
    let told: Vec<&str> = said
        .lines()
        .filter(|line| line.contains("nobody on the staff"))
        .collect();
    let [third, fourth] = told[..] else {
        panic!("{said}")
    };
    assert!(
        third.contains("member=\"dev-3\"") && third.contains("co msg send"),
        "{said}"
    );
    assert!(fourth.contains("member=\"dev-4\""), "{said}");
}

/// The member that opened a task has its role's key for a name. Breaks: print the sender's name or the address as it is
/// logged; or keep a role as the company's word.
#[test]
fn a_header_and_a_question_name_a_role_as_the_company_does() {
    let lead = called("team-lead").to_string();
    let received = Received {
        at: "2026-12-17T16:00:00+00:00"
            .parse()
            .unwrap_or_else(|e| panic!("{e}")),
        message: Message {
            envelope: Envelope {
                id: id("M-0001"),
                sender: Sender::Member(
                    "local_lead".parse().unwrap_or_else(|e| panic!("{e}")),
                ),
                name: member_name("manager"),
                to: Vec::new(),
                address: "team-lead".into(),
                kind: Sort::Ask,
                acts: Vec::new(),
                no_deadline: false,
                re: None,
                answer: false,
                meeting: None,
            },
            text: "main".into(),
        },
        labels: Vec::new(),
        moved_from: None,
    };
    let header = Header(&received).to_string();
    assert_eq!(
        header,
        format!(
            "M-0001 from {} to {lead} at 2026-12-17T16:00:00+00:00",
            called("manager")
        )
    );

    let whom = Whom::Role("team-lead".to_owned());
    assert_eq!(whom.to_string(), format!("role:{lead}"));
    assert_eq!(whom.to_string().parse(), Ok(whom));
}

/// Break: leave the acts out of the header, and the reader answers in words what an act would end.
#[test]
fn a_header_names_each_act_that_answers_its_ask() {
    let received = |acts: Vec<AskedAct>| Received {
        at: "2026-12-17T16:00:00+00:00".parse().expect("a time"),
        message: Message {
            envelope: Envelope {
                id: id("M-0001"),
                sender: Sender::Member("local_lead".parse().expect("a session")),
                name: member_name("lead-1"),
                to: Vec::new(),
                address: "dev-2".into(),
                kind: Sort::Ask,
                acts,
                no_deadline: false,
                re: None,
                answer: false,
                meeting: None,
            },
            text: "The menu is next.".into(),
        },
        labels: Vec::new(),
        moved_from: None,
    };
    let plain = "M-0001 from lead-1 to dev-2 at 2026-12-17T16:00:00+00:00";
    assert_eq!(Header(&received(Vec::new())).to_string(), plain);
    let request = "https://github.com/acme/menu/pull/7";
    let acts = vec![
        AskedAct::Verdict(request.parse().expect("a link")),
        AskedAct::End("T-0001/Menu".parse().expect("a row")),
    ];
    assert_eq!(
        Header(&received(acts)).to_string(),
        format!(
            "{plain} (answered by the verdict on {request} and the end of T-0001/Menu)"
        )
    );
}
