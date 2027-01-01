//! Messages to an action: they wait at it, go to whoever works on it, and an answer goes back to the action it was asked
//! from.

use std::{
    collections::BTreeSet,
    path::PathBuf,
    slice,
    sync::Arc,
};

use co_core::{
    ChangeName,
    CompanyRoles,
    PullRequestRef,
    Refusal,
    TEAM_LEAD,
    TaskId,
};
use co_messages::{
    envelope::{
        AnsweredBy,
        InboxAsk,
        InboxRoute,
        Kind,
        MergeAsk,
        Outgoing,
        ReadRoute,
        SendRoute,
        SentTo,
        ShowRoute,
    },
    members::{
        Reach,
        Staff,
        Standing,
        Told,
    },
    messages::{
        mailroom::{
            AskedResearch,
            Mailroom,
            Runners,
        },
        record::{
            MessageId,
            Sent,
            Settling,
            Teller,
            Until,
            Wake,
        },
        room::Room,
    },
    msg::{
        acted::AskedAct,
        decisions::LogEnd,
        merge::Returned,
        notices::{
            About,
            NoticeError,
            TellsWakes as _,
            UnheardOf,
            WakeNotices,
            WatcherSends,
        },
        taken::TakenRoute,
    },
    queue::Resolve,
};
use co_store::{
    action::{
        Act,
        Action,
        NamedAction,
    },
    order::Subtask,
    publish::Logs,
    settings::SettingsSet,
    store::ReadStore,
};

use crate::resolve::{
    BOSS,
    Desk,
    Fixed,
    LEAD,
    ME,
    OTHER,
    directory,
    re,
};

/// As a person types it.
const TYPED: &str = "T-0001/Menu";
const ROW: &str = "developer/work/T-0001/Menu";
const SECOND: &str = "developer/work/T-0001/Till";
const OVER: &str = "developer/work/T-0001/Old";
/// The request that the work on [`ROW`] is in.
const LINK: &str = "https://github.com/ada/company/pull/12";
const REVIEW: &str = "developer/review/ada/company#12";
const DRAFT: &str = "architect/draft/T-0001/Menu/1";
const RESEARCH: &str = "developer/research/T-0001/Menu";
/// A research that a conversation was given.
const HELD: &str = "developer/research/T-0001/Fees";

/// The staff of a desk, with [`OVER`] ended, no row called `Nowhere`, and every other action open. A lead has the row
/// `Led`, and `other` gave the last verdict of [`REVIEW`].
struct Tasks {
    staff: Arc<dyn Staff>,
    /// Whose chats change their conversation.
    exchanged: BTreeSet<String>,
    /// What comes in as the rows of a task are read.
    beside: Option<Box<dyn Fn() + Send + Sync>>,
    /// What the conversation of [`ME`] is on.
    works_on: Vec<Action>,
}

impl Staff for Tasks {
    fn reach(&self) -> Result<Reach, Refusal> {
        self.staff.reach()
    }

    fn exchanged(&self, _: &SettingsSet) -> Result<BTreeSet<String>, Refusal> {
        Ok(self.exchanged.clone())
    }

    fn works_on(&self, member: &str) -> Result<Vec<Action>, Refusal> {
        let own = self.works_on.iter().filter(|_| member == ME);
        Ok(own.cloned().collect())
    }

    fn researches(&self) -> Result<BTreeSet<Action>, Refusal> {
        Ok([action_of(HELD)].into())
    }

    fn rows(&self, _: &TaskId) -> Result<Vec<String>, Refusal> {
        if let Some(beside) = &self.beside {
            beside();
        }
        Ok(["Menu", "Till"].map(str::to_owned).into())
    }

    fn key(&self, typed: NamedAction) -> Result<Option<Action>, Refusal> {
        Ok(match typed {
            NamedAction::Key(action) => Some(action),
            NamedAction::Row(row) => Some(Action::work("developer", row)),
        })
    }

    fn told(&self, action: &Action, _: &SettingsSet) -> Result<Told, Refusal> {
        let standing = match action.to_string() {
            over if over == action_of(OVER).to_string() => Standing::Over,
            text if text.contains("Nowhere") => Standing::Unknown,
            _ => Standing::Open,
        };
        let instead = match action.to_string() {
            text if text.contains("Led") => Some("lead-1".to_owned()),
            text if text == REVIEW => Some("other".to_owned()),
            _ => None,
        };
        Ok(Told {
            standing,
            lead: Some(LEAD.to_owned()),
            instead,
        })
    }
}

fn action_of(text: &str) -> Action {
    text.parse().expect("an action")
}

fn desk() -> Desk {
    exchanging(&[ME, OTHER])
}

/// A desk where the chats of `exchanged` change their conversation.
fn exchanging(exchanged: &'static [&'static str]) -> Desk {
    let mut desk = Desk::new();
    desk.sending.staff = Arc::new(Tasks {
        staff: Arc::clone(&desk.sending.staff),
        exchanged: exchanged.iter().map(ToString::to_string).collect(),
        beside: None,
        works_on: Vec::new(),
    });
    desk
}

/// Has each member run the actions beside it.
pub(crate) trait Running {
    fn runs(&self, runs: &[(&str, &str)]);

    /// The same, while the seats of the reviews `open` wait for a reader.
    fn runs_beside(&self, runs: &[(&str, &str)], open: &[&str]);
}

/// Which members have what, and which of it their chats run.
trait Having {
    fn has(&self, has: &[(&str, &str)], runs: &[(&str, &str)]);
}

impl Having for Room {
    fn has(&self, has: &[(&str, &str)], runs: &[(&str, &str)]) {
        let mut runners = Runners::default();
        for (action, member) in has {
            runners.has(action_of(action), *member);
        }
        for (action, member) in runs {
            runners.runs(action_of(action), *member);
        }
        let pr = PullRequestRef::linked(LINK).next().expect("a request");
        runners.builds(pr.into(), action_of(ROW));
        let file = PathBuf::from("staff/events.jsonl");
        self.run(runners, Some(LogEnd { file, end: 0 }));
    }
}

impl Running for Room {
    fn runs(&self, runs: &[(&str, &str)]) {
        self.runs_beside(runs, &[]);
    }

    fn runs_beside(&self, runs: &[(&str, &str)], open: &[&str]) {
        let mut runners = Runners::default();
        for (action, member) in runs {
            runners.runs(action_of(action), *member);
        }
        for review in open {
            runners.opens(&action_of(review));
        }
        let file = PathBuf::from("staff/events.jsonl");
        self.run(runners, Some(LogEnd { file, end: 0 }));
    }
}

impl Desk {
    /// The same, where [`ME`] and [`OTHER`] lead no task.
    pub(crate) fn of_workers(mut self) -> Desk {
        let mut directory = directory();
        let leads = [LEAD.to_owned()].into();
        directory.roles.insert(TEAM_LEAD.to_owned(), leads);
        let reach = Reach {
            directory: Arc::new(directory),
        };
        let exchanged = self.sending.settings.now();
        let exchanged = self.sending.staff.exchanged(&exchanged);
        self.sending.staff = Arc::new(Tasks {
            staff: Arc::new(Fixed(reach)),
            exchanged: exchanged.expect("whose chats"),
            beside: None,
            works_on: Vec::new(),
        });
        self
    }

    fn to(&self, from: &'static str, to: &str, kind: Kind) -> Result<SentTo, String> {
        self.says(from, to, kind, "Which base?")
    }

    fn says(
        &self,
        from: &'static str,
        to: &str,
        kind: Kind,
        text: &str,
    ) -> Result<SentTo, String> {
        let outgoing = Outgoing {
            address: to.to_owned(),
            text: text.to_owned(),
            kind,
            about: None,
        };
        Desk::ask::<SendRoute, _>(self.sending.clone(), from, &outgoing)
    }

    /// An ask of [`ME`] to [`OTHER`] that names its row.
    fn names_its_row(&self, row: &str) -> MessageId {
        let text = format!("Which base has {row}?");
        self.says(ME, "other", words(), &text).expect("an ask").id
    }

    pub(crate) fn sends(&self) -> WatcherSends {
        WatcherSends {
            room: Arc::clone(&self.room),
            staff: Arc::clone(&self.sending.staff),
            clock: Arc::clone(&self.sending.clock),
            settings: self.sending.settings.clone(),
        }
    }

    fn texts(&self, who: &str) -> Vec<String> {
        let texts = |mailroom: &Mailroom| {
            let unread = mailroom.inbox(who).unread();
            unread.map(|sent| sent.text.clone()).collect()
        };
        self.room.read(texts)
    }

    fn unread(&self, who: &str) -> Vec<MessageId> {
        let ids = |mailroom: &Mailroom| {
            mailroom.inbox(who).unread().map(|sent| sent.id).collect()
        };
        self.room.read(ids)
    }

    fn queue(&self, who: &str) -> Vec<MessageId> {
        let ids = |mailroom: &Mailroom| {
            mailroom.inbox(who).queue().map(|sent| sent.id).collect()
        };
        self.room.read(ids)
    }

    fn reads(&self, who: &'static str, id: MessageId) {
        let read = Desk::ask::<ReadRoute, _>(self.reading.clone(), who, &vec![id]);
        assert_eq!(read, Ok(vec![id]));
    }
}

fn words() -> Kind {
    Kind::Ask(AnsweredBy::Words)
}

/// Whom a message went to, by name.
trait Named {
    fn names(&self) -> Vec<&str>;
}

impl Named for SentTo {
    fn names(&self) -> Vec<&str> {
        self.to.iter().map(|to| to.name.as_str()).collect()
    }
}

/// Break: look the holder up as the message is sent, and it stays with the one who left.
#[test]
fn unread_mail_and_open_asks_go_with_the_action() {
    let desk = desk();
    desk.room.runs(&[(ROW, ME)]);
    let ask = desk.to(LEAD, TYPED, words()).expect("an ask");
    let notice = desk.to(LEAD, ROW, Kind::Notice).expect("a notice").id;
    assert_eq!(ask.names(), ["me"]);
    assert_eq!(desk.unread(ME), [ask.id, notice]);
    assert_eq!(desk.queue(ME), [ask.id]);

    // Its member reviews now: nothing of the row reaches that conversation.
    desk.room.runs(&[(REVIEW, ME)]);
    assert_eq!(desk.unread(ME), []);
    assert_eq!(desk.queue(ME), []);

    desk.room.runs(&[(REVIEW, ME), (ROW, OTHER)]);
    assert_eq!(desk.unread(OTHER), [ask.id, notice]);
    assert_eq!(desk.queue(OTHER), [ask.id]);
}

/// What was read is in the conversation, which goes with the action. Break: keep the mark by member, and the next one
/// reads it twice; or lose the ask with the mark.
#[test]
fn an_ask_is_read_once_and_stays_open_for_whoever_goes_on() {
    let desk = desk();
    desk.room.runs(&[(ROW, ME)]);
    let ask = desk.to(LEAD, ROW, words()).expect("an ask").id;
    let owed = |room: &Room| {
        let owed = room.read(|mailroom| mailroom.owed_at(&action_of(ROW)));
        owed.into_iter().map(|one| one.id).collect::<Vec<_>>()
    };
    assert_eq!(owed(&desk.room), [], "the hook brings one that is unread");
    desk.reads(ME, ask);

    desk.room.runs(&[(ROW, OTHER)]);
    assert_eq!(desk.unread(OTHER), []);
    assert_eq!(desk.queue(OTHER), [ask]);
    assert_eq!(owed(&desk.room), [ask]);
}

/// Break: fold by who holds it at the time, and a restart, which knows no holder, gives another state.
#[test]
fn a_restart_gives_the_same_mail() {
    let desk = desk();
    desk.room.runs(&[(ROW, ME)]);
    let asks = |text| desk.says(LEAD, ROW, words(), text).expect("an ask").id;
    let read = asks("Which base?");
    desk.reads(ME, read);
    let answered = asks("Which name?");
    desk.reads(ME, answered);
    desk.resolved(ME, re(answered, "lead-1"));
    let unread = asks("Which day?");

    let opened = Room::of(Mailroom::open(&desk.messages()).expect("the log"));
    opened.runs(&[(ROW, OTHER)]);
    opened.read(|mailroom| {
        let mail = mailroom.inbox(OTHER);
        let ids = |sent: &Sent| sent.id;
        assert_eq!(mail.unread().map(ids).collect::<Vec<_>>(), [unread]);
        assert_eq!(mail.queue().map(ids).collect::<Vec<_>>(), [read, unread]);
    });
}

/// Break: ring or count the text of an action as a member's, or tell the sender nothing.
#[test]
fn with_nobody_there_it_waits_and_rings_nobody() {
    let desk = desk();
    let sent = desk.to(LEAD, ROW, words()).expect("an ask");
    assert_eq!(sent.names(), <[&str; 0]>::default());
    let unrun = || desk.room.read(|mailroom| mailroom.unrun().len());
    assert_eq!(unrun(), 0, "a daemon that just began knows of nobody");
    desk.room.runs(&[]);
    assert_eq!(sent.action, Some(action_of(ROW)));
    desk.room.read(|mailroom| {
        assert_eq!(mailroom.unread().len(), 0);
        assert_eq!(mailroom.queues().len(), 0);
        let waits: Vec<MessageId> = mailroom
            .unrun()
            .into_iter()
            .map(|(_, ask)| ask.id)
            .collect();
        assert_eq!(waits, [sent.id]);
        let left: Vec<MessageId> = mailroom.left_open(LEAD).asks;
        assert_eq!(left, [sent.id], "its sender still waits for it");
    });
}

/// Break: move the count only with a record, and the ringer sleeps on when somebody takes the action.
#[test]
fn a_take_of_an_action_with_mail_moves_the_count_that_the_ringer_waits_for() {
    let desk = desk();
    desk.room.runs(&[]);
    let seq = || desk.room.read(Mailroom::seq);
    let before = seq();
    desk.room.runs(&[(SECOND, ME)]);
    assert_eq!(seq(), before, "no mail waits there");
    desk.to(LEAD, ROW, words()).expect("an ask");
    let before = seq();
    desk.room.runs(&[(ROW, ME)]);
    assert!(seq() > before);
}

/// Breaks: answer the member, and the answer comes into the conversation of another piece; or do so where a lead has the row,
/// who reads what waits there.
#[test]
fn an_answer_goes_to_the_action_that_asked() {
    for typed in [TYPED, "T-0001/Led"] {
        let row = format!("developer/work/{typed}");
        let desk = desk();
        desk.room.runs(&[(&row, ME)]);
        let ask = desk.names_its_row(typed);
        desk.room.runs(&[(REVIEW, ME)]);
        let answer = desk.resolved(OTHER, re(ask, typed));
        assert_eq!(answer.action, Some(action_of(&row)));
        assert_eq!(desk.unread(ME), []);
        desk.room.runs(&[(&row, ME)]);
        assert_eq!(desk.unread(ME), [answer.id]);
        assert_eq!(desk.queue(OTHER), []);
    }
}

/// Break: tell the member, whose chat works on something else by then, that the answer to its ask comes later.
#[test]
fn the_word_that_an_answer_comes_later_goes_to_the_action_that_asked() {
    let desk = desk();
    desk.room.runs(&[(ROW, ME)]);
    let ask = desk.names_its_row(TYPED);
    desk.room.runs(&[(REVIEW, ME)]);
    let park = Resolve::Park {
        item: ask,
        until: "T-0002 Menu".parse().expect("a need"),
        reason: "It decides which base.".to_owned(),
    };
    desk.resolve(OTHER, park).expect("a park");
    assert_eq!(desk.unread(ME), []);
    desk.room.runs(&[(ROW, ME)]);
    let told = desk.texts(ME).concat();
    assert!(
        told.starts_with(&format!("other answers {ask} later")),
        "{told}"
    );
}

/// Break: send it to the action all the same, where nobody goes on.
#[test]
fn an_answer_to_an_action_that_is_over_goes_to_the_lead_of_its_task() {
    let desk = desk();
    desk.room.runs(&[(OVER, ME)]);
    let ask = desk.names_its_row("T-0001/Old");
    desk.room.runs(&[]);
    let answer = desk.resolved(OTHER, re(ask, "me"));
    assert_eq!(answer.names(), ["lead-1"]);
}

/// Break: send it to the lead of the task whoever answers, and the lead writes to itself.
#[test]
fn what_the_lead_answers_to_an_action_that_is_over_goes_to_who_asked() {
    let desk = desk();
    desk.room.runs(&[(OVER, ME)]);
    let ask = desk.says(ME, "lead-1", words(), "Is T-0001/Old done?");
    let ask = ask.expect("an ask").id;
    desk.room.runs(&[]);
    let answer = desk.resolved(LEAD, re(ask, "me"));
    assert_eq!(desk.unread(ME), [answer.id]);
}

/// Breaks: answer the member by name where their words name no action, and it comes into whatever they work on next; or guess
/// one of several.
#[test]
fn an_answer_to_an_ask_that_names_no_action_goes_to_the_one_that_its_chat_ran() {
    let desk = desk();
    let asks = |text| desk.says(ME, "other", words(), text).expect("an ask").id;
    desk.room.runs(&[(ROW, ME)]);
    let ask = asks("May the baker go on?");
    desk.room.runs(&[(REVIEW, ME)]);
    let answer = desk.resolved(OTHER, re(ask, "me"));
    assert_eq!(answer.action, Some(action_of(ROW)));
    assert_eq!(desk.unread(ME), []);

    desk.room.runs(&[(ROW, ME), (REVIEW, ME)]);
    let read = desk.unread(ME);
    let ask = asks("May the miller go on?");
    let answer = desk.resolved(OTHER, re(ask, "me"));
    assert_eq!((answer.action, read.len()), (None, 1));
}

/// Breaks: leave it at the review, which nobody takes up again after the verdict; or write to its reader by name.
#[test]
fn the_lead_reads_the_answer_to_a_review_after_its_verdict() {
    let desk = desk();
    let asks = |text: &str| {
        desk.room.runs(&[(REVIEW, ME)]);
        let text = format!("{text} https://github.com/ada/company/pull/12?");
        desk.says(ME, "other", words(), &text).expect("an ask").id
    };
    let ask = asks("Who calls");
    desk.room.runs(&[]);
    let answer = desk.resolved(OTHER, re(ask, "me"));
    assert_eq!(answer.names(), ["lead-1"]);

    let ask = asks("Who tests");
    desk.room.runs_beside(&[], &[REVIEW]);
    let later = desk.resolved(OTHER, re(ask, "me"));
    assert_eq!(
        later.action,
        Some(action_of(REVIEW)),
        "somebody reads it next"
    );
    assert_eq!(desk.unread(ME), []);
}

/// Break: know the row as an address only for an open ask, and a word about a notice from it is refused.
#[test]
fn a_word_about_any_message_from_a_piece_goes_to_that_piece() {
    let desk = desk();
    desk.room.runs(&[(ROW, ME)]);
    let text = "T-0001/Menu waits for its base.";
    let notice = desk.says(ME, "other", Kind::Notice, text);
    let notice = notice.expect("a notice").id;
    let word = desk.resolved(OTHER, re(notice, TYPED));
    assert_eq!(word.action, Some(action_of(ROW)));
    assert_eq!(desk.unread(ME), [word.id]);

    desk.room.runs(&[(ROW, ME), (REVIEW, ME)]);
    let ask = desk
        .says(ME, "other", words(), "Which day?")
        .expect("an ask");
    let refused = desk.resolve(OTHER, re(ask.id, TYPED));
    let refused = refused.expect_err("it names no piece");
    assert!(refused.contains("was not asked from"), "{refused}");
}

/// Break: count what prompts alone; an answer that rides closes its ask all the same.
#[test]
fn an_answer_that_rides_waits_where_nobody_works_as_any_other() {
    let desk = desk();
    desk.room.runs(&[(ROW, ME)]);
    let ask = desk.names_its_row(TYPED);
    desk.room.runs(&[]);
    let Resolve::Re {
        item,
        to,
        text,
        ask,
        files,
        about,
        ..
    } = re(ask, "me")
    else {
        panic!("an answer")
    };
    let rides = Resolve::Re {
        item,
        to,
        text,
        notice: true,
        ask,
        files,
        about,
    };
    let answer = desk.resolved(OTHER, rides).id;
    let ends = desk.sends().end_at(&[(action_of(ROW), None)].into());
    ends.expect("the end");
    let told = desk.over(OTHER);
    assert_eq!(told.len(), 1);
    assert!(told[0].contains(&answer.to_string()), "{}", told[0]);
}

/// Breaks: count open asks alone, and nobody hears of the answer; or name it to somebody who cannot open it.
#[test]
fn an_answer_that_nobody_reads_waits_and_its_sender_hears_of_it_at_the_end() {
    let desk = desk();
    desk.room.runs(&[(ROW, ME)]);
    let ask = desk.names_its_row(TYPED);
    desk.room.runs(&[]);
    let answer = desk.resolved(OTHER, re(ask, "me")).id;
    let waits = || {
        let ids = |mailroom: &Mailroom| {
            let unrun = mailroom.unrun().into_iter();
            unrun.map(|(_, sent)| sent.id).collect::<Vec<_>>()
        };
        desk.room.read(ids)
    };
    assert_eq!(waits(), [answer]);
    let waited = desk.room.read(Mailroom::waited_at);
    assert_eq!(waited, [action_of(ROW)].into());

    let ends = || desk.sends().end_at(&[(action_of(ROW), None)].into());
    ends().expect("the end");
    assert_eq!(waits(), []);
    let told = desk.over(OTHER);
    assert_eq!(told.len(), 1);
    assert!(told[0].contains(&answer.to_string()), "{}", told[0]);
    let shows = |who| Desk::ask::<ShowRoute, _>(desk.reading.clone(), who, &answer);
    assert!(shows(OTHER).is_ok(), "whoever hears of it opens it");
    assert!(shows(ME).is_ok(), "who asked opens the answer");
    assert!(shows(BOSS).is_err());
    ends().expect("the end");
    assert_eq!(desk.over(OTHER).len(), 1, "once");
}

/// Break: keep it by the role in its key, and a member of another role that has the row never reads it.
#[test]
fn mail_of_a_row_is_read_whatever_role_its_key_names() {
    let desk = desk();
    desk.room.runs(&[]);
    let ask = desk.to(LEAD, ROW, words()).expect("an ask").id;
    desk.room.runs(&[("architect/work/T-0001/Menu", ME)]);
    assert_eq!(desk.unread(ME), [ask]);
}

/// Breaks: give the mail of a review to two readers of one role, and who reads it first takes it from the other; or have what
/// the second one asks answered there.
#[test]
fn of_two_readers_of_one_role_the_first_has_the_mail_and_the_second_its_answers() {
    let desk = desk();
    desk.room.runs(&[(REVIEW, ME), (REVIEW, OTHER)]);
    let ask = desk.to(LEAD, REVIEW, words()).expect("an ask");
    assert_eq!(ask.names(), ["me"]);
    assert_eq!(desk.unread(OTHER), []);
    let text = "Who calls https://github.com/ada/company/pull/12?";
    let asked = desk
        .says(OTHER, "lead-1", words(), text)
        .expect("an ask")
        .id;
    let answer = desk.resolved(LEAD, re(asked, "other")).id;
    desk.reads(ME, ask.id);
    assert_eq!(
        (desk.unread(ME), desk.unread(OTHER)),
        (vec![], vec![answer])
    );
}

/// Breaks: ask from no draft, and the answer goes into whatever conversation its author runs then; refuse a message to one that
/// somebody writes; or leave it at a draft that is in.
#[test]
fn a_draft_of_a_design_has_its_mail_while_somebody_writes_it() {
    let desk = desk();
    desk.room.runs(&[(DRAFT, ME)]);
    let ask = desk.names_its_row(TYPED);
    let sent = desk.to(LEAD, DRAFT, words()).expect("an ask").id;
    assert_eq!(desk.unread(ME), [sent]);
    desk.room.runs_beside(&[], &[DRAFT]);
    let answer = desk.resolved(OTHER, re(ask, "me"));
    assert_eq!(answer.action, Some(action_of(DRAFT)));
    assert_eq!(desk.unread(ME), []);

    desk.room.runs(&[(DRAFT, ME)]);
    let ask = desk.names_its_row(TYPED);
    desk.room.runs(&[]);
    let refused = desk.to(LEAD, DRAFT, words()).expect_err("it is in");
    assert!(refused.contains("nobody reads"), "{refused}");
    let answer = desk.resolved(OTHER, re(ask, "me"));
    assert_eq!(answer.names(), ["lead-1"]);
    assert_eq!(desk.unread(ME), []);
}

/// Break: let it wait, and nobody reads it before the next push, which its author holds back for the answer.
#[test]
fn a_message_where_nobody_will_read_it_is_refused_with_whom_to_write_to() {
    let desk = desk();
    desk.room.runs(&[]);
    for (to, why) in [
        (REVIEW, "by other: write to lead-1, who leads its task"),
        ("developer/review/ada/company#13", "write to lead-1"),
        ("T-0001/Led", "send it to lead-1"),
    ] {
        let refused = desk.to(ME, to, words()).expect_err(to);
        assert!(refused.contains(why), "{refused}");
    }
    desk.room.runs_beside(&[], &[REVIEW]);
    desk.to(ME, REVIEW, words()).expect("a seat is open");
    let lead = "team-lead/review/ada/company#12";
    desk.room.runs_beside(&[], &[lead]);
    desk.to(ME, lead, words()).expect_err("a lead has a name");
}

/// Breaks: refuse a question where nobody works on it yet; ring somebody at other work for it; keep it from who comes to it;
/// let one wait for a role that nobody has, or whose chats never change their conversation; or tell its sender of nobody who
/// comes, of who asks there, or of somebody for a notice alone, which has nobody come.
#[test]
fn a_question_waits_for_its_role_in_a_place_of_its_own() {
    let desk = desk();
    desk.room.runs(&[(ROW, ME)]);
    let sent = desk.to(LEAD, RESEARCH, words()).expect("a question");
    assert!(sent.to.is_empty() && sent.passed_over.is_empty());
    let comes = |sent: &SentTo| -> Vec<String> {
        sent.comes.iter().map(ToString::to_string).collect()
    };
    assert_eq!(comes(&sent), ["me", "other"]);
    let own = desk.to(ME, RESEARCH, words()).expect("a question of one");
    assert_eq!(comes(&own), ["other"]);
    let beside = desk.to(LEAD, RESEARCH, words()).expect("the same again");
    assert_eq!(comes(&beside), ["other"], "who asked before does not come");
    let alone = "developer/research/T-0001/Till";
    let notice = desk.to(LEAD, alone, Kind::Notice).expect("a notice");
    assert_eq!(comes(&notice), [""; 0]);
    assert_eq!(desk.unread(ME), []);
    let waits = |desk: &Desk| desk.room.read(Mailroom::unrun_research);
    desk.to(LEAD, RESEARCH, words()).expect("another one");
    let asked = AskedResearch {
        action: action_of(RESEARCH),
        askers: [LEAD.to_owned(), ME.to_owned()].into(),
    };
    assert_eq!(waits(&desk), [asked]);
    desk.room.runs(&[(RESEARCH, OTHER)]);
    assert_eq!(waits(&desk), []);
    assert!(desk.unread(OTHER).contains(&sent.id));
    let refused = desk.to(LEAD, "baker/research/T-0001/Menu", words());
    let refused = refused.expect_err("nobody has the role");
    assert!(refused.contains("the staff has no baker"), "{refused}");
    let desk = exchanging(&[LEAD]);
    let refused = desk.to(LEAD, RESEARCH, words());
    let refused = refused.expect_err("no chat of the role comes to it");
    assert!(refused.contains("exchange.toml"), "{refused}");
}

/// Breaks: let a question open a second research whose file a disk takes for that of the first; or refuse one that is known by
/// just that name.
#[test]
fn a_research_has_one_spelling() {
    let desk = desk();
    let to = |name: &str| {
        let to = format!("developer/research/T-0001/{name}");
        desk.to(LEAD, &to, words())
    };
    for (typed, known) in [("fees", "Fees"), ("menu", "Menu")] {
        let refused = to(typed).expect_err(typed);
        let known =
            format!("differs only in case from developer/research/T-0001/{known}");
        assert!(refused.contains(&known), "{refused}");
        to(&known[known.len() - 4..]).expect("the known one");
    }
    to("Wire").expect("a new one");
    let refused = to("wire").expect_err("one that was asked and not begun");
    assert!(refused.contains("T-0001/Wire"), "{refused}");
    let refused = to("$(id)").expect_err("a name that a shell runs");
    assert!(refused.contains("names no research"), "{refused}");
}

/// Break: look at the known names before the log is held alone, and of two that come at once both go in.
#[test]
fn of_two_spellings_of_a_research_at_once_one_goes_in() {
    let to = |name: &str| Outgoing {
        address: format!("developer/research/T-0001/{name}"),
        text: "Which base?".to_owned(),
        kind: words(),
        about: None,
    };
    let mut desk = desk();
    let (first, wire) = (desk.sending.clone(), to("Wire"));
    desk.sending.staff = Arc::new(Tasks {
        staff: Arc::clone(&desk.sending.staff),
        exchanged: [ME.to_owned()].into(),
        beside: Some(Box::new(move || {
            Desk::ask::<SendRoute, _>(first.clone(), ME, &wire).expect("the first");
        })),
        works_on: Vec::new(),
    });
    let second = Desk::ask::<SendRoute, _>(desk.sending, LEAD, &to("wire"));
    let refused = second.expect_err("the second");
    assert!(refused.contains("T-0001/Wire"), "{refused}");
}

/// Breaks: have a question wait where no chat comes to it; or let it be asked, and paid for, where nobody has the role, where
/// the row can name no research, or where only case tells its name from that of a known one.
#[test]
fn a_question_goes_to_the_role_where_none_of_its_chats_is_exchanged() {
    let reach = desk().sending.staff.reach().expect("the staff");
    let roles = CompanyRoles::default();
    let at = |on: &str, exchanged: &[&str]| {
        let exchanged = exchanged.iter().map(ToString::to_string).collect();
        let known = [action_of(HELD)].into();
        let at = reach.asks_at(&action_of(on), &exchanged, known, &roles);
        at.map_err(|refused| refused.to_string())
    };
    assert_eq!(at(RESEARCH, &[ME]).as_deref(), Ok(RESEARCH));
    assert_eq!(at(RESEARCH, &[LEAD]).as_deref(), Ok("developer"));
    let long = Subtask {
        task: "T-0001".parse().expect("a task"),
        row: "a".repeat(Act::RESEARCH_NAME + 1),
    };
    let long = Action::research("developer", long);
    let long = |exchanged: &str| {
        let exchanged = [exchanged.to_owned()].into();
        let to = reach.asks_at(&long, &exchanged, BTreeSet::new(), &roles);
        to.map_err(|refused| refused.to_string())
    };
    let refused = long(ME).expect_err("its name is none of a research");
    assert!(
        refused.contains("`developer/research/T-0001/<subject>`"),
        "{refused}"
    );
    assert_eq!(long(LEAD).as_deref(), Ok("developer"));
    let refused = at("developer/research/T-0001/fees", &[ME]).expect_err("fees");
    assert!(refused.contains(HELD), "{refused}");
    let refused = at("baker/research/T-0001/Menu", &[ME]);
    let refused = refused.expect_err("nobody has the role");
    assert!(refused.contains("nobody is"), "{refused}");
}

/// Break: let whoever read it end it, and the one who has the row now loses it.
#[test]
fn only_who_works_on_the_action_marks_its_message_taken() {
    let desk = desk();
    desk.room.runs(&[(ROW, ME)]);
    let ask = desk.to(LEAD, ROW, words()).expect("an ask").id;
    desk.reads(ME, ask);
    desk.room.runs(&[(ROW, OTHER)]);
    let marks = |who| Desk::ask::<TakenRoute, _>(desk.sending.clone(), who, &ask);
    assert!(marks(ME).is_err());
    assert_eq!(desk.queue(OTHER), [ask]);
    assert!(marks(OTHER).is_ok());
    assert_eq!(desk.queue(OTHER), []);
}

/// Break: take any text with a slash, and a message waits where nobody ever looks.
#[test]
fn an_action_that_is_over_or_unknown_or_ones_own_takes_no_message() {
    let desk = desk();
    desk.room.runs(&[(ROW, ME)]);
    for (from, to, why) in [
        (LEAD, OVER, "write to the manager"),
        (
            ME,
            OVER,
            "is over, so nobody would read it there: write to lead-1",
        ),
        (LEAD, "T-0001/Nowhere", "no plan has such a row"),
        (ME, ROW, "you work on"),
        (LEAD, "developer/agree/T-0001", "is none"),
        (LEAD, "developer/look/T-0001/Menu", "nobody reads"),
    ] {
        let refused = desk.to(from, to, words()).expect_err(to);
        assert!(refused.contains(why), "{refused}");
    }
}

/// Breaks: let a member's message to a worker through; name no piece to write to; or refuse one to a lead or the manager.
#[test]
fn a_message_to_a_worker_by_name_is_refused_with_the_piece_to_write_to() {
    let desk = desk().of_workers();
    let writes = |from, to: &str| {
        let outgoing = Outgoing::notice(to, format!("The base moved, {to}."));
        Desk::ask::<SendRoute, _>(desk.sending.clone(), from, &outgoing)
    };
    desk.room.runs(&[(ROW, OTHER)]);
    for from in [ME, LEAD, BOSS] {
        for to in ["other", OTHER] {
            let refused = writes(from, to).expect_err("a worker by name");
            assert!(
                refused.contains("other works on T-0001/Menu now: send it there"),
                "{refused}"
            );
            assert!(refused.contains("/research/<task>/"), "{refused}");
        }
    }
    desk.room.runs(&[]);
    let refused = writes(LEAD, "other").expect_err("a worker by name");
    assert!(refused.contains("other works on none now"), "{refused}");
    let refused = writes(LEAD, "developer").expect_err("a role");
    assert!(
        refused.contains("not to a role") && refused.contains("developer/research/"),
        "{refused}"
    );
    assert_eq!(desk.unread(OTHER), []);
    for to in ["lead-1", "manager", ROW, RESEARCH] {
        writes(ME, to).expect(to);
    }
}

/// Breaks: refuse a name or a role where no chat of the role comes to a question, and nobody can be asked anything beside their
/// work; or go by the one member's chat, and a name is open where another of the role would answer the question.
#[test]
fn a_worker_is_written_to_by_name_where_no_chat_of_the_role_is_exchanged() {
    for (exchanged, goes) in [(&[][..], true), (&[LEAD], true), (&[ME], false)] {
        let desk = exchanging(exchanged).of_workers();
        desk.room.runs(&[(ROW, OTHER)]);
        for to in ["other", "developer"] {
            let sent = desk.to(LEAD, to, words());
            assert_eq!(sent.is_ok(), goes, "{to} {exchanged:?}");
        }
        let asked = desk.to(ME, "lead-1", words()).expect("an ask").id;
        let handed = Resolve::Hand {
            item: asked,
            to: "other".parse().expect("a name"),
            text: "Yours.".to_owned(),
        };
        assert_eq!(desk.resolve(LEAD, handed).is_ok(), goes, "{exchanged:?}");
    }
}

/// Break: let `--re` name any message of anybody, and it is a way to a worker by name.
#[test]
fn an_answer_that_answers_nothing_reaches_no_worker_by_name() {
    let desk = desk().of_workers();
    desk.room.runs(&[(ROW, ME)]);
    let asked = desk.to(ME, "lead-1", words()).expect("an ask").id;
    let told = desk.says(ME, "lead-1", Kind::Notice, "The oven is hot.");
    let told = told.expect("a notice").id;
    let rides = Resolve::Re {
        item: told,
        to: "other".to_owned(),
        text: "main".to_owned(),
        notice: true,
        ask: None,
        files: Vec::new(),
        about: None,
    };
    let refused = desk.resolve(LEAD, rides).expect_err("a worker by name");
    assert!(refused.contains("not to a worker by name"), "{refused}");
    let handed = Resolve::Hand {
        item: asked,
        to: "other".parse().expect("a name"),
        text: "Yours.".to_owned(),
    };
    let refused = desk.resolve(LEAD, handed).expect_err("a worker by name");
    assert!(refused.contains("not to a worker by name"), "{refused}");
    desk.resolved(LEAD, re(asked, "me"));
}

/// Break: open it by its address alone, and whoever works on it is refused; or to everybody.
#[test]
fn its_words_open_to_who_works_on_it_and_to_who_read_it() {
    let desk = desk();
    desk.room.runs(&[(ROW, ME)]);
    let id = desk.to(LEAD, ROW, words()).expect("an ask").id;
    let shows = |who| Desk::ask::<ShowRoute, _>(desk.reading.clone(), who, &id).is_ok();
    assert!(shows(ME) && !shows(OTHER));
    desk.reads(ME, id);
    desk.room.runs(&[(ROW, OTHER)]);
    assert!(shows(ME) && shows(OTHER) && !shows(BOSS));
    let all = InboxAsk {
        all: true,
        after: None,
    };
    for who in [ME, OTHER] {
        let mail = Desk::ask::<InboxRoute, _>(desk.reading.clone(), who, &all);
        let ids: Vec<MessageId> = mail
            .expect("the inbox")
            .iter()
            .map(|one| one.message.envelope.id)
            .collect();
        assert_eq!(ids, [id], "{who}");
    }
}

/// Break: leave it open, and its sender waits for good.
#[test]
fn an_ask_at_an_action_that_ended_ends_and_its_sender_hears_so() {
    let desk = desk();
    desk.room.runs(&[]);
    let sent = desk.to(LEAD, ROW, words()).expect("an ask").id;
    let kept = desk.to(LEAD, SECOND, words()).expect("an ask").id;
    desk.sends()
        .end_at(&[(action_of(ROW), None)].into())
        .expect("the asks end");
    desk.room.read(|mailroom| {
        let waits: Vec<MessageId> = mailroom
            .unrun()
            .into_iter()
            .map(|(_, ask)| ask.id)
            .collect();
        assert_eq!(waits, [kept]);
    });
    let told = desk.texts(LEAD);
    assert_eq!(told.len(), 1);
    assert!(told[0].contains(&sent.to_string()), "{}", told[0]);
}

impl Desk {
    /// [`ME`] is a worker whose chat runs nothing now, and has [`ROW`] with [`LINK`] where `has_row`; [`LEAD`] leads.
    fn has_a_worker(&self, has_row: bool) {
        let file = PathBuf::from("staff/events.jsonl");
        self.knows_a_worker(has_row, Some(LogEnd { file, end: 0 }));
    }

    /// The same, with the staff log read as far as `staff`; none while the seats of the reviews are not known.
    fn knows_a_worker(&self, has_row: bool, staff: Option<LogEnd>) {
        let mut runners = Runners::default();
        runners.is_worker(ME);
        runners.all_leads(vec![LEAD.to_owned()]);
        runners.leads("T-0001".parse().expect("a task"), LEAD);
        if has_row {
            let pr = PullRequestRef::linked(LINK).next().expect("a request");
            runners.has(action_of(ROW), ME);
            runners.builds(pr.into(), action_of(ROW));
        }
        self.room.run(runners, staff);
    }

    /// What `who` has unread of actions that are over.
    fn over(&self, who: &str) -> Vec<String> {
        let mut texts = self.texts(who);
        texts.retain(|text| text.contains(" is over, and "));
        texts
    }

    /// What a duty tells [`ME`] of what `on` names, and where it lies.
    fn told_me(&self, text: &str, on: &[&str], acts: &[AskedAct]) -> Sent {
        let on = on.iter().map(|on| on.parse().expect("a row or a request"));
        let on = About::Named(on.collect());
        let sent = self
            .sends()
            .tell((ME, &on, acts), text, Wake::Now, |sent| Sent {
                teller: Some(Teller {
                    duty: "a-duty".to_owned(),
                    of: None,
                }),
                ..sent
            });
        self.room.logged(sent.expect("a word"))
    }
}

/// Break: name what a duty told a member itself among what it read beside that.
#[test]
fn what_a_member_read_beside_a_duty_leaves_out_the_words_of_that_duty() {
    let desk = desk();
    let told = desk.told_me("Write how far it is.", &[], &[]);
    let (own, at) = (told.id, told.at);
    let other = desk.to(LEAD, ME, words()).expect("a word").id;
    desk.room.mark_read(ME, &[own, other], at).expect("read");
    let beside = |duty| desk.room.read_beside(duty, ME, at).expect("they read");
    assert_eq!(beside("a-duty"), [other]);
    assert_eq!(beside("another"), [own, other]);
}

/// Break: leave out what the duty told it before that moment too: the word of an earlier loan names messages, and nobody else
/// tells of them.
#[test]
fn an_earlier_word_of_the_duty_that_is_read_later_is_named() {
    let desk = desk();
    let earlier = desk.told_me("It read M-0007 meanwhile.", &[], &[]);
    let since: co_core::At = "2099-01-01T00:00:00+00:00".parse().expect("a moment");
    assert!(earlier.at < since);
    let marked = desk.room.mark_read(ME, &[earlier.id], since);
    assert_eq!(marked.expect("read"), [earlier.id]);
    let read = desk
        .room
        .read_beside("a-duty", ME, since)
        .expect("they read");
    assert_eq!(read, [earlier.id]);
}

/// Breaks: send it to the member, whose chat works on something else; guess between two pieces, which their lead can tell; or go
/// by the text of a duty that says itself whom its word is for.
#[test]
fn what_the_watcher_says_of_a_piece_lies_at_that_piece() {
    let desk = desk().of_workers();
    desk.room.has(&[(ROW, ME), (SECOND, ME)], &[(SECOND, ME)]);
    let at = |text: &str, on: &[&str]| desk.told_me(text, on, &[]).to.concat();
    assert_eq!(
        at("T-0001 row `Menu` has a red check.", &["T-0001/Menu"]),
        ROW
    );
    assert_eq!(at("Your request has a red check.", &[LINK]), ROW);
    assert_eq!(
        at("Run 7 failed, as T-0001/Till did.", &["T-0001/Menu"]),
        ROW
    );
    assert_eq!(desk.unread(ME), [], "its chat works on something else");

    for (text, on, to, why) in [
        (
            "It waits.",
            &["T-0001/Menu", "T-0001/Till"][..],
            LEAD,
            "two of its pieces",
        ),
        (
            "It is free.",
            &["T-0001/Other"],
            "developer/work/T-0001/Other",
            "a row that somebody will take",
        ),
        ("It is over.", &["T-0001/Old"], LEAD, "a row that is over"),
        (
            "Do you still work on T-0001/Menu?",
            &[],
            LEAD,
            "no piece, and nobody writes to a worker by name",
        ),
    ] {
        assert_eq!(at(text, on), to, "{why}");
    }
}

/// Breaks: send what a chat has to do itself to a lead; leave a word whose time runs out at a row that nobody reads; or take it
/// from the row that its builder's chat runs.
#[test]
fn a_word_of_the_chat_reaches_it_and_an_urgent_one_whoever_reads() {
    let desk = desk().of_workers();
    desk.room.has(&[(ROW, ME), (SECOND, ME)], &[(SECOND, ME)]);
    let on = |row: &str| BTreeSet::from([row.parse().expect("a row")]);
    for (about, to) in [
        (About::Chat, ME),
        (About::Soon(on("T-0001/Menu")), LEAD),
        (About::Soon(on("T-0001/Till")), SECOND),
        (About::Soon(BTreeSet::new()), LEAD),
    ] {
        let said = desk
            .sends()
            .tell((ME, &about, &[]), "It ends.", Wake::Now, |sent| sent);
        let sent = desk.room.logged(said.expect("a word"));
        assert_eq!(sent.to, [to], "{about:?}");
    }
}

/// Break: write by name to a worker while nobody knows yet who works on what, and it is read at other work.
#[test]
fn a_worker_is_told_nothing_before_it_is_known_who_works_on_what() {
    let desk = desk().of_workers();
    let on = About::Named(BTreeSet::from(["T-0001/Menu".parse().expect("a row")]));
    let tell = |to: &str| {
        let sends = desk.sends();
        sends.tell((to, &on, &[]), "It is late.", Wake::Now, |sent| sent)
    };
    assert!(matches!(tell(ME), Err(NoticeError::Unplaced)));
    tell(LEAD).expect("a lead is written to by name");
    desk.room.has(&[(ROW, ME)], &[]);
    let sent = tell(ME).expect("a word");
    assert_eq!(desk.room.logged(sent).to, [ROW]);
}

/// Break: hold it as one of a piece until it is known who works on what, and it holds up each word behind it, though a lead
/// reads it either way.
#[test]
fn a_word_to_a_worker_that_names_no_piece_goes_to_a_lead_at_once() {
    let desk = desk().of_workers();
    let word = (ME, &About::default(), &[][..]);
    let sent = desk
        .sends()
        .tell(word, "It is late.", Wake::Now, |sent| sent);
    assert_eq!(desk.room.logged(sent.expect("a word")).to, [LEAD]);
}

/// Breaks: tell the worker by name that its merge line ended, whose chat runs something else; or do so while the seats of the
/// reviews are not known.
#[test]
fn the_end_of_a_workers_merge_line_goes_to_its_row_or_a_lead() {
    let read = || {
        let file = PathBuf::from("staff/events.jsonl");
        Some(LogEnd { file, end: 0 })
    };
    let cases = [
        (true, read(), ROW),
        (false, read(), LEAD),
        (false, None, LEAD),
    ];
    for (has_row, staff, to) in cases {
        let desk = desk();
        let pr = PullRequestRef::linked(LINK).next().expect("a request");
        let line = MergeAsk {
            pr: pr.clone(),
            sha: "abc".to_owned(),
            tested_on: "fed".to_owned(),
            unnamed: None,
            by_itself: None,
        };
        let line = desk.to(ME, BOSS, Kind::Ask(AnsweredBy::Merge(line)));
        let line = line.expect("a merge line").id;
        let is_known = staff.is_some();
        desk.knows_a_worker(has_row, staff);
        let at = "2099-01-01T00:00:00+00:00".parse().expect("a moment");
        desk.room
            .settle(&pr, at, Settling::Closed)
            .expect("a settle");
        let ended = desk.room.logged(line.next());
        assert!(ended.text.contains("closed unmerged"), "{}", ended.text);
        assert_eq!(ended.to, [to], "{has_row}, {is_known}");
    }
}

/// Breaks: tell a worker by name what became of a message of theirs, whose chat runs something else by then; or refuse to post
/// a notice at a piece of work.
#[test]
fn what_became_of_a_workers_message_is_told_at_its_row_or_to_a_lead() {
    let ended = |desk: &Desk| {
        desk.sends()
            .end_at(&[(action_of(SECOND), None)].into())
            .expect("the end");
    };
    let unheard = |desk: &Desk| {
        let folder = tempfile::tempdir().expect("a folder");
        let notices = WakeNotices {
            room: Arc::clone(&desk.room),
            staff: Arc::clone(&desk.sending.staff),
            clock: Arc::clone(&desk.sending.clock),
            store: Arc::new(ReadStore::folder(folder.path().join("tasks"))),
            publish_logs: Logs {
                daemon: "/daemon.log".into(),
                commands: "/commands.log".into(),
            },
            told: Arc::default(),
        };
        let ask = UnheardOf {
            member: OTHER.parse().expect("a session"),
            ids: desk.unread(OTHER),
        };
        assert_eq!(notices.unheard(ask).expect("a notice").len(), 1);
    };
    let returned = |desk: &Desk| {
        let pr = PullRequestRef::linked(LINK).next().expect("a request");
        let line = |mailroom: &Mailroom| mailroom.last_merge_lines(&pr).next().cloned();
        let line = desk.room.read(line).expect("a merge line");
        let told = desk.sending.return_merge(&line, Returned::Unsaid);
        told.expect("a notice");
    };
    let merge = MergeAsk {
        pr: PullRequestRef::linked(LINK).next().expect("a request"),
        sha: "abc".to_owned(),
        tested_on: "fed".to_owned(),
        unnamed: None,
        by_itself: None,
    };
    let text = "Which base has T-0001/Menu?";
    type Happens<'a> = &'a dyn Fn(&Desk);
    let cases: [(&str, Kind, Happens<'_>); 3] = [
        (SECOND, words(), &ended),
        ("other", words(), &unheard),
        (BOSS, Kind::Ask(AnsweredBy::Merge(merge)), &returned),
    ];
    for (address, kind, happens) in cases {
        for (has_row, to) in [(true, ROW), (false, LEAD)] {
            let desk = desk();
            let sent = desk.says(ME, address, kind.clone(), text);
            let sent = sent.expect("a message").id;
            desk.has_a_worker(has_row);
            happens(&desk);
            let told = desk.room.logged(sent.next());
            assert_eq!(told.to, [to], "{address}, {has_row}: {}", told.text);
        }
    }
}

/// Break: name a message to a lead in place of the worker who sent it, and nobody who hears of it can open it.
#[test]
fn a_lead_reads_the_words_of_a_workers_message_that_nobody_read() {
    let desk = desk();
    let sent = desk.to(ME, SECOND, words()).expect("a message").id;
    desk.has_a_worker(false);
    let ends = desk.sends().end_at(&[(action_of(SECOND), None)].into());
    ends.expect("the end");
    let told = desk.room.logged(sent.next());
    assert_eq!(told.to, [LEAD]);
    assert!(told.text.contains("> Which base?"), "{}", told.text);
}

/// Break: leave the words out where the action that is over names no row, though the lead of the sender's own row hears of it.
#[test]
fn a_lead_reads_the_words_of_a_message_to_a_review_from_a_row_that_its_sender_left() {
    let desk = desk();
    desk.room.runs_beside(&[(ROW, ME)], &[REVIEW]);
    let sent = desk.to(ME, REVIEW, words()).expect("a message").id;
    assert_eq!(desk.room.logged(sent).from, Some(action_of(ROW)));
    desk.has_a_worker(false);
    let ends = desk.sends().end_at(&[(action_of(REVIEW), None)].into());
    ends.expect("the end");
    let told = desk.room.logged(sent.next());
    assert_eq!(told.to, [LEAD]);
    assert!(told.text.contains("> Which base?"), "{}", told.text);
}

/// [`ME`] has a row too that no conversation was given yet, and asks from the question that its chat answers. Breaks: go by the row
/// that waits for the answer, or by the one that the text names, and the answer lies where the asker's conversation reads nothing;
/// look only at the first question of the conversation, which somebody else answers by now; or go by one once the chat answers it no more.
#[test]
fn an_answer_lies_at_the_question_that_its_asker_worked_on() {
    for (runs, to) in [
        (&[(ROW, ME), (HELD, ME)][..], HELD),
        (&[(ROW, ME)][..], ROW),
    ] {
        let mut desk = desk();
        desk.sending.staff = Arc::new(Tasks {
            staff: Arc::clone(&desk.sending.staff),
            exchanged: [ME.to_owned(), OTHER.to_owned()].into(),
            beside: None,
            works_on: vec![action_of(RESEARCH), action_of(HELD)],
        });
        desk.room.runs(runs);
        let asks = Outgoing {
            address: "other".to_owned(),
            text: "Which base has T-0001/Menu?".to_owned(),
            kind: words(),
            about: Some("T-0001/Menu".parse().expect("a row")),
        };
        let asked = Desk::ask::<SendRoute, _>(desk.sending.clone(), ME, &asks);
        let asked = asked.expect("an ask").id;
        let answer = desk.resolved(OTHER, re(asked, "me")).id;
        assert_eq!(desk.room.logged(answer).to, [to]);
    }
}

/// Break: know a piece before it is known who works on what, and the message lies where nobody was found to look.
#[test]
fn before_it_is_known_who_works_on_what_the_member_itself_hears() {
    let desk = desk();
    assert_eq!(desk.told_me("It is late.", &["T-0001/Menu"], &[]).to, [ME]);
}

/// Breaks: send a call for a review to its reader by name, whose chat runs something else; or send an author who reviews its own
/// request the calls into its work.
#[test]
fn an_ask_for_a_verdict_lies_at_the_review_wherever_its_reader_works() {
    let desk = desk().of_workers();
    let pr: PullRequestRef = LINK.parse().expect("a request");
    let acts = [AskedAct::Verdict(pr.into())];
    let text = format!("{LINK} waits for your review.");
    let at = || desk.told_me(&text, &[LINK], &acts).to.concat();
    desk.room.has(&[(ROW, ME), (REVIEW, ME)], &[(REVIEW, ME)]);
    assert_eq!(at(), REVIEW);
    desk.room.has(&[(ROW, ME), (REVIEW, ME)], &[(ROW, ME)]);
    assert_eq!(at(), REVIEW);
    desk.room.has(&[(ROW, ME)], &[(ROW, ME)]);
    assert_eq!(at(), LEAD, "it is no word for the work of its author");
}

/// Breaks: find the ask by whose chat runs the review, and a reader that works on something else loses its seat; find it for
/// a member that never read it; or take back only what lies where somebody works.
#[test]
fn the_ask_of_who_took_a_review_is_found_and_taken_back_wherever_its_reader_works() {
    let desk = desk();
    let review = action_of(REVIEW);
    let text = "Review it.";
    let change: ChangeName = LINK.parse::<PullRequestRef>().expect("a request").into();
    let acts = [AskedAct::Verdict(change.clone())];
    desk.room.has(&[(REVIEW, ME)], &[]);
    let taken = desk.sends().ask_read(ME, Some(&review), text, &acts);
    let taken = taken.expect("an ask");
    assert_eq!(desk.room.logged(taken).to, [REVIEW]);
    let called = |who: &str| {
        let ask = |mailroom: &Mailroom| {
            mailroom
                .called(who, Some(&review), slice::from_ref(&change))
                .map(|sent| sent.id)
        };
        desk.room.read(ask)
    };
    assert_eq!(called(ME), Some(taken));
    assert_eq!(called(OTHER), None);
    desk.sends().take_back(text).expect("the end");
    assert_eq!(called(ME), None);
}

/// Break: send the word of a parked ask that came back to a lead, who has it in no queue, and its member sleeps on.
#[test]
fn a_parked_ask_that_names_no_row_comes_back_to_its_member() {
    for (text, to) in [("Which day is it?", ME), ("Which day is T-0001/Menu?", ROW)] {
        let desk = desk();
        let pr: PullRequestRef = LINK.parse().expect("a request");
        let parked = desk.says(LEAD, "me", words(), text).expect("an ask").id;
        let park = Resolve::Park {
            item: parked,
            until: Until::Settled(pr.clone()),
            reason: "It waits.".to_owned(),
        };
        desk.resolve(ME, park).expect("a park");
        desk.has_a_worker(true);
        let at = "2099-01-01T00:00:00+00:00".parse().expect("a moment");
        let settled = desk.room.settle(&pr, at, Settling::Closed);
        assert!(settled.expect("a settle"));
        // Behind the word to its asker that it is parked.
        let back = desk.room.logged(parked.next().next());
        assert!(back.text.contains("Back in your queue"), "{}", back.text);
        assert_eq!(back.to, [to], "{text}");
    }
}

/// Break: let whoever works there give it to somebody else, and it leaves the piece that it is about.
#[test]
fn an_ask_at_a_piece_is_neither_handed_on_nor_parked() {
    let desk = desk();
    desk.room.runs(&[(ROW, ME)]);
    let item = desk.to(LEAD, ROW, words()).expect("an ask").id;
    let hand = Resolve::Hand {
        item,
        to: "other".parse().expect("a name"),
        text: "Yours.".to_owned(),
    };
    let park = Resolve::Park {
        item,
        until: "https://github.com/ada/company/pull/9"
            .parse()
            .expect("a wait"),
        reason: "It waits.".to_owned(),
    };
    for resolve in [hand, park] {
        let refused = desk.resolve(ME, resolve).expect_err("it stays");
        assert!(
            refused.contains("nobody hands it on or parks it"),
            "{refused}"
        );
    }
    assert_eq!(desk.queue(ME), [item]);
}

/// Breaks: call a reader that is on its way to a review by name; or not find that call at the review, and call the next one.
#[test]
fn a_call_for_a_review_lies_there_while_its_reader_is_on_the_way() {
    let desk = desk();
    let review = action_of(REVIEW);
    let mut runners = Runners::default();
    runners.has(review.clone(), ME);
    runners.comes(&review, ME);
    let file = PathBuf::from("staff/events.jsonl");
    desk.room.run(runners, Some(LogEnd { file, end: 0 }));
    let pr: PullRequestRef = LINK.parse().expect("a request");
    let acts = [AskedAct::Verdict(pr.into())];
    let text = format!("{LINK} waits for your review.");
    let sent = desk.sends().ask(ME, &text, &acts, Wake::Now);
    let sent = desk.room.logged(sent.expect("a call"));
    assert_eq!(sent.to, [REVIEW]);
    assert_eq!(desk.unread(ME), [], "it is not there yet");
    let called = |who: &str| {
        desk.room.read(|mailroom| {
            let ask = mailroom.called(who, Some(&review), &[]);
            ask.map(|sent| sent.id)
        })
    };
    assert_eq!(called(ME), Some(sent.id));
    assert_eq!(called(OTHER), None);
}
