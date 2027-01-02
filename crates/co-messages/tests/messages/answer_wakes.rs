//! Which answers prompt the chat that asked, as `msg.prompt` tells the mod that delivers.

use std::{
    collections::BTreeSet,
    sync::Arc,
    time::Duration,
};

use co_core::{
    CompanySession,
    HookRoom,
    MemberName,
    Never,
    Refusal,
    RunRef,
    WATCHER,
};
use co_messages::{
    envelope::{
        AnsweredBy,
        Delivery,
        MessageId,
        PromptRoute,
    },
    messages::record::{
        Record,
        Sent,
        Wake,
    },
    msg::{
        acted::AskedAct,
        decisions::{
            Decisions,
            LogEnd,
        },
        prompt::{
            Prompting,
            Starts,
        },
        stamps::Stamps,
        taken::TakenRoute,
        wait::{
            Heard,
            Hearing,
        },
    },
    queue::Resolve,
};

use crate::resolve::{
    Desk,
    LEAD,
    ME,
};

/// Everybody is at work and hears each message at once.
struct Awake;

impl Hearing for Awake {
    fn look(&self) -> Box<dyn Heard + '_> {
        Box::new(Awake)
    }
}

impl Heard for Awake {
    fn heard(&self, _: &CompanySession, _: &Sent) -> bool {
        true
    }

    fn quiet(&self, _: &CompanySession) -> Duration {
        Duration::ZERO
    }

    fn rushes(&self, _: &Sent) -> bool {
        false
    }

    fn stopped(&self, _: &CompanySession) -> bool {
        false
    }

    fn in_wake(&self, _: &CompanySession) -> bool {
        false
    }

    fn asleep(&self, _: &CompanySession) -> bool {
        false
    }
}

/// A prompt looks for no decision and hears of no run.
struct Unasked;

impl Decisions for Unasked {
    fn tell(&self, _: &CompanySession) -> Result<Option<LogEnd>, Refusal> {
        Err(Refusal::new("a prompt tells no decision"))
    }

    fn in_force(
        &self,
        _: &CompanySession,
        _: HookRoom,
    ) -> Result<Option<String>, Refusal> {
        Err(Refusal::new("a prompt tells no decision"))
    }

    fn stopped(
        &self,
        _: &CompanySession,
        _: HookRoom,
    ) -> Result<Option<String>, Refusal> {
        Err(Refusal::new("a prompt tells no decision"))
    }
}

impl Starts for Unasked {
    fn started(&self, _: &MemberName, _: &BTreeSet<RunRef>) {}
}

impl Desk {
    /// The messages that prompt the lead's idle chat now; none where no turn starts.
    fn prompts_lead(&self) -> Vec<MessageId> {
        let prompting = Prompting {
            room: Arc::clone(&self.room),
            staff: Arc::clone(&self.reading.staff),
            hearing: Arc::new(Awake),
            deliveries: Arc::clone(&self.reading.deliveries),
            decisions: Arc::new(Unasked),
            starts: Arc::new(Unasked),
            stamps: Arc::new(Stamps::of("settings.json".into())),
            files: self.files(),
            clock: Arc::clone(&self.sending.clock),
        };
        match Desk::ask::<PromptRoute, _>(prompting, LEAD, &()).expect("a delivery") {
            Delivery::Carries(messages) => messages
                .iter()
                .map(|received| received.message.envelope.id)
                .collect(),
            Delivery::Nothing => Vec::new(),
            Delivery::Wait(wait) => panic!("no window runs: {wait:?}"),
        }
    }

    /// The developer's answer to the lead's `item`, sent as a notice.
    fn notes(&self, item: MessageId) -> MessageId {
        let note = Resolve::Re {
            item,
            to: "lead-1".to_owned(),
            text: "Yes, build it.".to_owned(),
            notice: true,
            ask: None,
            files: Vec::new(),
            about: None,
        };
        self.resolved(ME, note).id
    }
}

/// When an answer comes, by the shortening of the asker's conversation. The mod asks for the messages when it finds the
/// conversation too long, and again once that is shortened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Comes {
    Before,
    During,
    After,
}

/// Break: let every answer sent as a notice ride, and the asker stands idle with it unread.
#[test]
fn an_answer_sent_as_a_notice_prompts_whoever_asked_for_words() {
    for comes in [Comes::Before, Comes::During, Comes::After] {
        let desk = Desk::new();
        let ask = desk.send(LEAD, "me", "May I build it?");
        let noted = |at| (comes == at).then(|| desk.notes(ask));

        let before = noted(Comes::Before);
        assert_eq!(desk.prompts_lead(), Vec::from_iter(before), "{comes:?}");
        let during = before.or_else(|| noted(Comes::During));
        assert_eq!(desk.prompts_lead(), Vec::from_iter(during), "{comes:?}");
        let after = during.or_else(|| noted(Comes::After));
        assert_eq!(desk.prompts_lead(), Vec::from_iter(after), "{comes:?}");
        assert!(after.is_some(), "{comes:?}");
    }
}

/// Break: prompt for each answer sent as a notice, whatever it answers.
#[test]
fn what_answers_no_ask_for_words_starts_no_turn() {
    let desk = Desk::new();
    let take = AskedAct::Take("T-0001/Menu".parse().expect("a row"));
    let act = desk.asked(LEAD, "me", "Take it.", AnsweredBy::Acts(vec![take]));
    desk.notes(act);
    let line = desk.merge_line("https://github.com/ada/company/pull/12").id;
    desk.notes(line);
    desk.notes(desk.notice(LEAD, "me", "main moved"));

    let marked = desk.send(LEAD, "me", "May I build it?");
    Desk::ask::<TakenRoute, _>(desk.sending.clone(), ME, &marked).expect("marked");
    desk.notes(marked);

    let note = desk
        .room
        .logged(desk.notice(ME, "lead-1", "main moved again"));
    let own = Record::Sent(Sent {
        id: note.id.next(),
        sender: WATCHER.to_owned(),
        name: WATCHER.to_owned(),
        wake: Some(Wake::Ride),
        ..note
    });
    desk.room
        .append(|_| Ok::<_, Never>((vec![own], ())), |_, ()| ())
        .expect("a notice of the watcher's");

    assert_eq!(desk.prompts_lead(), []);
}
