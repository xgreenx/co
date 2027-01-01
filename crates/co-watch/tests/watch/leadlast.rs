//! The requests that lack their lead's verdict alone: who is asked, when, once for each turn, and what takes the ask
//! back.

use std::{
    sync::Arc,
    time::Duration,
};

use co_core::{
    Body,
    Build,
    Config,
    Decision,
    Fix,
    Group,
    PrSettled,
    PrState,
    PullRequestRef,
    Sha,
    StaffLimits,
    Tags,
    Trigger,
    Verdict,
};
use co_fixtures::{
    github::{
        APP_LOGIN,
        Batch,
        FakeGitHub,
    },
    movers::none_carried,
    pr,
    settings::{
        configured,
        settings,
    },
    tasks::{
        HEAD,
        URL,
        assigned,
        blocker,
        commit_id,
        linked,
        pull,
        resolved,
        session,
        verdict_of,
    },
};
use co_github::{
    Head,
    Login,
    Size,
};
use co_messages::{
    members::KeptStaff,
    messages::{
        record::{
            PrHold,
            Record,
            Wake,
        },
        room::Part,
    },
    msg::acted::AskedAct,
};
use co_store::settings::Settings;
use co_watch::{
    duty::{
        Duty as _,
        Passed,
    },
    leadlast::{
        LeadLast,
        Looked,
    },
};

use crate::duties::{
    Desk,
    Wakes as _,
};

/// The staffed task (co-fixtures' `TaskFolder::staffed`).
const TASK: &str = "T-0001";
const LEAD: &str = "local_team-lead";
const NOW: &str = "2026-12-17T10:05:00Z";
/// A minute before the changes, written at 10:00, have stood long enough for the lead's call, and that moment.
const STILL_FRESH: &str = "2026-12-17T10:29:00Z";
const STOOD: &str = "2026-12-17T10:30:00Z";
const MANAGER: &str = "local_manager";
/// Another request of the task.
const OTHER: &str = pr!(10);
/// The request's next commit.
const NEXT: &str = "cccccccccccccccccccccccccccccccccccccccc";

/// A desk with the staffed task, whose developer wrote PR 9, and the duty over it.
struct Asks {
    desk: Desk,
    duty: LeadLast<FakeGitHub>,
}

impl Asks {
    /// GitHub answers as `github` does from now on, and nothing it told before stands.
    fn reads(&mut self, github: Arc<FakeGitHub>) {
        self.duty.carry = self.desk.carry(&github);
        self.duty.github = github;
    }

    /// PR 9 open at [`HEAD`], a draft, with no verdict.
    fn new() -> Asks {
        let desk = Desk::planned(&[]);
        desk.at(NOW);
        let github = Arc::new(at(HEAD, PrState::Open));
        let duty = LeadLast {
            staff: Arc::new(KeptStaff::of(Arc::clone(desk.store.reading()))),
            sends: desk.duties.sends.clone(),
            carry: desk.carry(&github),
            github,
            settings: settings(StaffLimits::default()),
            turns: none_carried(),
            looked: Looked::default(),
        };
        Asks { desk, duty }
    }

    /// PR 9 with its author's and the peer's approve: it lacks the lead's alone.
    fn waiting() -> Asks {
        let asks = Asks::new();
        asks.verdict("developer", "developer", Decision::Approve);
        asks.verdict("peer", "developer", Decision::Approve);
        asks
    }

    /// PR 10, linked by `author`, lacks the lead's verdict alone too; GitHub tells it as it does PR 9.
    fn another(&mut self, author: &str) {
        self.another_at(author, OTHER);
        self.reads(Arc::new(both()));
    }

    /// The request at `url`, linked by `author`, lacks the lead's verdict alone too.
    fn another_at(&mut self, author: &str, url: &str) {
        self.write(author, linked(url));
        for by in [author, "peer"] {
            let required: Vec<Group> = ["developer", "team-lead"]
                .map(|role| vec![role.to_owned()])
                .into();
            let verdict = Verdict {
                required: required.into(),
                subject: url.parse::<PullRequestRef>().unwrap().into(),
                name: format!("dry-{by}"),
                ..verdict_of("developer", Decision::Approve)
            };
            self.write(by, verdict);
        }
    }

    /// PR 9 moves to [`NEXT`], with its author's and the peer's approve there.
    fn moves_on(&mut self) {
        self.github(NEXT, PrState::Open);
        for by in ["developer", "peer"] {
            self.verdict_at(by, "developer", Decision::Approve, commit_id(NEXT));
        }
    }

    /// PR 9 with the lead's approve, and an architect's `changes` after it.
    fn contested() -> Asks {
        let asks = Asks::waiting();
        asks.verdict("team-lead", "team-lead", Decision::Approve);
        asks.changes(
            "architect",
            "architect",
            "The count leaves out the last one.\nThe page shows it.",
        );
        asks
    }

    /// `by`'s `changes` on PR 9 in `role`, for `text`.
    fn changes(&self, by: &str, role: &str, text: &str) {
        let verdict = Verdict {
            name: format!("dry-{by}"),
            findings: vec![Tags {
                place: "src/count.rs:12".into(),
                severity: None,
                mend: None,
                goes_out: None,
                trigger: Trigger::Realistic,
                fix: Fix::Small,
                rule: "RC-01".into(),
                text: text.into(),
            }],
            ..verdict_of(role, Decision::Changes)
        };
        self.write(by, verdict);
    }

    /// Whom this turn asked about which request.
    fn asked(&mut self) -> Vec<(String, String)> {
        let told = self.told().into_iter();
        told.map(|(to, text)| (to, text.split(' ').next().unwrap().to_owned()))
            .collect()
    }

    fn write(&self, by: &str, body: impl Into<Body>) {
        let by = session(&format!("local_{by}"));
        self.desk
            .tasks
            .append(TASK, &by, body.into(), None)
            .unwrap();
    }

    /// `by`'s verdict on PR 9 at [`HEAD`], which requires a developer and the team lead.
    fn verdict(&self, by: &str, role: &str, decision: Decision) {
        self.verdict_at(by, role, decision, commit_id(HEAD));
    }

    fn verdict_at(&self, by: &str, role: &str, decision: Decision, sha: Sha) {
        let required: Vec<Group> = ["developer", "team-lead"]
            .map(|role| vec![role.to_owned()])
            .into();
        let verdict = Verdict {
            required: required.into(),
            sha: Some(sha),
            name: format!("dry-{by}"),
            ..verdict_of(role, decision)
        };
        self.write(by, verdict);
    }

    /// GitHub tells PR 9 at `sha` in `state` from now on.
    fn github(&mut self, sha: &str, state: PrState) {
        self.reads(Arc::new(at(sha, state)));
    }

    /// One turn: whom it asked, and what.
    fn told(&mut self) -> Vec<(String, String)> {
        let Passed::Told(ids) = self.desk.duties.turn(&mut self.duty) else {
            panic!("the turn did not run")
        };
        ids.into_iter()
            .map(|id| self.desk.room.logged(id))
            .map(|sent| {
                assert_eq!((sent.notice, sent.wake), (false, Some(Wake::Now)));
                assert!(
                    matches!(sent.acts[..], [AskedAct::Verdict(_)]),
                    "it says what ends it: {:?}",
                    sent.acts
                );
                (sent.to.join(" "), sent.text)
            })
            .collect()
    }

    /// How many asks about PR 9 `member` has open and how many messages unread.
    fn open(&self, member: &str) -> (usize, usize) {
        self.desk.room.read(|mailroom| {
            let inbox = mailroom.inbox(member);
            (inbox.queue().count(), inbox.unread().count())
        })
    }
}

/// GitHub with PR 9, a draft at `sha`, in `state`.
fn at(sha: &str, state: PrState) -> FakeGitHub {
    let mut github = FakeGitHub::new();
    github.add(URL, sha, &[]);
    let head = Head {
        sha: commit_id(sha),
        title: "Keys that turn".to_owned(),
        ready_since: "2026-12-17T08:00:00+00:00".parse().unwrap(),
        size: Size {
            files: 3,
            added: 10,
            removed: 2,
        },
        state,
        draft: true,
        fork: false,
        author: Login::from(APP_LOGIN),
        member: false,
        base: "main".into(),
        branch: "feature".to_owned(),
        deleted_base: None,
        asked: Vec::new(),
    };
    github.head_states.insert(URL.into(), head);
    github
}

/// GitHub with PR 9 and PR 10, both open at [`HEAD`].
fn both() -> FakeGitHub {
    let mut github = at(HEAD, PrState::Open);
    github.add(OTHER, HEAD, &[]);
    let head = github.head_states[URL].clone();
    github.head_states.insert(OTHER.into(), head);
    github
}

/// Breaks: ask at each pass; ask with nothing open to answer; or leave out who approved.
#[test]
fn a_request_that_lacks_its_leads_verdict_alone_asks_that_lead_once() {
    let mut asks = Asks::new();
    asks.verdict("peer", "developer", Decision::Approve);
    assert_eq!(asks.told(), [], "its author has not said that it is ready");
    asks.verdict("developer", "developer", Decision::Approve);
    let text = format!(
        "{URL} waits for your verdict alone, at `aaaaaaa` since 2026-12-17 10:00Z.\nApproved by: dry-peer (developer).\n\
         Give it with `co verdict`: that ends this ask. It ends by itself once the request waits for somebody else."
    );
    assert_eq!(asks.told(), [(LEAD.to_owned(), text)]);
    assert_eq!(asks.open(LEAD), (1, 1));
    assert_eq!(asks.told(), []);
}

/// Breaks: ask while any other seat is silent too; or while a reviewer's `changes` waits for the author.
#[test]
fn a_request_that_lacks_another_verdict_too_asks_nobody() {
    let mut asks = Asks::new();
    asks.verdict("developer", "developer", Decision::Approve);
    assert_eq!(asks.told(), []);
    asks.verdict("peer", "developer", Decision::Changes);
    assert_eq!(asks.told(), []);
}

/// Breaks: take no ask back; or leave it among what the lead has not read.
#[test]
fn an_ask_is_taken_back_once_the_request_waits_for_somebody_else() {
    let settled = |state| PrSettled {
        url: pull(URL).into(),
        state,
    };
    let passes: [&dyn Fn(&Asks); 4] = [
        &|asks| asks.verdict("team-lead", "team-lead", Decision::Approve),
        &|asks| asks.verdict("team-lead", "team-lead", Decision::Changes),
        &|asks| {
            asks.verdict_at("developer", "developer", Decision::Approve, commit_id(NEXT))
        },
        &|asks| asks.write("manager", settled(PrState::Closed)),
    ];
    for (n, pass) in passes.into_iter().enumerate() {
        let mut asks = Asks::waiting();
        assert_eq!(asks.told().len(), 1, "{n}");
        pass(&asks);
        assert_eq!(asks.told(), [], "{n}");
        assert_eq!(asks.open(LEAD), (0, 0), "{n}");
    }
}

/// Break: keep the record of an ask that was taken back, and the lead hears of the next turn from nobody.
#[test]
fn the_lead_is_asked_again_at_the_next_commit() {
    let mut asks = Asks::waiting();
    assert_eq!(asks.told().len(), 1);
    asks.github(NEXT, PrState::Open);
    asks.verdict_at("developer", "developer", Decision::Approve, commit_id(NEXT));
    assert_eq!(asks.told(), []);
    asks.verdict_at("peer", "developer", Decision::Approve, commit_id(NEXT));
    let told = asks.told();
    assert!(
        told.len() == 1 && told[0].1.contains("at `ccccccc`"),
        "{told:?}"
    );
    assert_eq!(asks.open(LEAD).0, 1);
}

/// Break: count the ask about the commit before as one that the lead has open, and this turn asks nobody.
#[test]
fn a_commit_approved_between_two_passes_is_asked_about_at_once() {
    let mut asks = Asks::waiting();
    assert_eq!(asks.told().len(), 1);
    asks.moves_on();
    let told = asks.told();
    assert!(
        told.len() == 1 && told[0].1.contains("at `ccccccc`"),
        "{told:?}"
    );
    assert_eq!(
        asks.open(LEAD),
        (1, 1),
        "the ask about the commit before is taken back"
    );
}

/// Break: once the older ask is taken back, look no more whether somebody else's stands, and the lead gets a second.
#[test]
fn an_authors_ask_beside_the_older_one_is_enough_at_the_next_commit() {
    let mut asks = Asks::waiting();
    assert_eq!(asks.told().len(), 1);
    let text = format!("{URL} has a new commit for you to read.");
    let acts = [AskedAct::Verdict(pull(URL).into())];
    let sends = &asks.desk.duties.sends;
    sends.ask(LEAD, &text, &acts, Wake::Now).unwrap();
    asks.moves_on();
    assert_eq!(asks.told(), []);
    assert_eq!(asks.open(LEAD), (1, 1), "the author's ask stands alone");
}

/// Break: compare the commit alone, and the ask stays with a member that leads the task no more.
#[test]
fn the_ask_moves_to_whoever_leads_the_task_now() {
    let mut asks = Asks::waiting();
    assert_eq!(asks.asked(), [(LEAD.to_owned(), URL.to_owned())]);
    asks.write("manager", assigned("developer", LEAD, "dry-team-lead"));
    assert_eq!(asks.asked(), [(MANAGER.to_owned(), URL.to_owned())]);
    assert_eq!(asks.open(LEAD), (0, 0));
}

/// Breaks: name the lead's missing verdict where a call on another's `changes` is what the request waits for; ask while
/// the author may still answer them; or leave out what was found.
#[test]
fn changes_that_stand_after_the_leads_approve_ask_for_the_leads_call() {
    let mut asks = Asks::contested();
    asks.desk.at(STILL_FRESH);
    assert_eq!(asks.told(), [], "its author answers them first");
    asks.desk.at(STOOD);
    let told = asks.told();
    let [(to, text)] = told.as_slice() else {
        panic!("one ask: {told:?}")
    };
    assert_eq!(to, LEAD);
    for says in [
        "waits for your call alone",
        "Changes asked by: dry-architect (architect).",
        "- `src/count.rs:12`: The count leaves out the last one.\nChanges came after your approve, from architect.",
    ] {
        assert!(text.contains(says), "{says}: {text}");
    }
    assert_eq!(asks.told(), [], "once");
}

/// Break: name what anybody in the position found, and the lead reads again what its approve decided.
#[test]
fn the_ask_leaves_out_what_the_lead_decided_already() {
    let mut asks = Asks::waiting();
    asks.changes("security-auditor", "architect", "The name is too long.");
    asks.verdict("team-lead", "team-lead", Decision::Approve);
    asks.changes(
        "architect",
        "architect",
        "The count leaves out the last one.",
    );
    asks.desk.at(STOOD);
    let told = asks.told();
    let [(_, text)] = told.as_slice() else {
        panic!("one ask: {told:?}")
    };
    assert!(
        text.contains("The count leaves out the last one."),
        "{text}"
    );
    assert!(!text.contains("The name is too long."), "{text}");
}

/// Break: count from the first of them, and the lead is asked while the author may still answer the last.
#[test]
fn the_time_runs_from_the_last_changes() {
    let mut asks = Asks::contested();
    asks.desk
        .tasks
        .clock()
        .set("2026-12-17T10:10:00Z".parse().unwrap());
    asks.changes(
        "security-auditor",
        "security-auditor",
        "The name is not checked.",
    );
    asks.desk.at(STOOD);
    assert_eq!(asks.told(), []);
    asks.desk.at("2026-12-17T10:40:00Z");
    assert_eq!(asks.told().len(), 1);
}

/// Breaks: look again after an hour alone, and changes in a quiet store reach the lead half an hour late; or sleep no
/// time once their moment is past, and passes that fail follow each other without a rest.
#[test]
fn the_next_pass_comes_when_the_changes_have_stood() {
    let mut asks = Asks::contested();
    asks.told();
    let after = |asks: &Asks, now: &str| asks.duty.every(now.parse().unwrap());
    assert_eq!(after(&asks, NOW), Duration::from_secs(25 * 60));
    assert_eq!(
        after(&asks, STOOD),
        Duration::from_secs(60),
        "no pass since"
    );
    asks.desk.at(STOOD);
    asks.told();
    assert_eq!(after(&asks, STOOD), Duration::from_secs(60 * 60));
}

/// Break: go by the time alone, and the lead is asked about a commit that the author has mended.
#[test]
fn changes_that_a_newer_commit_answered_ask_nobody() {
    let mut asks = Asks::contested();
    asks.github(NEXT, PrState::Open);
    asks.desk.at(STOOD);
    assert_eq!(asks.told(), []);
}

/// Breaks: ask without GitHub's word that the commit is the newest one of an open request; or go by a silent GitHub.
#[test]
fn a_commit_that_is_not_the_newest_of_an_open_request_asks_nobody() {
    for (sha, state) in [(NEXT, PrState::Open), (HEAD, PrState::Closed)] {
        let mut asks = Asks::waiting();
        asks.github(sha, state);
        assert_eq!(asks.told(), [], "{sha} {state:?}");
        assert_eq!(asks.open(LEAD), (0, 0));
    }
    let mut asks = Asks::waiting();
    let mut silent = at(HEAD, PrState::Open);
    silent.head_states.clear();
    asks.reads(Arc::new(silent));
    assert_eq!(asks.told(), []);
    asks.github(HEAD, PrState::Open);
    assert_eq!(asks.told().len(), 1, "the next pass asks GitHub again");
}

/// Breaks: ask about a request that a hold for a finding or an open block stops; or ask nobody under a hold that stops the
/// merge alone.
#[test]
fn a_request_that_is_held_for_a_finding_asks_nobody() {
    let hold = |finder: Option<&str>| PrHold {
        pr: URL.parse().unwrap(),
        by: "local_architect".into(),
        at: "2026-12-17T10:00:00+00:00".parse().unwrap(),
        reason: "The index is missing.".into(),
        finder: finder.map(str::to_owned),
    };
    for (finder, told) in [(Some("local_architect"), 0), (None, 1)] {
        let mut asks = Asks::waiting();
        let held = Record::PrHeld(hold(finder));
        asks.desk.room.add(vec![held]).unwrap();
        assert_eq!(asks.told().len(), told, "{finder:?}");
    }

    let mut asks = Asks::waiting();
    asks.write(
        "team-lead",
        blocker("B-0001", &format!("{URL} waits for the index")),
    );
    assert_eq!(asks.told(), []);
}

/// Break: read with a carry of its own at each pass, and GitHub is asked for the base at every line of the task's log.
#[test]
fn a_line_of_the_task_alone_asks_github_for_no_base_again() {
    let mut asks = Asks::waiting();
    assert_eq!(asks.told().len(), 1);
    let read = asks.duty.github.pulls();
    asks.verdict("peer", "developer", Decision::Approve);
    asks.told();
    assert_eq!((read, asks.duty.github.pulls()), (1, 1));
}

/// Break: ask beside the author's own open ask about it.
#[test]
fn a_lead_whose_queue_has_an_ask_about_it_gets_no_second() {
    let mut asks = Asks::waiting();
    let text = format!("{URL} is ready for your read.");
    let sends = &asks.desk.duties.sends;
    let acts = [AskedAct::Verdict(pull(URL).into())];
    sends.ask(LEAD, &text, &acts, Wake::Now).unwrap();
    assert_eq!(asks.told(), []);
}

/// Break: take an ask back before GitHub has answered: the pass fails, its record says that the ask is out, and nobody
/// is asked again.
#[test]
fn a_pass_that_github_leaves_unanswered_takes_no_ask_back() {
    let mut asks = Asks::waiting();
    assert_eq!(asks.told().len(), 1);
    asks.write(
        "team-lead",
        blocker("B-0001", &format!("{URL} waits for the index")),
    );
    asks.another("developer");
    let mut silent = both();
    silent.failing.insert(Batch::Heads);
    asks.reads(Arc::new(silent));
    assert!(matches!(
        asks.desk.duties.turn(&mut asks.duty),
        Passed::Failed
    ));
    asks.write("manager", resolved("B-0001"));
    asks.reads(Arc::new(both()));
    assert_eq!(asks.asked(), [(LEAD.to_owned(), OTHER.to_owned())]);
    assert_eq!(
        asks.open(LEAD).0,
        2,
        "the ask about the first one still stands"
    );
}

/// Break: take back each ask of the watcher's in place of the one with that text.
#[test]
fn a_verdict_on_one_request_leaves_the_ask_about_another() {
    let mut asks = Asks::waiting();
    asks.another("developer");
    assert_eq!(asks.told().len(), 2);
    asks.verdict("team-lead", "team-lead", Decision::Approve);
    assert_eq!(asks.told(), []);
    assert_eq!(asks.open(LEAD).0, 1);
}

/// Break: ask the lead about its own request.
#[test]
fn the_manager_is_asked_about_a_request_that_the_lead_wrote() {
    let mut asks = Asks::new();
    asks.another("team-lead");
    assert_eq!(asks.asked(), [(MANAGER.to_owned(), OTHER.to_owned())]);
}

/// Break: take back an ask whose request's turn GitHub can't tell.
#[test]
fn an_ask_stays_while_github_cannot_tell_whose_turn_it_is() {
    let mut asks = Asks::waiting();
    assert_eq!(asks.told().len(), 1);
    let mut silent = at(HEAD, PrState::Open);
    silent.failing.insert(Batch::Tips);
    asks.reads(Arc::new(silent));
    asks.write("developer", linked(OTHER));
    assert_eq!(asks.told(), []);
    assert_eq!(asks.open(LEAD).0, 1);
}

/// The settings of a company whose reviewers are called from `since` on.
fn called(since: jiff::Timestamp) -> Settings {
    let mut config = Config::load(&Build::compiled()).unwrap();
    config.routing.reviewers_called = Some(since.into());
    configured(config, StaffLimits::default())
}

/// Breaks: ask the lead beside the call that asks for the same verdict; leave an older ask for it out beside
/// that call; or leave the changes to decide to nobody.
#[test]
fn a_request_whose_reviewers_are_called_asks_its_lead_for_the_decision_alone() {
    let linked: jiff::Timestamp = "2026-12-17T10:00:00Z".parse().unwrap();
    let mut asks = Asks::waiting();
    assert_eq!(asks.told().len(), 1);
    asks.duty.settings = called(linked);
    assert_eq!(asks.told(), []);
    assert_eq!(asks.open(LEAD).0, 0, "the lead's call asks for it");

    let mut asks = Asks::contested();
    asks.duty.settings = called(linked);
    asks.desk.at(STOOD);
    assert_eq!(asks.told().len(), 1);
}

/// Breaks: ask no lead while one account's limit is used up; or take back the ask about a request that was not read.
#[test]
fn a_paused_account_keeps_its_own_ask_and_holds_up_no_other() {
    let mut asks = Asks::waiting();
    assert_eq!(asks.asked(), [(LEAD.to_owned(), URL.to_owned())]);
    let elsewhere = "https://github.com/elsewhere/shop/pull/10";
    asks.another_at("developer", elsewhere);
    asks.moves_on();
    let telling = |paused: Option<&str>| {
        let mut github = at(NEXT, PrState::Open);
        github.add(elsewhere, HEAD, &[]);
        let head = Head {
            sha: commit_id(HEAD),
            ..github.head_states[URL].clone()
        };
        github.head_states.insert(elsewhere.into(), head);
        github.paused.extend(paused.map(str::to_owned));
        Arc::new(github)
    };
    asks.reads(telling(Some("ada")));
    // Whose turn each request is was read before the limit was used up.
    asks.duty.carry = asks.desk.carry(&telling(None));
    assert_eq!(asks.asked(), [(LEAD.to_owned(), elsewhere.to_owned())]);
    assert_eq!(
        asks.open(LEAD).0,
        2,
        "the ask of the request not read stands"
    );
    asks.github(NEXT, PrState::Open);
    assert_eq!(asks.asked(), [(LEAD.to_owned(), URL.to_owned())]);
}

/// A changed rule and a new list of files may leave a request to its lead alone, and no task tells of either. Break: wake at a
/// change of a task alone.
#[test]
fn a_look_at_the_open_requests_wakes_the_asks_of_the_leads() {
    let Asks { desk, duty } = Asks::new();
    assert!(duty.is_woken_by(|| desk.room.moved(Part::Looks)));
}
