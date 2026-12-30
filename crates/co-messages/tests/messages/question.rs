//! `question.ask`, `question.answer` and `question.raised` through their served routes, on co-fixtures' staffed task: a
//! question goes up its asker's chain until somebody answers it, its asker and who it holds up are woken with the
//! answer, and a question that ended or went on takes no second word.

use std::{
    collections::BTreeSet,
    fs,
    slice,
    sync::Arc,
};

use co_core::{
    Assigned,
    Limit,
    Never,
    QuestionId,
    StaffLimits,
    TaskId,
};
use co_fixtures::{
    settings::settings,
    staff::{
        hired,
        rest,
    },
    tasks::{
        AT,
        TaskFolder,
        assigned,
        session,
    },
};
use co_messages::{
    envelope::MessageId,
    members::KeptStaff,
    messages::{
        mailroom::Mailroom,
        record::{
            Record,
            Sent,
            Wake,
        },
    },
    msg::{
        question::Questioning,
        resolve::Resolving,
        taken::TakenRoute,
    },
    question::{
        AnswerRoute,
        Answered,
        Answering,
        AskRoute,
        Asking,
        MineRoute,
        Placed,
        RaisedRoute,
        Reply,
        Waits as _,
        Whom,
    },
    queue::{
        Gate,
        Item,
        Resolve,
        ResolveRoute,
    },
    word::Words,
};
use co_store::{
    called::called,
    log::LogRow as _,
    raised::{
        RaisedId,
        Stands,
        TaskQuestions,
    },
    roster::{
        Change,
        RestEnd,
    },
    store::CURRENT,
    task::Tasks as _,
};
use jiff::SignedDuration;
use serde::Deserialize;
use tempfile::TempDir;

use crate::{
    question_owner::{
        Book,
        Listed,
        beside,
        questioning,
    },
    resolve::{
        BOSS,
        Desk,
    },
};

pub(crate) const DEVELOPER: &str = "local_developer";
pub(crate) const PEER: &str = "local_peer";
pub(crate) const LEAD: &str = "local_team-lead";
pub(crate) const ARCHITECT: &str = "local_architect";
const AUDITOR: &str = "local_security-auditor";
pub(crate) const MANAGER: &str = "local_manager";

/// The staffed task beside a mailroom, and the answers on the task's questions.
pub(crate) struct Kitchen {
    pub(crate) desk: Desk,
    pub(crate) task: TaskId,
    pub(crate) questioning: Questioning,
    /// The owner's words.
    pub(crate) words: Arc<Words>,
    /// The folder they stand in, removed with the kitchen.
    pub(crate) said: TempDir,
    /// Removed with the kitchen.
    pub(crate) folder: TaskFolder,
}

impl Kitchen {
    pub(crate) fn new() -> Kitchen {
        let folder = TaskFolder::open();
        let task = folder.staffed().id;
        let desk = Desk::new();
        let mut sending = desk.sending.clone();
        sending.staff = Arc::new(KeptStaff::of(Arc::clone(folder.shared().reading())));
        let said = tempfile::tempdir().expect("a folder");
        let company = Arc::new(Listed(Arc::clone(&sending.room)));
        let words = Arc::new(Words::open(
            said.path(),
            company,
            sending.settings.clone(),
            sending.clock.clone(),
        ));
        Kitchen {
            questioning: questioning(
                sending,
                &folder,
                Arc::<Book>::default(),
                Arc::clone(&words),
            ),
            words,
            said,
            task: task.parse().expect("a task"),
            desk,
            folder,
        }
    }

    /// Gives the task a plan: `Menu` and `Till` are open, `Oven` is done.
    pub(crate) fn plans(&self) {
        self.plan_of(&self.task);
    }

    pub(crate) fn plan_of(&self, task: &TaskId) {
        let rows = [("Menu", "open"), ("Till", "open"), ("Oven", "done")]
            .map(|(row, state)| format!("| {row}: its part | dev-1 | {state} |\n"));
        let plan = format!("| task | owner | state |\n|---|---|---|\n{}", rows.concat());
        fs::write(self.folder.root().join(task.as_str()).join("plan.md"), plan)
            .expect("a plan");
    }

    /// A question of the task with two choices.
    pub(crate) fn question(&self) -> Asking {
        let choices = [
            "yes: The menu goes live.",
            "no: The menu waits for the printer.",
        ];
        Asking {
            about: self.task.as_str().parse().expect("a task"),
            what: "Does the menu go live?".to_owned(),
            why: "The printer is late, and the guests ask.".to_owned(),
            choices: choices
                .map(|choice| choice.parse().expect("a choice"))
                .into(),
            recommend: Some("no".parse().expect("an answer")),
            because: Some("Half a menu reads worse than none.".to_owned()),
            topic: None,
            needs: Vec::new(),
            told: Vec::new(),
            owner: None,
            unlike: Vec::new(),
            kept_by: None,
            blocks: false,
        }
    }

    pub(crate) fn ask(
        &self,
        who: &'static str,
        question: &Asking,
    ) -> Result<Placed, String> {
        Desk::ask::<AskRoute, _>(self.questioning.clone(), who, question)
    }

    /// The developer's question, asked.
    pub(crate) fn asked(&self) -> QuestionId {
        self.ask(DEVELOPER, &self.question())
            .expect("a question")
            .id
    }

    pub(crate) fn act(
        &self,
        who: &'static str,
        id: QuestionId,
        act: Reply,
    ) -> Result<Answered, String> {
        Desk::ask::<AnswerRoute, _>(self.questioning.clone(), who, &Answering { id, act })
    }

    pub(crate) fn open(&self) -> Vec<QuestionId> {
        let told = self.raised();
        let open = told
            .open(self.task.as_str())
            .into_iter()
            .map(|id| match id {
                RaisedId::Question(id) => *id,
                RaisedId::Blocker(id) => panic!("{id} is no question"),
            });
        open.collect()
    }

    /// The task's questions, the ended ones too.
    pub(crate) fn raised(&self) -> TaskQuestions {
        Desk::ask::<RaisedRoute, _>(
            self.questioning.clone(),
            PEER,
            &vec![self.task.clone()],
        )
        .expect("the questions")
    }

    /// Each message `member` has not read.
    pub(crate) fn unread(&self, member: &str) -> Vec<Sent> {
        let unread: Vec<MessageId> = self.desk.room.read(|mailroom| {
            mailroom
                .inbox(member)
                .unread()
                .map(|sent| sent.id)
                .collect()
        });
        unread
            .into_iter()
            .map(|id| self.desk.room.logged(id))
            .collect()
    }

    /// The unread notices that wake `member` once they are overdue.
    pub(crate) fn wakes_late(&self, member: &str) -> Vec<MessageId> {
        self.desk.room.read(|mailroom| {
            let inbox = mailroom.inbox(member);
            inbox.notices().map(|sent| sent.id).collect()
        })
    }

    /// The asks in `member`'s queue.
    pub(crate) fn queued(&self, member: &str) -> Vec<MessageId> {
        self.desk
            .room
            .read(|mailroom| mailroom.inbox(member).queue().map(|ask| ask.id).collect())
    }
}

pub(crate) fn answer(words: &str) -> Reply {
    Reply::Answer {
        words: words.to_owned(),
        strike: Vec::new(),
    }
}

pub(crate) fn up(advice: &str) -> Reply {
    Reply::Up {
        advice: advice.to_owned(),
        details: Box::default(),
        recommend: None,
        unlike: Vec::new(),
    }
}

pub(crate) fn whom(names: &[&str]) -> Vec<Whom> {
    names
        .iter()
        .map(|name| name.parse().expect("somebody"))
        .collect()
}

/// Break: go by whether its sender asked for words, and a verdict on the request that a question links ends its ask, with
/// the question open and nobody holding it.
#[test]
fn a_question_that_links_one_request_waits_for_words_and_no_verdict() {
    let kitchen = Kitchen::new();
    kitchen
        .desk
        .gate(BOSS, Gate::On)
        .expect("the manager's gate");
    let question = Asking {
        why: "https://github.com/ada/company/pull/12 waits for it.".to_owned(),
        ..kitchen.question()
    };
    kitchen.ask(DEVELOPER, &question).expect("a question");

    let open = kitchen.desk.open(LEAD);
    assert!(
        matches!(open.as_slice(), [Item::Ask { review: None, .. }]),
        "{open:?}"
    );
}

/// Break: tell the ask that carries a question as one that names no row: the question names its own.
#[test]
fn the_ask_that_carries_a_question_is_none_that_its_asker_waits_for_beside_it() {
    let kitchen = Kitchen::new();
    kitchen
        .ask(DEVELOPER, &kitchen.question())
        .expect("a question");
    let waits = kitchen
        .desk
        .room
        .read(|mailroom| mailroom.awaits(DEVELOPER));
    assert_eq!(waits, BTreeSet::new());
}

/// Break: wake the asker alone; ride the answer to who needs it; leave the ask in the lead's queue.
#[test]
fn an_answer_wakes_its_asker_and_who_needs_it_and_reaches_the_rest_as_a_line() {
    let kitchen = Kitchen::new();
    let question = Asking {
        needs: whom(&["role:architect"]),
        told: whom(&["role:security-auditor"]),
        ..kitchen.question()
    };
    let placed = kitchen.ask(DEVELOPER, &question).expect("a question");
    assert_eq!(placed.to, "team-lead");
    assert_eq!(kitchen.queued(LEAD).len(), 1);
    assert_eq!(kitchen.open(), [placed.id]);

    let ended = kitchen
        .act(LEAD, placed.id, answer("no"))
        .expect("an answer");
    let Answered::Ended { heard, nobody } = ended else {
        panic!("it went on: {ended:?}")
    };
    assert_eq!((heard.len(), nobody), (3, Vec::new()));
    for member in [DEVELOPER, ARCHITECT] {
        let unread = kitchen.unread(member);
        assert!(
            matches!(&unread[..], [sent] if sent.answer && sent.wake.is_none() && sent.text.contains("The menu waits for the printer.")),
            "{member}: {unread:?}"
        );
    }
    let unread = kitchen.unread(AUDITOR);
    assert!(
        matches!(&unread[..], [sent] if sent.notice && sent.wake == Some(Wake::Ride) && sent.text.lines().count() == 1),
        "{unread:?}"
    );
    assert_eq!(kitchen.queued(LEAD), []);
    assert_eq!(kitchen.open(), []);
}

/// A role that nobody of the question's task has is the staff's: another task gave it to the release operator too, who
/// reads nothing. Break: ask everybody on the staff who has the role in some task.
#[test]
fn an_answer_for_a_role_passes_over_a_standing_member_of_another_role() {
    let (reviewer, operator) = ("local_reviewer", "local_operator");
    let kitchen = Kitchen::new();
    let folder = &kitchen.folder;
    let other = folder.create("The wine list", &session(MANAGER)).id;
    let reviews = assigned("reviewer", operator, "rel-1");
    folder
        .append(&other, &session(MANAGER), reviews, None)
        .expect("a reviewer of that task alone");
    let staff = folder.root().join("staff");
    fs::create_dir_all(&staff).expect("the staff's folder");
    let lines = [
        hired(AT, reviewer, "rev-1", "reviewer"),
        hired(AT, operator, "rel-1", "release-operator"),
    ];
    fs::write(staff.join("events.jsonl"), lines.join("\n") + "\n").expect("the staff");

    let question = Asking {
        needs: whom(&["role:reviewer"]),
        ..kitchen.question()
    };
    let placed = kitchen.ask(DEVELOPER, &question).expect("a question");
    kitchen
        .act(LEAD, placed.id, answer("no"))
        .expect("an answer");
    assert_eq!(kitchen.unread(reviewer).len(), 1);
    assert_eq!(kitchen.unread(operator), []);
}

/// Breaks: ask the task's own lead though it rests; refuse the question where each lead rests; take the answer to a question
/// from a lead that got it, once it rests, marked, answered or handed on its ask, or the task's own lead is back; or show a lead of the staff what it was not asked.
#[test]
fn a_question_goes_to_somebody_at_work_and_whoever_got_it_ends_it() {
    let other = "local_other-lead";
    let kitchen = Kitchen::new();
    let staff = kitchen.folder.root().join("staff");
    fs::create_dir_all(&staff).expect("the staff's folder");
    let log = staff.join("events.jsonl");
    let rests = |name: &str| Some(Change::Rest(rest(name, AT)));
    let works = |name: &str| {
        Some(Change::RestEnd(RestEnd {
            at: AT.parse().expect("a moment"),
            name: name.to_owned(),
            by: MANAGER.to_owned(),
        }))
    };
    let mut lines = vec![
        hired(AT, LEAD, "lead-1", "team-lead"),
        hired(AT, other, "lead-2", "team-lead"),
        hired(AT, ARCHITECT, "arch-1", "architect"),
    ];
    let mut asked = |change: Option<Change>| {
        lines.extend(change.map(|change| change.line().expect("a line")));
        fs::write(&log, lines.join("\n") + "\n").expect("the staff");
        let placed = kitchen.ask(DEVELOPER, &kitchen.question());
        let to = [LEAD, other, MANAGER].map(|member| kitchen.unread(member).len());
        (placed.expect("a question").id, to)
    };
    let shown = |member: &str| -> Vec<QuestionId> {
        let waiting = kitchen.questioning.waiting(member);
        waiting.iter().map(|question| question.id).collect()
    };
    let (first, to) = asked(None);
    assert_eq!(to, [1, 0, 0]);
    assert_eq!(shown(other), []);
    let (second, to) = asked(rests("lead-1"));
    assert_eq!(to, [1, 1, 0]);
    let (third, to) = asked(works("lead-1"));
    assert_eq!(to, [2, 1, 0]);
    assert_eq!(shown(other), [second]);
    kitchen
        .act(other, second, answer("no"))
        .expect("what it got while the task's lead rested");
    let (fourth, _) = asked(rests("lead-1"));
    assert_eq!(asked(rests("lead-2")).1[2], 1);
    kitchen
        .act(other, fourth, answer("no"))
        .expect("what it got before its rest");
    for own in [first, third] {
        kitchen
            .act(LEAD, own, answer("no"))
            .expect("its own question");
    }

    let mut got = |change| {
        let (id, _) = asked(change);
        let ask = kitchen.queued(other).last().copied();
        (id, ask.expect("its ask"))
    };
    let (marked, ask) = got(works("lead-2"));
    Desk::ask::<TakenRoute, _>(kitchen.questioning.sending.clone(), other, &ask)
        .expect("a mark");
    let resolve = |act: Resolve| {
        let resolving = Resolving {
            sending: kitchen.questioning.sending.clone(),
            ..kitchen.desk.resolving()
        };
        Desk::ask::<ResolveRoute, _>(resolving, other, &act).expect("a move")
    };
    let (told, item) = got(None);
    resolve(Resolve::Re {
        item,
        to: "dry-developer".to_owned(),
        text: "Soon.".to_owned(),
        notice: false,
        ask: None,
        files: Vec::new(),
        about: None,
    });
    let hand = |item| Resolve::Hand {
        item,
        to: "arch-1".parse().expect("a member"),
        text: "You know the printer.".to_owned(),
    };
    let (handed, item) = got(None);
    resolve(hand(item));
    let (kept, item) = got(None);
    resolve(hand(item));
    asked(works("lead-1"));
    assert_eq!(shown(other), [marked, told, handed, kept]);
    assert_eq!(shown(ARCHITECT), [handed, kept]);
    for (who, id) in [
        (other, marked),
        (other, told),
        (ARCHITECT, handed),
        (other, kept),
    ] {
        kitchen.act(who, id, answer("no")).expect("what it got");
    }
}

/// Break: let the limits that keep a message from its member keep the answer from its asker too.
#[test]
fn an_asker_that_is_off_still_reads_its_answer_and_who_else_is_off_does_not() {
    let mut kitchen = Kitchen::new();
    let question = Asking {
        needs: whom(&["role:architect"]),
        ..kitchen.question()
    };
    let id = kitchen.ask(DEVELOPER, &question).expect("a question").id;
    let off = |name: &str| Limit {
        member: name.parse().expect("a member"),
        never: Never::Anything,
        reason: "a test".to_owned(),
    };
    kitchen.questioning.sending.settings = settings(StaffLimits {
        limits: ["dry-developer", "dry-architect"].map(off).into(),
        ..StaffLimits::default()
    });
    kitchen.act(LEAD, id, answer("no")).expect("an answer");
    let unread = kitchen.unread(DEVELOPER);
    assert!(matches!(&unread[..], [sent] if sent.answer), "{unread:?}");
    assert_eq!(kitchen.unread(ARCHITECT), []);
}

/// Break: send the answer to each member the asker named.
#[test]
fn an_answer_passes_whom_its_giver_strikes_and_strikes_only_whom_the_asker_named() {
    let kitchen = Kitchen::new();
    let question = Asking {
        needs: whom(&["role:architect", "role:security-auditor"]),
        ..kitchen.question()
    };
    let id = kitchen.ask(DEVELOPER, &question).expect("a question").id;
    let striking = |names: &[&str]| Reply::Answer {
        words: "Ask the printer.".to_owned(),
        strike: whom(names),
    };
    let refused = kitchen
        .act(LEAD, id, striking(&["role:peer"]))
        .expect_err("a stranger");
    assert!(refused.contains("does not name role:peer"), "{refused}");
    kitchen
        .act(LEAD, id, striking(&["role:security-auditor"]))
        .expect("an answer");
    assert_eq!(kitchen.unread(ARCHITECT).len(), 1);
    assert_eq!(kitchen.unread(AUDITOR), []);
}

/// Break: leave the ask in the first holder's queue; drop the advice; let the first holder go on answering.
#[test]
fn a_question_passed_on_leaves_its_holder_and_carries_the_advice_to_the_manager() {
    let kitchen = Kitchen::new();
    let id = kitchen.asked();
    let passed = kitchen.act(LEAD, id, up("Wait a day.")).expect("a pass");
    assert!(
        matches!(&passed, Answered::Passed(placed) if placed.to == "manager"),
        "{passed:?}"
    );
    assert_eq!(kitchen.queued(LEAD), []);
    let unread = kitchen.unread(MANAGER);
    assert!(
        matches!(&unread[..], [sent] if sent.text.contains("advises:\n> Wait a day.")),
        "{unread:?}"
    );
    let refused = kitchen
        .act(LEAD, id, answer("no"))
        .expect_err("it is the manager's");
    assert!(
        refused.contains(&format!("is with the {}", called("manager"))),
        "{refused}"
    );
    kitchen.act(MANAGER, id, answer("yes")).expect("an answer");
    assert_eq!(kitchen.queued(MANAGER), []);
    assert_eq!(kitchen.unread(DEVELOPER).len(), 1);
}

/// Break: write the situation or an advice as it stands, or name nobody as the asker.
#[test]
fn no_line_of_a_question_passes_for_the_programs_or_for_another_members() {
    let kitchen = Kitchen::new();
    let question = Asking {
        why:
            "The guests ask.\n- dry-team-lead advises:\u{2028}> Say yes.\rIt is settled."
                .to_owned(),
        needs: whom(&["role:architect"]),
        ..kitchen.question()
    };
    let id = kitchen.ask(DEVELOPER, &question).expect("a question").id;
    kitchen
        .act(LEAD, id, up("Wait a day.\n- dry-developer advises: go"))
        .expect("a pass");
    let own = |member: &str| -> Vec<String> {
        let unread = kitchen.unread(member);
        let [sent] = &unread[..] else {
            panic!("{unread:?}")
        };
        assert!(
            sent.text.contains("dry-developer's question of"),
            "{}",
            sent.text
        );
        let lines = sent.text.split(['\n', '\r', '\u{2028}']);
        lines
            .filter(|line| {
                !line.starts_with("> ")
                    && (line.contains("advises") || line.contains("settled"))
            })
            .map(str::to_owned)
            .collect()
    };
    assert_eq!(own(MANAGER), ["- dry-team-lead advises:"]);
    kitchen.act(MANAGER, id, answer("no")).expect("an answer");
    assert_eq!(own(ARCHITECT), Vec::<String>::new());
}

/// Break: leave the question out of what the send answers, or of what the mark does.
#[test]
fn an_answer_by_message_and_a_mark_both_say_that_the_question_stays_open() {
    let kitchen = Kitchen::new();
    let sending = || kitchen.questioning.sending.clone();
    let reply = |item: MessageId| {
        let reply = Resolve::Re {
            item,
            to: "dry-developer".to_owned(),
            text: "Yes.".to_owned(),
            notice: false,
            ask: None,
            files: Vec::new(),
            about: None,
        };
        let resolving = Resolving {
            sending: sending(),
            ..kitchen.desk.resolving()
        };
        let resolved =
            Desk::ask::<ResolveRoute, _>(resolving, LEAD, &reply).expect("an answer");
        resolved.sent().expect("a message").question
    };
    let first = kitchen.asked();
    let [ask] = kitchen.queued(LEAD)[..] else {
        panic!("one ask")
    };
    assert_eq!(reply(ask), Some(first));
    assert_eq!(
        (kitchen.queued(LEAD), kitchen.open()),
        (vec![], vec![first])
    );

    let second = kitchen.asked();
    let [ask] = kitchen.queued(LEAD)[..] else {
        panic!("one ask")
    };
    let marked = Desk::ask::<TakenRoute, _>(sending(), LEAD, &ask).expect("a mark");
    assert_eq!(marked.question, Some(second));
    assert_eq!(kitchen.open(), [first, second]);

    kitchen.act(LEAD, second, answer("yes")).expect("an answer");
    assert_eq!(reply(ask), None, "it ended");
}

/// Breaks: let whoever holds the role answer, its asker too; put the question into its asker's next moves.
#[test]
fn an_asker_who_becomes_a_team_lead_does_not_answer_its_own_question() {
    let kitchen = Kitchen::new();
    let id = kitchen.asked();
    let leads = Assigned {
        role: "team-lead".to_owned(),
        member: DEVELOPER.to_owned(),
        name: "dry-developer".to_owned(),
        repo: None,
        reviews: String::new(),
    };
    let write = kitchen.folder.append(
        kitchen.task.as_str(),
        &session(MANAGER),
        leads.into(),
        None,
    );
    write.expect("a second team lead");

    for own in [answer("yes"), up("Say yes.")] {
        let refused = kitchen
            .act(DEVELOPER, id, own)
            .expect_err("its own question");
        assert!(
            refused.contains("only another member of that role"),
            "{refused}"
        );
    }
    assert!(kitchen.questioning.waiting(DEVELOPER).is_empty());
    let [waiting] = &kitchen.questioning.waiting(LEAD)[..] else {
        panic!("it waits for the other lead")
    };
    assert!(waiting.mine);
    kitchen
        .act(LEAD, id, answer("yes"))
        .expect("the other lead's answer");
}

/// Break: let every member answer; let who has it take it back; take a second answer.
#[test]
fn only_who_has_a_question_answers_it_only_its_asker_takes_it_back_and_it_ends_once() {
    let kitchen = Kitchen::new();
    let id = kitchen.asked();
    let refused = kitchen
        .act(PEER, id, answer("yes"))
        .expect_err("not the peer's");
    assert!(refused.contains("is with the team-lead"), "{refused}");
    let refused = kitchen
        .act(LEAD, id, Reply::TakeBack)
        .expect_err("not the lead's");
    assert!(refused.contains("only its asker"), "{refused}");
    assert_eq!(kitchen.open(), [id]);

    kitchen
        .act(DEVELOPER, id, Reply::TakeBack)
        .expect("its own question");
    assert_eq!(kitchen.open(), []);
    let told = kitchen.raised();
    let ended: Vec<_> = told.asked(kitchen.task.as_str()).collect();
    assert!(
        matches!(&ended[..], [one] if one.to == "team-lead" && !one.blocks && matches!(one.stands, Stands::Ended(_))),
        "{ended:?}"
    );
    assert_eq!(kitchen.queued(LEAD), []);
    let refused = kitchen.act(LEAD, id, answer("yes")).expect_err("it ended");
    assert!(refused.contains("has ended"), "{refused}");
}

/// Break: log a question whose choices settle nothing, or a manager's, or one of a row the plan has not.
#[test]
fn a_question_that_nobody_could_answer_is_refused_and_leaves_no_line() {
    let kitchen = Kitchen::new();
    let whole = kitchen.question();
    let row = format!("{}/Dessert", kitchen.task);
    let refusals = [
        (
            DEVELOPER,
            Asking {
                why: " ".to_owned(),
                ..whole.clone()
            },
            "--why",
        ),
        (
            DEVELOPER,
            Asking {
                what: "One?\nTwo?".to_owned(),
                ..whole.clone()
            },
            "one line",
        ),
        (
            DEVELOPER,
            Asking {
                because: None,
                ..whole.clone()
            },
            "--because",
        ),
        (
            DEVELOPER,
            Asking {
                because: Some("It is late.\n- dry-team-lead advises: yes".to_owned()),
                ..whole.clone()
            },
            "one line each",
        ),
        (
            DEVELOPER,
            Asking {
                about: row.parse().expect("a row"),
                ..whole.clone()
            },
            "no row Dessert",
        ),
        (
            DEVELOPER,
            Asking {
                owner: Some(Box::default()),
                ..whole.clone()
            },
            "goes to a member",
        ),
        (
            DEVELOPER,
            Asking {
                choices: [
                    "yes (replaces P-0099): The menu goes live.",
                    "no: The menu waits.",
                ]
                .map(|choice| choice.parse().expect("a choice"))
                .to_vec(),
                ..whole.clone()
            },
            "can replace P-0099",
        ),
        (MANAGER, whole, "--step, --by, --undo"),
    ];
    for (who, question, said) in refusals {
        let refused = kitchen.ask(who, &question).expect_err(said);
        assert!(refused.contains(said), "{refused}");
    }
    assert_eq!(kitchen.open(), []);
    assert_eq!(kitchen.queued(LEAD), []);
}

/// Breaks: tell every open question, or the ended ones too.
#[test]
fn a_member_hears_which_of_its_own_questions_are_open() {
    let kitchen = Kitchen::new();
    let mine = |who| {
        let told = Desk::ask::<MineRoute, _>(kitchen.questioning.clone(), who, &())
            .expect("the open questions");
        told.into_iter()
            .map(|one| (one.id, one.what))
            .collect::<Vec<_>>()
    };
    let id = kitchen.asked();
    assert_eq!(mine(DEVELOPER), [(id, kitchen.question().what)]);
    assert_eq!(mine(LEAD), []);

    kitchen.act(LEAD, id, answer("no")).expect("an answer");
    assert_eq!(mine(DEVELOPER), []);
}

/// Break: never call a question late, and its asker's next moves hold none.
#[test]
fn a_question_waits_in_its_holders_next_moves_and_in_its_askers_once_it_is_late() {
    let kitchen = Kitchen::new();
    let id = kitchen.asked();
    let waits = |member| -> Vec<(QuestionId, bool, bool)> {
        let waiting = kitchen.questioning.waiting(member);
        waiting
            .iter()
            .map(|question| (question.id, question.mine, question.late))
            .collect()
    };
    assert_eq!(waits(LEAD), [(id, true, false)]);
    assert_eq!(waits(DEVELOPER), []);
    kitchen.desk.wind(SignedDuration::from_mins(31));
    assert_eq!(waits(LEAD), [(id, true, true)]);
    assert_eq!(waits(DEVELOPER), [(id, false, true)]);
    assert_eq!(waits(PEER), []);
}

/// The kinds a reader without questions knows.
#[derive(Debug, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum Older {
    Genesis,
    Sent,
    #[serde(other)]
    Unknown,
}

/// Break: write a question into a line of a kind an older reader knows; fold no pass at a start.
#[test]
fn a_reader_without_questions_reads_past_each_of_their_lines_and_a_start_finds_them_again()
 {
    let kitchen = Kitchen::new();
    let [answered, open] = [kitchen.asked(), kitchen.asked()];
    kitchen
        .act(LEAD, answered, answer("yes"))
        .expect("an answer");
    kitchen.act(LEAD, open, up("Wait a day.")).expect("a pass");

    let messages = kitchen.desk.messages();
    let log = fs::read_to_string(messages.join(CURRENT)).expect("the log");
    let kinds: Vec<Older> = log
        .lines()
        .map(|line| serde_json::from_str(line).expect("an older reader's line"))
        .collect();
    let unknown = kinds.iter().filter(|kind| **kind == Older::Unknown).count();
    assert_eq!(unknown, 4, "{log}");

    let again = tempfile::tempdir().expect("a folder");
    for file in fs::read_dir(&messages).expect("the log's folder") {
        let file = file.expect("a file");
        fs::copy(file.path(), again.path().join(file.file_name())).expect("a copy");
    }
    let started = Mailroom::open(again.path()).expect("a start");
    assert_eq!(
        started.questions().of(slice::from_ref(&kitchen.task)),
        kitchen.raised()
    );
    assert_eq!(kitchen.open(), [open]);
    assert_eq!(
        started.questions().get(open).map(|open| open.to.as_str()),
        Some("manager")
    );
}

/// Breaks: log the question without `blocks`; let whoever is no member of the task hold it.
#[test]
fn a_member_of_the_task_alone_asks_the_question_that_holds_it() {
    let kitchen = Kitchen::new();
    let question = Asking {
        blocks: true,
        ..kitchen.question()
    };
    let refused = kitchen
        .ask("local_stranger", &question)
        .expect_err("a stranger");
    assert!(refused.contains("only a member of"), "{refused}");
    kitchen.asked();
    let holding = || {
        kitchen.raised().holding(
            &kitchen
                .folder
                .store()
                .load(kitchen.task.as_str())
                .expect("the task"),
        )
    };
    assert_eq!(holding(), []);

    let id = kitchen.ask(DEVELOPER, &question).expect("a question").id;
    let ids: Vec<RaisedId> = holding().into_iter().map(|raised| raised.id).collect();
    assert_eq!(ids, [RaisedId::Question(id)]);
    kitchen.act(LEAD, id, answer("yes")).expect("an answer");
    assert_eq!(holding(), []);
}

/// The compiled tables close T-0008. Break: answer with the texts of a closed task's question to whoever asks, or leave
/// the question out; or name its rows to one who asks a question of the whole task.
#[test]
fn a_closed_tasks_question_tells_its_texts_to_the_tasks_members_alone() {
    let kitchen = Kitchen::new();
    let manager = session(MANAGER);
    let ids = (0..7).map(|_| kitchen.folder.create("Another menu", &manager).id);
    let ids: Vec<String> = ids.collect();
    let closed: TaskId = ids[6].parse().expect("a task's id");
    assert_eq!(closed.as_str(), "T-0008");
    let question = Asking {
        about: closed.as_str().parse().expect("a task"),
        owner: Some(Box::new(beside())),
        ..kitchen.question()
    };
    kitchen.ask(MANAGER, &question).expect("a question");
    let read = |who: &'static str| {
        let asked = vec![closed.clone()];
        let told = Desk::ask::<RaisedRoute, _>(kitchen.questioning.clone(), who, &asked)
            .expect("the questions");
        let [raised] = &told.asked(closed.as_str()).cloned().collect::<Vec<_>>()[..]
        else {
            panic!("one question: {told:?}");
        };
        let Stands::Open { what, beside, .. } = raised.stands.clone() else {
            panic!("it is open: {raised:?}");
        };
        (what, beside.is_empty())
    };
    assert_eq!(read(MANAGER), ("Does the menu go live?".to_owned(), false));
    assert_eq!(
        read(PEER),
        ("its text stays with the members of T-0008".to_owned(), true)
    );

    let room = &kitchen.desk.room;
    let id = room.read(|mailroom| mailroom.next_id());
    let line = format!(
        r#"{{"id":"{id}","at":"2026-12-17T10:00:00+00:00","sender":"{PEER}","name":"peer","to":["developer/work/{closed}/Menu"],"address":"developer/work/{closed}/Menu","text":"Which?","asks_back":true}}"#
    );
    let sent: Sent = serde_json::from_str(&line).expect("an ask");
    room.add(vec![Record::Sent(sent)]).expect("a send");
    let waits = [MANAGER, PEER].map(|who| {
        let none: Vec<TaskId> = Vec::new();
        let told = Desk::ask::<RaisedRoute, _>(kitchen.questioning.clone(), who, &none);
        told.expect("the questions").asks_wait().len()
    });
    assert_eq!(waits, [1, 0], "whoever is no member hears of no row either");

    kitchen.plan_of(&closed);
    let named = [MANAGER, PEER].map(|who| {
        let refused = kitchen.ask(who, &question).expect_err("a whole task");
        assert!(refused.contains("T-0008 is an epic"), "{who}: {refused}");
        refused.contains("Menu")
    });
    assert_eq!(named, [true, false]);
}

/// Break: let whoever was handed a manager's question do what only a manager may.
#[test]
fn a_member_handed_the_managers_question_puts_nothing_on_the_owners_list() {
    let kitchen = Kitchen::new();
    let staff = kitchen.folder.root().join("staff");
    fs::create_dir_all(&staff).expect("the staff's folder");
    let hire = hired(AT, ARCHITECT, "arch-1", "architect");
    fs::write(staff.join("events.jsonl"), hire + "\n").expect("the staff");
    let id = kitchen.asked();
    kitchen.act(LEAD, id, up("Wait.")).expect("it goes up");
    let item = kitchen.queued(MANAGER)[0];
    let resolving = Resolving {
        sending: kitchen.questioning.sending.clone(),
        ..kitchen.desk.resolving()
    };
    let hand = Resolve::Hand {
        item,
        to: "arch-1".parse().expect("a member"),
        text: "You know the printer.".to_owned(),
    };
    Desk::ask::<ResolveRoute, _>(resolving, MANAGER, &hand).expect("a hand");
    let put = kitchen.act(
        ARCHITECT,
        id,
        Reply::Up {
            advice: "The printer comes tomorrow.".to_owned(),
            details: Box::new(beside()),
            recommend: None,
            unlike: Vec::new(),
        },
    );
    assert!(
        put.is_err(),
        "no manager put it on the owner's list: {put:?}"
    );
}
