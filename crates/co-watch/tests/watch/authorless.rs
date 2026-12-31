//! The open requests whose author is off or has left: who hears of them, when, and how often.

use std::{
    sync::Arc,
    time::Duration,
};

use co_core::{
    Body,
    Decision,
    Limit,
    MemberName,
    Never,
    PrState,
    StaffLimits,
};
use co_fixtures::{
    github::{
        FakeGitHub,
        ci_at,
    },
    movers::none_carried,
    pr,
    settings::settings,
    tasks::{
        HEAD,
        URL,
        linked,
        session,
        verdict_of,
    },
};
use co_github::{
    Known,
    MergeMethods,
    MergeState,
    MergeStatus,
    RollupState,
};
use co_messages::members::KeptStaff;
use co_watch::{
    authorless::Authorless,
    duty::{
        Duty as _,
        Passed,
        RETRY,
    },
};

use crate::duties::Desk;

/// The staffed task (co-fixtures' `TaskFolder::staffed`).
const TASK: &str = "T-0001";
const LEAD: &str = "local_team-lead";
const MANAGER: &str = "local_manager";
const NOW: &str = "2026-12-17T10:05:00Z";
/// Another request of the task.
const OTHER: &str = pr!(10);

/// A desk with the staffed task, whose developer wrote PR 9, and the duty over it.
struct Orphans {
    desk: Desk,
    duty: Authorless<FakeGitHub>,
}

impl Orphans {
    /// PR 9, a draft, with its author at work.
    fn new() -> Orphans {
        let desk = Desk::planned(&[]);
        desk.at(NOW);
        let duty = Authorless {
            staff: Arc::new(KeptStaff::of(Arc::clone(desk.store.reading()))),
            sends: desk.duties.sends.clone(),
            settings: settings(StaffLimits::default()),
            github: Arc::new(FakeGitHub::default()),
            known: Known::new(desk.tasks.root().join("known")),
            turns: none_carried(),
            unread: false,
        };
        let mut orphans = Orphans { desk, duty };
        orphans.github(&[(URL, MergeStatus::Draft)], RollupState::Success);
        orphans
    }

    /// GitHub tells these requests, their checks ended as `checks`.
    fn github(&mut self, prs: &[(&str, MergeStatus)], checks: RollupState) {
        self.vetoed(prs, checks, &[]);
    }

    /// The same, and `vetoers` ask for changes on each.
    fn vetoed(
        &mut self,
        prs: &[(&str, MergeStatus)],
        checks: RollupState,
        vetoers: &[&str],
    ) {
        let mut github = FakeGitHub::default();
        for (pr, status) in prs {
            github.add(pr, HEAD, &[]);
            github
                .ci
                .insert((*pr).to_owned(), ci_at(HEAD, Some(checks), "work", "main"));
            let state = MergeState {
                status: *status,
                decision: None,
                rebaseable: true,
                state: PrState::Open,
                stacked_on: None,
                base: "main".to_owned(),
                default_branch: "main".to_owned(),
                by_itself: false,
                landed: None,
                vetoers: vetoers.iter().map(ToString::to_string).collect(),
                methods: MergeMethods {
                    rebase: true,
                    merge: true,
                    squash: true,
                },
            };
            github.merge_state.insert((*pr).to_owned(), state);
        }
        self.duty.github = Arc::new(github);
    }

    /// The member `name` is off from now on.
    fn off(&mut self, name: &str) {
        let mut limits = self.duty.settings.now().limits.clone();
        limits.limits.push(Limit {
            member: name.parse::<MemberName>().unwrap(),
            never: Never::Anything,
            reason: "rests".to_owned(),
        });
        self.duty.settings = settings(limits);
    }

    fn write(&self, by: &str, body: impl Into<Body>) {
        self.desk
            .tasks
            .append(TASK, &session(by), body.into(), None)
            .unwrap();
    }

    /// Whom this turn told what.
    fn told(&mut self) -> Vec<(String, String)> {
        let Passed::Told(ids) = self.desk.duties.turn(&mut self.duty) else {
            panic!("the turn did not run")
        };
        let sent = ids.into_iter().map(|id| self.desk.room.logged(id));
        sent.map(|sent| {
            assert!(!sent.notice, "its lead has to decide");
            (sent.to.join(" "), sent.text)
        })
        .collect()
    }
}

/// Breaks: tell of a request whose author works; tell at each pass; or say nothing for one that is off.
#[test]
fn a_draft_whose_author_is_off_is_told_to_its_lead_once() {
    let mut orphans = Orphans::new();
    orphans.write(
        "local_developer",
        verdict_of("developer", Decision::Approve),
    );
    assert_eq!(orphans.told(), [], "its author works");
    orphans.off("dry-developer");
    let text = format!(
        "**dry-developer is off, and nobody goes on with what it wrote:**\n- T-0001, {URL}: it is a draft.\nGive each to \
         another member, who goes on from its branch and links it again, or close it. This comes once."
    );
    assert_eq!(orphans.told(), [(LEAD.to_owned(), text)]);
    assert_eq!(orphans.told(), []);
}

/// Break: look at the members that are off alone, and a request of one that left waits for good.
#[test]
fn the_requests_of_one_that_left_come_in_one_message_with_what_each_asks() {
    let mut orphans = Orphans::new();
    orphans.write("local_developer", linked(OTHER));
    orphans.write("local_peer", verdict_of("developer", Decision::Changes));
    orphans.github(
        &[(URL, MergeStatus::Clean), (OTHER, MergeStatus::Dirty)],
        RollupState::Failure,
    );
    orphans.desk.fire("dry-developer");
    let told = orphans.told();
    assert_eq!(told.len(), 1, "{told:?}");
    let (to, text) = &told[0];
    assert_eq!(to, LEAD);
    assert!(
        text.starts_with("**dry-developer has left the staff"),
        "{text}"
    );
    assert!(text.contains(&format!("{URL}: ")), "{text}");
    assert!(
        text.contains(&format!(
            "{OTHER}: its self-review is missing, it conflicts with its base, a check failed."
        )),
        "{text}"
    );
}

/// Break: tell of each request whose author is off, whatever it waits for.
#[test]
fn a_request_that_asks_nothing_of_its_author_is_told_once_it_does() {
    let mut orphans = Orphans::new();
    orphans.write(
        "local_developer",
        verdict_of("developer", Decision::Approve),
    );
    orphans.off("dry-developer");
    orphans.github(&[(URL, MergeStatus::Clean)], RollupState::Success);
    assert_eq!(orphans.told(), [], "it waits for its reviewers");
    orphans.github(&[(URL, MergeStatus::Clean)], RollupState::Failure);
    assert!(orphans.told()[0].1.contains("a check failed"));
}

/// Break: go by GitHub's decision alone, which a repository without review rules has not.
#[test]
fn a_request_that_a_person_asks_to_change_asks_that_of_its_author() {
    let mut orphans = Orphans::new();
    let approve = verdict_of("developer", Decision::Approve);
    orphans.write("local_developer", approve);
    orphans.off("dry-developer");
    let pr = [(URL, MergeStatus::Clean)];
    orphans.vetoed(&pr, RollupState::Success, &["grace"]);
    assert!(
        orphans.told()[0]
            .1
            .contains("GitHub shows changes requested")
    );
}

/// Break: take the task's lead whether or not it is off, and `co` refuses the message.
#[test]
fn where_the_lead_is_off_too_the_manager_hears_it() {
    let mut orphans = Orphans::new();
    orphans.off("dry-developer");
    orphans.off("dry-team-lead");
    assert_eq!(orphans.told()[0].0, MANAGER);
}

/// Break: compare what was told by its link alone, and that member's leave is never told.
#[test]
fn a_request_that_another_member_took_over_is_told_anew_once_that_one_is_off() {
    let mut orphans = Orphans::new();
    orphans.off("dry-developer");
    assert_eq!(orphans.told().len(), 1);
    orphans.desk.hire("local_peer", "dry-peer", "developer");
    orphans.write("local_peer", linked(URL));
    orphans.off("dry-peer");
    assert!(orphans.told()[0].1.starts_with("**dry-peer is off"));
}

/// Breaks: tell of no request while one account's limit is used up; count the one that was not read as told; or ask about
/// it an hour later.
#[test]
fn a_paused_accounts_request_is_told_later_and_the_other_now() {
    let elsewhere = "https://github.com/elsewhere/shop/pull/3";
    let both = [(URL, MergeStatus::Draft), (elsewhere, MergeStatus::Draft)];
    let mut orphans = Orphans::new();
    orphans.write("local_developer", linked(elsewhere));
    orphans.github(&both, RollupState::Success);
    orphans.off("dry-developer");
    let github = Arc::get_mut(&mut orphans.duty.github).expect("no turn runs");
    github.paused.insert("elsewhere".to_owned());
    let named = |told: Vec<(String, String)>| {
        [URL, elsewhere].map(|pr| told.iter().any(|(_, text)| text.contains(pr)))
    };
    assert_eq!(named(orphans.told()), [true, false]);
    let now = NOW.parse().expect("a moment");
    assert_eq!(orphans.duty.every(now), RETRY);
    orphans.github(&both, RollupState::Success);
    assert_eq!(named(orphans.told()), [false, true]);
    assert_eq!(orphans.duty.every(now), Duration::from_secs(60 * 60));
}
