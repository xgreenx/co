//! What a duty's turn asks of GitHub and of the system, over 10 and over 300 tasks that hold a request each.
//!
//! [`Line::of`] gives what each may ask for.

use std::collections::BTreeSet;
use std::fs;
use std::sync::Arc;

use co_core::{
    Body, Build, Config, Decision, PrRow, PrSettled, PrState, StaffLimits, Subject, TakeSaid, Taken, Verdict,
};
use co_fixtures::cost::{Cost, FEW, Line, MANY};
use co_fixtures::github::{ALL_METHODS, FakeGitHub, app, ci_at};
use co_fixtures::pr;
use co_fixtures::tasks::{HEAD, REPO, URL, commit_id, linked, pull, session, step, verdict_of};
use co_github::{Activity, GitHub as _, Head, Known, MergeState, MergeStatus, RollupState};
use co_messages::members::KeptStaff;
use co_store::task::{KeptFiles, NoCarry, Step, Tasks as _};
use co_watch::approved::Approved;
use co_watch::authorless::Authorless;
use co_watch::duty::{Duty, Passed};
use co_watch::event::GitHubEvent;
use co_watch::hook::Kind;
use co_watch::lastmerge::LastMerge;
use co_watch::leadlast::{LeadLast, Looked};
use co_watch::leadless::Leadless;
use co_watch::leftrows::LeftRows;
use co_watch::reminders::DueReminders;
use co_watch::standings::{MovedRepos, Outside, Told};

use crate::duties::Desk;

const NOW: &str = "2026-12-17T10:05:00Z";
const MEMBER: &str = "local_peer";
/// The first request of a [`Company`].
const FIRST: &str = pr!(100);
/// The look at the open requests, which the listener's events begin.
const OPEN_REQUESTS: &str = "open-requests";

/// A company with a number of tasks, each with a row at work and a request.
struct Company {
    desk: Desk,
    github: Arc<FakeGitHub>,
}

/// What the made-up GitHub tells of a request.
trait Tells {
    /// The request at `url` stands as `state`: its head is `sha`, its checks passed and nothing was written on it.
    fn tell(&mut self, url: &str, sha: &str, state: PrState);
}

impl Tells for FakeGitHub {
    fn tell(&mut self, url: &str, sha: &str, state: PrState) {
        let quiet = Activity {
            pushed: None,
            notes: Vec::new(),
            opener: app(),
        };
        let sha = commit_id(sha);
        self.add(url, sha.as_str(), &["src/lib.rs"]);
        let head_at = sha.clone();
        let head = Head {
            sha,
            additions: 1,
            deletions: 1,
            files: 1,
            state,
            draft: false,
            fork: false,
            author: app(),
            member: false,
            base: "main".to_owned(),
            deleted_base: None,
            asked: Vec::new(),
        };
        self.head_states.insert(url.to_owned(), head);
        let merge = MergeState {
            status: MergeStatus::Clean,
            decision: None,
            rebaseable: true,
            state,
            stacked_on: None,
            into_default: true,
            by_itself: false,
            methods: ALL_METHODS,
        };
        self.merge_state.insert(url.to_owned(), merge);
        let checks = ci_at(head_at.as_str(), Some(RollupState::Success), "page", "main");
        self.ci.insert(url.to_owned(), checks);
        self.activities.insert(url.to_owned(), quiet);
    }
}

impl Company {
    /// One with `size` tasks, whose requests stand as `state`.
    fn of(size: usize, state: PrState) -> Company {
        let desk = Desk::planned(&[]);
        desk.at(NOW);
        desk.hire(MEMBER, "dry-peer", "developer");
        let mut github = FakeGitHub::new();
        let (manager, member) = (session("local_manager"), session(MEMBER));
        github.tell(URL, HEAD, state);
        for number in 0..size {
            let url = format!("https://github.com/{REPO}/pull/{}", 100 + number);
            github.tell(&url, &format!("{:x}", 0xa000 + number), state);
            let task = desk.tasks.create("A page", &manager).id;
            let plan = "| task | owner | state |\n|---|---|---|\n| Menu: the page | dry-peer (took) | open |\n";
            fs::write(desk.tasks.root().join(&task).join("plan.md"), plan).unwrap();
            let taken = Taken {
                role: "developer".to_owned(),
                member: MEMBER.to_owned(),
                name: "dry-peer".to_owned(),
                row: "Menu".to_owned(),
                repos: vec![REPO.to_owned()],
                said: TakeSaid::default(),
            };
            let row = PrRow {
                url: pull(&url),
                row: "Menu".to_owned(),
                beside: Vec::new(),
            };
            let mut bodies: Vec<Body> = vec![step(Step::Execution, ""), taken.into(), linked(&url), row.into()];
            if state != PrState::Open {
                bodies.push(PrSettled { url: pull(&url), state }.into());
            }
            for body in bodies {
                desk.tasks.append(&task, &member, body, None).unwrap();
            }
        }
        let github = Arc::new(github);
        Company { desk, github }
    }

    /// Each request has the approves it requires, at its head.
    fn approves(&self) {
        let tasks = self.desk.tasks.store().reading().tasks().unwrap();
        for task in tasks.iter() {
            for (pr, _) in &task.prs {
                let Some(open) = self.github.head_states.get(&pr.to_string()) else {
                    continue;
                };
                for (by, role) in [("local_second", "developer"), ("local_team-lead", "team-lead")] {
                    let verdict = Verdict {
                        subject: Subject::PullRequest(pr.clone()),
                        sha: Some(open.sha.clone()),
                        required: vec![vec!["developer".to_owned()], vec!["team-lead".to_owned()]].into(),
                        ..verdict_of(role, Decision::Approve)
                    };
                    self.desk
                        .tasks
                        .append(&task.id, &session(by), verdict.into(), None)
                        .unwrap();
                }
            }
        }
    }

    fn staff(&self) -> Arc<KeptStaff> {
        Arc::new(KeptStaff::of(Arc::clone(self.desk.store.reading())))
    }

    fn approved(&self) -> Approved<FakeGitHub> {
        Approved {
            staff: self.staff(),
            room: Arc::clone(&self.desk.room),
            config: Config::load(&Build::compiled()).unwrap(),
            github: Arc::clone(&self.github),
            known: Known::new(self.desk.tasks.root().join("known")),
        }
    }

    fn last_merge(&self) -> LastMerge<FakeGitHub> {
        LastMerge::new(
            self.staff(),
            Arc::clone(self.desk.store.reading()),
            self.desk.duties.sends.clone(),
            Arc::clone(&self.github),
            None,
        )
    }

    /// A look at the open requests after `last`, with what `moved` since, and what it asked for.
    fn look(&self, last: &Told, moved: &MovedRepos) -> (Told, Cost) {
        let config = Config::load(&Build::compiled()).unwrap();
        let outside = Outside {
            store: self.desk.store.reading(),
            merge: &config.approvals.merge,
            github: &*self.github,
            files: &KeptFiles::default(),
            checks: &|prs| self.github.checks(prs),
            named: BTreeSet::new(),
            now: NOW.parse().unwrap(),
        };
        Cost::of(&self.github, || {
            Told::read(&outside, &mut NoCarry, last, moved).unwrap()
        })
    }

    fn lead_last(&self) -> LeadLast<FakeGitHub> {
        LeadLast {
            staff: self.staff(),
            sends: self.desk.duties.sends.clone(),
            carry: self.desk.carry(&self.github),
            github: Arc::clone(&self.github),
            routing: self.desk.tasks.routing().clone(),
            looked: Looked::default(),
        }
    }

    fn authorless(&self) -> Authorless<FakeGitHub> {
        Authorless {
            staff: self.staff(),
            sends: self.desk.duties.sends.clone(),
            limits: StaffLimits::default(),
            github: Arc::clone(&self.github),
            known: Known::new(self.desk.tasks.root().join("known")),
        }
    }

    fn left_rows(&self) -> LeftRows {
        LeftRows {
            staff: self.staff(),
            store: Arc::clone(self.desk.store.reading()),
            tried: Vec::new(),
        }
    }

    fn reminders(&self) -> DueReminders {
        DueReminders {
            store: Arc::clone(self.desk.store.reading()),
        }
    }

    /// What each of two turns of `duty` in a row asks for.
    fn turns<D: Duty>(&self, mut duty: D) -> [Cost; 2] {
        [(), ()].map(|()| {
            let (passed, cost) = Cost::of(&self.github, || self.desk.duties.turn(&mut duty));
            assert!(matches!(passed, Passed::Told(_)), "{}: {passed:?}", D::NAME);
            cost
        })
    }
}

/// Break: ask for each request's head by a call of its own.
#[test]
fn the_approved_duty_asks_for_all_requests_at_once() {
    let [few, many] = [FEW, MANY].map(|size| {
        let company = Company::of(size, PrState::Open);
        company.approves();
        company.turns(company.approved())
    });
    Line::of(Approved::<FakeGitHub>::NAME).holds(&few, &many);
}

/// Break: ask GitHub again for a merge that was told.
#[test]
fn the_last_merge_duty_asks_for_all_merges_at_once() {
    let [few, many] = [FEW, MANY].map(|size| {
        let company = Company::of(size, PrState::Merged);
        company.turns(company.last_merge())
    });
    Line::of(LastMerge::<FakeGitHub>::NAME).holds(&few, &many);
}

/// A look at every open request, then one after the end of a check at the head of one.
///
/// Break: have a check's event ask again how each request of the repository merges.
#[test]
fn an_event_asks_only_about_the_request_at_its_commit() {
    let [few, many] = [FEW, MANY].map(|size| {
        let company = Company::of(size, PrState::Open);
        let first = company.look(&Told::default(), &MovedRepos::default());
        let mut moved = MovedRepos::default();
        moved.hear(&GitHubEvent {
            delivery: None,
            kind: Kind::CheckRun,
            repo: pull(FIRST).repo,
            number: None,
            head: Some(company.github.head_states[FIRST].sha.clone()),
            outside: None,
            going: false,
            change: None,
            branch: None,
            workflow: None,
            base: None,
        });
        let again = company.look(&first.0, &moved);
        [first.1, again.1]
    });
    Line::of(OPEN_REQUESTS).holds(&few, &many);
}

#[test]
fn the_lead_last_duty_asks_for_all_requests_at_once() {
    let [few, many] = [FEW, MANY].map(|size| {
        let company = Company::of(size, PrState::Open);
        company.approves();
        company.turns(company.lead_last())
    });
    Line::of(LeadLast::<FakeGitHub>::NAME).holds(&few, &many);
}

#[test]
fn the_authorless_duty_asks_for_all_requests_at_once() {
    let [few, many] = [FEW, MANY].map(|size| {
        let company = Company::of(size, PrState::Open);
        company.approves();
        company.desk.fire("dry-peer");
        company.turns(company.authorless())
    });
    Line::of(Authorless::<FakeGitHub>::NAME).holds(&few, &many);
}

#[test]
fn the_leadless_duty_reads_an_unchanged_store_once() {
    let [few, many] = [FEW, MANY].map(|size| {
        let company = Company::of(size, PrState::Open);
        company.turns(company.desk.leadless())
    });
    Line::of(Leadless::NAME).holds(&few, &many);
}

#[test]
fn the_left_rows_duty_reads_an_unchanged_store_once() {
    let [few, many] = [FEW, MANY].map(|size| {
        let company = Company::of(size, PrState::Open);
        company.turns(company.left_rows())
    });
    Line::of(LeftRows::NAME).holds(&few, &many);
}

#[test]
fn the_reminders_duty_reads_an_unchanged_store_once() {
    let [few, many] = [FEW, MANY].map(|size| {
        let company = Company::of(size, PrState::Open);
        company.turns(company.reminders())
    });
    Line::of(DueReminders::NAME).holds(&few, &many);
}
