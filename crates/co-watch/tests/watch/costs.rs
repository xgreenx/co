//! What a duty's turn asks of GitHub and of the system, over 10 and over 300 tasks that hold a request each.
//!
//! A [`Line`] says how much a turn may ask for each task, and why. What it does not name stays the same at both sizes,
//! and a second turn over an unchanged store asks GitHub nothing that the line does not name.

use std::collections::BTreeMap;
use std::fs;
use std::sync::Arc;

use co_core::{Body, Build, Config, Decision, PrRow, PrSettled, PrState, Subject, TakeSaid, Taken, Used, Verdict};
use co_fixtures::github::{ALL_METHODS, Called, FakeGitHub, app};
use co_fixtures::tasks::{REPO, commit_id, linked, pull, session, step, verdict_of};
use co_github::{Head, Known, MergeState, MergeStatus};
use co_messages::members::KeptStaff;
use co_store::task::{Step, Tasks as _};
use co_watch::approved::Approved;
use co_watch::duty::{Duty, Passed};
use co_watch::lastmerge::LastMerge;

use crate::duties::Desk;

const FEW: usize = 10;
const MANY: usize = 300;
const NOW: &str = "2026-12-17T10:05:00Z";
const MEMBER: &str = "local_peer";

/// What one turn asked for.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Cost {
    /// The calls of GitHub, by what they read.
    calls: BTreeMap<&'static str, Called>,
    used: Used,
}

/// A company with a number of tasks, each with a row at work and a request.
struct Company {
    desk: Desk,
    github: Arc<FakeGitHub>,
}

impl Company {
    /// One with `size` tasks, whose requests stand as `state`.
    fn of(size: usize, state: PrState) -> Company {
        let desk = Desk::planned(&[]);
        desk.at(NOW);
        desk.hire(MEMBER, "dry-peer", "developer");
        let mut github = FakeGitHub::new();
        let (manager, member) = (session("local_manager"), session(MEMBER));
        for number in 0..size {
            let url = format!("https://github.com/{REPO}/pull/{}", 100 + number);
            let sha = commit_id(&format!("{:x}", 0xa000 + number));
            github.add(&url, sha.as_str(), &["src/lib.rs"]);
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
            github.head_states.insert(url.clone(), head);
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
            github.merge_state.insert(url.clone(), merge);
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

    /// What each of two turns of `duty` in a row asks for.
    fn turns<D: Duty>(&self, mut duty: D) -> [Cost; 2] {
        self.github.take_calls();
        [(), ()].map(|()| {
            let before = Used::so_far();
            let passed = self.desk.duties.turn(&mut duty);
            assert!(matches!(passed, Passed::Told(_)), "{}: {passed:?}", D::NAME);
            Cost {
                calls: self.github.take_calls(),
                used: Used::so_far() - before,
            }
        })
    }
}

/// What a count is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum What {
    /// Calls of GitHub.
    Calls,
    /// Pull requests asked about in them.
    Asked,
    /// Programs started.
    Programs,
    /// Files of the store read.
    Files,
    /// Files of the store looked at for a change.
    Looks,
}

impl Cost {
    fn of(&self, what: What) -> usize {
        let used = match what {
            What::Calls => return self.calls.values().map(|called| called.calls).sum(),
            What::Asked => return self.calls.values().map(|called| called.items).sum(),
            What::Programs => self.used.programs,
            What::Files => self.used.files,
            What::Looks => self.used.looks,
        };
        used.try_into().expect("a small count")
    }
}

/// A count that grows by `each` for each task, and why it may. A breach is one too, with the mend it waits for: its
/// number falls with the mend.
struct Grows {
    what: What,
    each: usize,
    why: &'static str,
}

/// What two turns of a duty in a row may ask for.
struct Line {
    duty: &'static str,
    first: &'static [Grows],
    /// Of the second turn, before which nothing changed.
    again: &'static [Grows],
}

const LOG: Grows = Grows {
    what: What::Files,
    each: 1,
    why: "a start reads each task's log once",
};
const STAMP: Grows = Grows {
    what: What::Looks,
    each: 1,
    why: "a look at the store asks for the time of each task's log",
};

const LINES: &[Line] = &[
    Line {
        duty: Approved::<FakeGitHub>::NAME,
        first: &[
            LOG,
            STAMP,
            Grows {
                what: What::Calls,
                each: 2,
                why: "breach: the base and the commits of each approved request are asked for by calls of their own",
            },
            Grows {
                what: What::Asked,
                each: 3,
                why: "the head, the base and the commits of each approved request",
            },
        ],
        again: &[
            Grows {
                what: What::Calls,
                each: 1,
                why: "breach: the base of each approved request is asked for by a call of its own",
            },
            Grows {
                what: What::Asked,
                each: 2,
                why: "the head and the base of each approved request, which can move",
            },
        ],
    },
    Line {
        duty: LastMerge::<FakeGitHub>::NAME,
        first: &[
            STAMP,
            Grows {
                what: What::Files,
                each: 2,
                why: "a start reads each task's log and plan once",
            },
        ],
        again: &[Grows {
            what: What::Files,
            each: 1,
            why: "breach: each plan is read again though none changed",
        }],
    },
];

/// What is wrong with `few` and `many`, one turn's cost at the two sizes, by what `may` grow. `idle` says that nothing
/// changed before the turn, so what may not grow is not asked for at all.
fn faults(may: &[Grows], few: &Cost, many: &Cost, idle: bool) -> Vec<String> {
    let kinds = [What::Calls, What::Asked, What::Programs, What::Files, What::Looks];
    let mut faults = Vec::new();
    for what in kinds {
        let (few, many) = (few.of(what), many.of(what));
        let line = may.iter().find(|grows| grows.what == what);
        let each = line.map_or(0, |grows| grows.each);
        let grew = many.saturating_sub(few).div_ceil(MANY - FEW);
        if grew != each {
            let why = line.map_or("no reason", |grows| grows.why);
            faults.push(format!(
                "{what:?} grow by {grew} for each task, from {few} to {many}; the line says {each}: {why}"
            ));
        } else if idle && line.is_none() && many > 0 {
            faults.push(format!("{what:?}: {many} asked for though nothing changed"));
        }
    }
    faults
}

/// The turns of `duty` at the two sizes stand as its line says.
fn stands(duty: &str, few: [Cost; 2], many: [Cost; 2]) {
    let line = LINES
        .iter()
        .find(|line| line.duty == duty)
        .expect("a line for the duty");
    let mut wrong = faults(line.first, &few[0], &many[0], false);
    wrong.extend(
        faults(line.again, &few[1], &many[1], true)
            .into_iter()
            .map(|fault| format!("again: {fault}")),
    );
    assert!(wrong.is_empty(), "{duty}: {wrong:#?}\n{few:?}\n{many:?}");
}

/// Break: ask for each request's head by a call of its own.
#[test]
fn the_approved_duty_asks_for_all_requests_at_once() {
    let [few, many] = [FEW, MANY].map(|size| {
        let company = Company::of(size, PrState::Open);
        company.approves();
        company.turns(company.approved())
    });
    stands(Approved::<FakeGitHub>::NAME, few, many);
}

/// Break: ask GitHub again for a merge that was told.
#[test]
fn the_last_merge_duty_asks_for_all_merges_at_once() {
    let [few, many] = [FEW, MANY].map(|size| {
        let company = Company::of(size, PrState::Merged);
        company.turns(company.last_merge())
    });
    stands(LastMerge::<FakeGitHub>::NAME, few, many);
}
