//! The rounds of review: when the author of a change hears of the `changes` asked there, and of which.

use std::{
    fs,
    path::Path,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Body,
    ChangeName,
    Decision,
    Group,
    Home,
    PrRow,
    PrSettled,
    PrState,
    PushRef,
    Refusal,
    Sha,
    StaffLimits,
    Summed,
    TaskId,
    Verdict,
    VerdictAct,
};
use co_fixtures::{
    AnySystem,
    github::FakeGitHub,
    movers::none_carried,
    settings::settings,
    staff,
    store::{
        Clones,
        git,
    },
    tasks::{
        HEAD,
        URL,
        commit_id,
        pull,
        session,
        verdict_of,
    },
};
use co_messages::{
    members::KeptStaff,
    messages::{
        mailroom::Runners,
        record::Wake,
        room::Part,
    },
};
use co_store::{
    action::Action,
    roster::Change,
    task::{
        HandedOver,
        Handover,
        Task,
    },
};
use co_watch::{
    duty::{
        Duty as _,
        Passed,
    },
    rounds::{
        HandsOver,
        Looked,
        RoundTells,
        RoundsTold,
    },
};

use crate::duties::{
    Desk,
    Wakes as _,
};

/// The staffed task (co-fixtures' `TaskFolder::staffed`), whose every event is of 10:00.
const TASK: &str = "T-0001";
const AUTHOR: &str = "local_developer";
/// The last second in which a reviewer may take back its `changes` unheard, the moment after, the last second before their
/// round is over, and that moment.
const FRESH: &str = "2026-12-17T10:01:59Z";
const SOON: &str = "2026-12-17T10:02:00Z";
const LAST: &str = "2026-12-17T10:14:59Z";
const OVER: &str = "2026-12-17T10:15:00Z";
/// The request's next commit.
const NEXT: &str = "cccccccccccccccccccccccccccccccccccccccc";

const DEVELOPER: (&str, &str) = ("developer", "developer");
const PEER: (&str, &str) = ("peer", "developer");
const LEAD: (&str, &str) = ("team-lead", "team-lead");
const AUDITOR: (&str, &str) = ("security-auditor", "security-auditor");
const ARCHITECT: (&str, &str) = ("architect", "architect");

/// Gives each request that was sent back on as a test says; with its author until then.
#[derive(Default)]
pub(crate) struct Hands {
    handed: Option<HandedOver>,
    /// What whoever goes on begins with, as each ask said it.
    begins: Arc<Mutex<Vec<Handover>>>,
}

impl HandsOver for Hands {
    fn hand_over(
        &self,
        _: &TaskId,
        _: &ChangeName,
        begins: &Handover,
    ) -> Result<HandedOver, Refusal> {
        self.begins.lock().expect("the asks").push(begins.clone());
        Ok(self.handed.unwrap_or(HandedOver::Stays))
    }
}

/// The staffed task, whose developer wrote PR 9 that its three other positions read, and the duty over it.
struct Reviews {
    desk: Desk,
    duty: RoundTells<Hands>,
}

impl Reviews {
    fn new() -> Reviews {
        let desk = Desk::planned(&[]);
        desk.at(SOON);
        let duty = Reviews::started(&desk);
        Reviews { desk, duty }
    }

    /// The duty as a daemon starts it.
    fn started(desk: &Desk) -> RoundTells<Hands> {
        let mut github = FakeGitHub::new();
        github.add(URL, HEAD, &[]);
        RoundTells {
            hands: Hands::default(),
            staff: Arc::new(KeptStaff::of(Arc::clone(desk.store.reading()))),
            room: Arc::clone(&desk.room),
            carry: desk.carry(&Arc::new(github)),
            settings: settings(StaffLimits::default()),
            turns: none_carried(),
            work: desk.tasks.root().with_file_name("work"),
            home: Home::at("/nowhere"),
            runner: Arc::new(AnySystem),
            looked: Looked::default(),
        }
    }

    fn write(&self, by: &str, body: impl Into<Body>) {
        let by = session(&format!("local_{by}"));
        self.desk
            .tasks
            .append(TASK, &by, body.into(), None)
            .unwrap();
    }

    fn says_at(&self, sha: Sha, (by, role): (&str, &str), decision: Decision) {
        let required: Vec<Group> = ["security-auditor", "developer", "team-lead"]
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

    fn approve(&self, who: &[(&str, &str)]) {
        for one in who {
            self.says_at(commit_id(HEAD), *one, Decision::Approve);
        }
    }

    fn changes(&self, who: (&str, &str)) {
        self.says_at(commit_id(HEAD), who, Decision::Changes);
    }

    /// The author leaves the staff.
    fn fires(&self) {
        let name = "dry-developer";
        self.desk.hire(AUTHOR, name, "developer");
        let fired = Change::Fired {
            at: SOON.parse::<jiff::Timestamp>().unwrap().into(),
            name: name.to_owned(),
        };
        self.desk.roster(fired, "staff fire");
    }

    /// One turn at `now`: whom it told, and what.
    fn told(&mut self, now: &str) -> Vec<(String, String)> {
        self.desk.at(now);
        let Passed::Told(ids) = self.desk.duties.turn(&mut self.duty) else {
            panic!("the turn did not run")
        };
        ids.into_iter()
            .map(|id| self.desk.room.logged(id))
            .map(|sent| {
                assert_eq!((sent.notice, sent.wake), (true, Some(Wake::Now)));
                (sent.to.join(" "), sent.text)
            })
            .collect()
    }

    /// The message to `to` that `by` asked for changes at [`HEAD`], and what of it is `next`.
    fn asked(&self, to: &str, by: &str, next: &str) -> (String, String) {
        let thread = self.desk.tasks.root().join(TASK);
        let thread = thread.join(Task::thread_path(&pull(URL)));
        let text = format!(
            "{TASK}: {by} asked for changes on {URL} at {HEAD}. {next}\nFindings: {}",
            thread.display()
        );
        (to.to_owned(), text)
    }

    /// The same, once every seat answered.
    fn whole(&self, to: &str, by: &str) -> (String, String) {
        let next = "Every seat has answered it, so fold them into one push.";
        self.asked(to, by, next)
    }
}

/// Breaks: tell each `changes` as it comes; name one of them alone; or tell them again at the approves that follow.
#[test]
fn the_changes_of_a_round_come_in_one_message_once_every_seat_answered() {
    let mut reviews = Reviews::new();
    reviews.approve(&[DEVELOPER, ARCHITECT]);
    for seat in [AUDITOR, PEER] {
        reviews.changes(seat);
        assert_eq!(reviews.told(SOON), []);
    }
    reviews.changes(LEAD);
    let by = "security-auditor (dry-security-auditor), developer (dry-peer), team-lead (dry-team-lead)";
    assert_eq!(reviews.told(SOON), [reviews.whole(AUTHOR, by)]);
    reviews.approve(&[ARCHITECT, AUDITOR]);
    assert_eq!(reviews.told(OVER), []);
}

/// Breaks: have an author who is on the next piece fold the changes too; tell them at each later `changes`; or hand on a
/// request that its author pushed to since.
#[test]
fn an_author_on_the_next_piece_hears_that_somebody_else_goes_on() {
    let sent_back = |handed: HandedOver, pushed: bool| {
        let mut reviews = Reviews::new();
        reviews.duty.hands.handed = Some(handed);
        reviews.approve(&[DEVELOPER, ARCHITECT, AUDITOR]);
        reviews.changes(PEER);
        assert_eq!(reviews.told(SOON), []);
        match pushed {
            true => reviews.says_at(commit_id(NEXT), DEVELOPER, Decision::Approve),
            false => reviews.changes(LEAD),
        }
        let told = reviews.told(SOON);
        let begins = reviews.duty.hands.begins.lock().expect("the asks").clone();
        (told, begins)
    };
    let (told, begins) = sent_back(HandedOver::Now, false);
    let [(to, text)] = &told[..] else {
        panic!("{told:?}")
    };
    assert_eq!(to, AUTHOR);
    assert!(text.contains("whoever is free goes on with it"), "{text}");
    let [begins] = &begins[..] else {
        panic!("{begins:?}")
    };
    assert!(begins.left.contains("answer the changes"), "{begins:?}");
    assert_eq!(
        (begins.done.as_str(), &begins.branch),
        ("", &None),
        "no clone holds it"
    );

    let (told, begins) = sent_back(HandedOver::Now, true);
    assert!(told[0].1.contains("before the round ended"), "{told:?}");
    assert_eq!(begins, []);
}

/// The author has two clones, and a peer one, that hold the commit which was sent back. Breaks: name none of them; the one whose
/// work went on, or the peer's; take a clone of another repository; or leave out what nobody committed there. Once the work
/// went on in the only one left, that one is named.
#[test]
fn whoever_goes_on_reads_where_the_author_s_work_stands() {
    let clones = Clones::open();
    let own = clones.dir().join("work/dry-developer");
    for folder in [&own, &clones.dir().join("work/dry-peer")] {
        fs::create_dir_all(folder).unwrap();
    }
    let repo = pull(URL).repo;
    let clone = |name: &str, repo: &str| {
        let clone = clones.clone(&format!("work/{name}"));
        git(&clone, &["checkout", "-q", "-b", "page"]);
        git(&clone, &["push", "-q", "origin", "page"]);
        let url = format!("https://github.com/{repo}.git");
        git(&clone, &["remote", "set-url", "origin", &url]);
        clone
    };
    let page = clone("dry-developer/page", repo.as_str());
    let next = clone("dry-developer/next", repo.as_str());
    clone("dry-developer/other", "acme/other");
    clone("dry-peer/page", repo.as_str());
    fs::write(page.join("draft.md"), "not yet").unwrap();
    git(&next, &["commit", "-q", "--allow-empty", "-m", "more"]);
    let head: Sha = git(&page, &["rev-parse", "HEAD"]).trim().parse().unwrap();
    let short = |clone: &Path| {
        git(clone, &["rev-parse", "--short", "HEAD"])
            .trim()
            .to_owned()
    };

    let begins = || {
        let mut reviews = Reviews::new();
        reviews.duty.hands.handed = Some(HandedOver::Now);
        reviews.duty.work = clones.dir().join("work");
        reviews.duty.home = Home::at(clones.dir());
        for (who, decision) in [
            (DEVELOPER, Decision::Approve),
            (ARCHITECT, Decision::Approve),
            (AUDITOR, Decision::Approve),
            (LEAD, Decision::Approve),
            (PEER, Decision::Changes),
        ] {
            reviews.says_at(head.clone(), who, decision);
        }
        assert_eq!(reviews.told(SOON).len(), 1);
        let begins = reviews.duty.hands.begins.lock().expect("the asks").clone();
        (begins[0].done.clone(), begins[0].branch.clone())
    };
    let place = |clone: &Path, more: &str| {
        format!(
            "branch `page` at {}{more}, in {}",
            short(clone),
            clone.display()
        )
    };
    let pushed = PushRef {
        repo,
        branch: "page".to_owned(),
    };
    let changed = ", with 1 changed and not committed";
    assert_eq!(begins(), (place(&page, changed), Some(pushed)));

    fs::remove_dir_all(&page).unwrap();
    let unpushed = ", which origin does not have";
    assert_eq!(begins(), (place(&next, unpushed), None));
}

/// Breaks: say nothing where a daemon ended between the let-go and its message; or say it again at each later `changes`.
#[test]
fn an_author_hears_once_of_a_request_that_was_let_go_before() {
    let mut reviews = Reviews::new();
    reviews.duty.hands.handed = Some(HandedOver::Before);
    reviews.approve(&[DEVELOPER, ARCHITECT, AUDITOR, LEAD]);
    reviews.changes(PEER);
    let told = reviews.told(SOON);
    let [(to, text)] = &told[..] else {
        panic!("{told:?}")
    };
    assert_eq!(to, AUTHOR);
    assert!(text.contains("whoever is free goes on with it"), "{text}");
    reviews.changes(AUDITOR);
    assert_eq!(reviews.told(SOON), []);
}

/// Break: name no summary, and the author whose conversation holds the row no more looks for how far it was.
#[test]
fn the_changes_name_the_summary_of_the_row() {
    let mut reviews = Reviews::new();
    let row = PrRow {
        url: pull(URL).into(),
        row: "A".to_owned(),
        beside: vec!["B".to_owned()],
    };
    reviews.write("developer", row);
    let summed = Summed {
        row: "A".to_owned(),
        text: "The lock is built.".to_owned(),
    };
    reviews.write("developer", summed);
    reviews.approve(&[DEVELOPER, AUDITOR, PEER]);
    reviews.changes(LEAD);
    let (to, asked) = reviews.whole(AUTHOR, "team-lead (dry-team-lead)");
    let told = format!("{asked}\nHow far row A was: `co summary {TASK} A`");
    assert_eq!(reviews.told(SOON), [(to, told)]);
}

/// Breaks: tell the last `changes` of a round at once, and the author mends what its reviewer takes back; tell them though they
/// were taken back; or look again only once something else happens.
#[test]
fn a_reviewer_may_take_its_changes_back_before_the_author_hears() {
    for taken_back in [true, false] {
        let mut reviews = Reviews::new();
        reviews.approve(&[DEVELOPER, ARCHITECT, AUDITOR, LEAD]);
        reviews.changes(PEER);
        assert_eq!(reviews.told(FRESH), []);
        let soon = SOON.parse().unwrap();
        assert_eq!(reviews.duty.next(FRESH.parse().unwrap()), Some(soon));
        let told = match taken_back {
            true => {
                reviews.approve(&[PEER]);
                vec![]
            }
            false => vec![reviews.whole(AUTHOR, "developer (dry-peer)")],
        };
        assert_eq!(reviews.told(SOON), told);
    }
}

/// Break: end a round on `changes` alone, and those given first reach nobody once the last seat approves.
#[test]
fn the_approve_of_the_last_seat_ends_the_round() {
    let mut reviews = Reviews::new();
    reviews.approve(&[DEVELOPER, AUDITOR]);
    reviews.changes(LEAD);
    assert_eq!(reviews.told(SOON), []);
    reviews.approve(&[PEER]);
    let by = "team-lead (dry-team-lead)";
    assert_eq!(reviews.told(SOON), [reviews.whole(AUTHOR, by)]);
}

/// Breaks: wait for a seat that never comes, or leave out which one; hold the `changes` that come late for a round of
/// their own; or send a message at a late approve.
#[test]
fn a_round_ends_a_quarter_of_an_hour_after_its_first_changes() {
    let mut reviews = Reviews::new();
    reviews.approve(&[DEVELOPER]);
    reviews.changes(AUDITOR);
    assert_eq!(reviews.told(LAST), []);
    let over = OVER.parse().unwrap();
    assert_eq!(reviews.duty.next(LAST.parse().unwrap()), Some(over));
    let late = |open: &str| {
        format!(
            "Still without a verdict: {open}. Begin with these; what those seats ask comes in its own message."
        )
    };
    let by = "security-auditor (dry-security-auditor)";
    let first = reviews.asked(AUTHOR, by, &late("developer, team-lead"));
    assert_eq!(reviews.told(OVER), [first]);
    assert_eq!(reviews.told(OVER), []);
    reviews.changes(PEER);
    let second = reviews.asked(AUTHOR, "developer (dry-peer)", &late("team-lead"));
    assert_eq!(reviews.told(OVER), [second]);
    reviews.approve(&[LEAD]);
    assert_eq!(reviews.told(OVER), []);
}

/// Break: drop a round with the commit it was at, and the author hears of its `changes` from nobody.
#[test]
fn a_push_ends_the_round_of_the_commit_before() {
    let mut reviews = Reviews::new();
    reviews.approve(&[DEVELOPER]);
    reviews.changes(AUDITOR);
    assert_eq!(reviews.told(SOON), []);
    reviews.says_at(commit_id(NEXT), DEVELOPER, Decision::Approve);
    let next = "`ccccccc` came before the round ended: your self-review there answers what is still open.";
    let by = "security-auditor (dry-security-auditor)";
    let asked = reviews.asked(AUTHOR, by, next);
    assert_eq!(reviews.told(SOON), [asked]);
    assert_eq!(reviews.told(OVER), []);
}

/// Breaks: keep in memory alone what was told, or since when a round goes on; or take for told what a pass said whose
/// messages did not go out.
#[test]
fn a_restart_in_a_round_tells_it_once() {
    let mut reviews = Reviews::new();
    reviews.approve(&[DEVELOPER]);
    reviews.changes(AUDITOR);
    assert_eq!(reviews.told(SOON), []);
    for _ in 0..2 {
        let mut unsaved = RoundsTold::default();
        let tells = reviews.duty.pass(&mut unsaved, OVER.parse().unwrap());
        assert_eq!(tells.unwrap().len(), 1);
    }
    for told in [1, 0] {
        reviews.duty = Reviews::started(&reviews.desk);
        assert_eq!(reviews.told(OVER).len(), told);
    }
}

/// Break: tell at the first pass of all the `changes` that stand, those among them whose authors heard long before.
#[test]
fn the_first_pass_passes_over_changes_of_the_days_before() {
    let mut reviews = Reviews::new();
    reviews.approve(&[DEVELOPER, PEER, LEAD]);
    reviews.changes(AUDITOR);
    assert_eq!(reviews.told("2026-12-18T10:00:01Z"), []);
    let clock = reviews.desk.tasks.clock();
    clock.set("2026-12-18T10:01:00Z".parse().unwrap());
    reviews.changes(ARCHITECT);
    let by = "architect (dry-architect)";
    let told = reviews.told("2026-12-18T10:03:00Z");
    assert_eq!(told, [reviews.whole(AUTHOR, by)]);
}

/// Breaks: tell the author of `changes` that the lead approved over; or keep back those that came after that approve.
#[test]
fn the_leads_approve_ends_the_changes_before_it_alone() {
    let mut reviews = Reviews::new();
    reviews.approve(&[DEVELOPER]);
    reviews.changes(AUDITOR);
    reviews.approve(&[LEAD]);
    assert_eq!(reviews.told(OVER), []);
    reviews.changes(PEER);
    let by = "developer (dry-peer)";
    assert_eq!(reviews.told(OVER), [reviews.whole(AUTHOR, by)]);
}

/// Break: take the approve of a lead who was called to its seat for its word on `changes` that it had not heard of, and their
/// author hears of them from nobody.
#[test]
fn the_author_hears_changes_that_the_lead_had_not_heard_of() {
    let mut reviews = Reviews::new();
    reviews.approve(&[DEVELOPER, PEER]);
    reviews.changes(AUDITOR);
    let (by, role) = LEAD;
    let approve = Verdict {
        name: format!("dry-{by}"),
        taken: Some("2026-12-17T10:00:00+00:00".parse().unwrap()),
        ..verdict_of(role, Decision::Approve)
    };
    reviews.write(by, approve);
    let by = "security-auditor (dry-security-auditor)";
    assert_eq!(reviews.told(OVER), [reviews.whole(AUTHOR, by)]);
}

/// Break: go by who gave the `changes` in place of the act that speaks in it, and nobody hears what an author's own review
/// found.
#[test]
fn an_author_hears_the_changes_of_its_review_apart() {
    let mut reviews = Reviews::new();
    reviews.approve(&[DEVELOPER, AUDITOR, LEAD]);
    let (by, role) = DEVELOPER;
    let apart = Verdict {
        name: format!("dry-{by}"),
        act: Some(VerdictAct::Review),
        ..verdict_of(role, Decision::Changes)
    };
    reviews.write(by, apart);
    let by = "developer (dry-developer)";
    assert_eq!(reviews.told(SOON), [reviews.whole(AUTHOR, by)]);
}

/// Breaks: tell the author its own `changes`; or read no end of the request, and ask for a push to one that is closed.
#[test]
fn the_authors_own_changes_and_a_settled_request_tell_nobody() {
    let mut reviews = Reviews::new();
    reviews.changes(DEVELOPER);
    reviews.approve(&[PEER, AUDITOR, LEAD]);
    assert_eq!(reviews.told(OVER), []);
    reviews.changes(AUDITOR);
    let settled = PrSettled {
        url: pull(URL).into(),
        state: PrState::Merged,
    };
    reviews.write("manager", settled);
    assert_eq!(reviews.told(OVER), []);
}

/// Breaks: send to an author that left the staff; or tell the lead in its place of its own `changes`.
#[test]
fn the_lead_hears_the_changes_for_an_author_that_left() {
    let mut reviews = Reviews::new();
    reviews.fires();
    reviews.approve(&[PEER, AUDITOR]);
    reviews.changes(LEAD);
    assert_eq!(reviews.told(OVER), []);
    reviews.approve(&[LEAD]);
    reviews.changes(ARCHITECT);
    let by = "architect (dry-architect)";
    assert_eq!(reviews.told(OVER), [reviews.whole("local_team-lead", by)]);
}

/// Break: leave the word at the row, and whoever goes on with it is told to stay away.
#[test]
fn that_somebody_else_goes_on_is_told_to_the_author_and_not_at_the_row() {
    let mut reviews = Reviews::new();
    let row = PrRow {
        url: pull(URL).into(),
        row: "A".to_owned(),
        beside: Vec::new(),
    };
    reviews.write("developer", row);
    reviews.duty.hands.handed = Some(HandedOver::Now);
    let work: Action = "developer/work/T-0001/A".parse().unwrap();
    let mut runners = Runners::default();
    runners.has(work.clone(), AUTHOR);
    runners.builds(pull(URL).into(), work);
    reviews.desk.knows(runners);
    reviews.approve(&[DEVELOPER, ARCHITECT, AUDITOR, LEAD]);
    reviews.changes(PEER);
    let told = reviews.told(SOON);
    assert_eq!(told[0].0, AUTHOR, "{told:?}");
}

/// Break: tell nobody while the task's lead and manager rest, and the changes wait for a hand that never comes.
#[test]
fn a_manager_hears_the_changes_while_nobody_of_the_task_is_at_work() {
    let mut reviews = Reviews::new();
    reviews.fires();
    reviews.desk.hire("local_second", "second", "manager");
    for (session, role) in [
        ("local_team-lead", "team-lead"),
        ("local_manager", "manager"),
    ] {
        let name = format!("first-{role}");
        reviews.desk.hire(session, &name, role);
        let rest = staff::rest(&name, "2026-12-17T10:00:00+00:00");
        reviews.desk.roster(Change::Rest(rest), "staff rest");
    }
    reviews.approve(&[PEER, AUDITOR, LEAD]);
    reviews.changes(ARCHITECT);
    let to: Vec<String> = reviews.told(OVER).into_iter().map(|(to, _)| to).collect();
    assert_eq!(to, ["local_manager local_second"]);
}

/// A changed rule and a new list of files change which seats a round waits for, and no task tells of either. Break: wake at a
/// change of a task alone.
#[test]
fn a_look_at_the_open_requests_wakes_the_rounds() {
    let Reviews { desk, duty } = Reviews::new();
    assert!(duty.is_woken_by(|| desk.room.moved(Part::Looks)));
}
