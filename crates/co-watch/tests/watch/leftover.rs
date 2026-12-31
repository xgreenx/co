//! The duty that has the open findings of merged requests written down as rows: which requests and tasks it hands over, and a
//! write that fails.

use std::sync::{
    Arc,
    Mutex,
};

use co_core::{
    ChangeName,
    Decision,
    Fix,
    PrSettled,
    PrState,
    Refusal,
    Severity,
    StaffLimits,
    Tags,
    TaskId,
    Trigger,
    Verdict,
};
use co_fixtures::{
    pr,
    settings::settings,
    tasks::{
        linked,
        pull,
        session,
        subject,
        verdict_of,
    },
};
use co_messages::{
    members::KeptStaff,
    messages::mailroom::Runners,
};
use co_watch::leftover::{
    LeftoverDuty,
    WritesLeftover,
};

use crate::duties::Desk;

const TASK: &str = "T-0001";
const STANDING: &str = "T-0009";
const SMALL: &str = pr!(31);
const LARGE: &str = pr!(32);
const OPEN: &str = pr!(33);
const NOW: &str = "2026-12-18T00:00:00Z";

/// What the duty asked to have written, each refused where `refuses` says so.
#[derive(Clone, Default)]
struct Asked {
    changes: Arc<Mutex<Vec<String>>>,
    refuses: bool,
}

impl WritesLeftover for Asked {
    fn write(
        &self,
        task: &TaskId,
        change: &ChangeName,
    ) -> Result<Option<String>, Refusal> {
        self.asks(format!("{task} {change}")).map(|()| None)
    }

    fn due(&self) -> Result<Vec<TaskId>, Refusal> {
        Ok(vec![STANDING.parse().unwrap()])
    }

    fn write_later(&self, task: &TaskId) -> Result<Vec<String>, Refusal> {
        self.asks(format!("later {task}")).map(|()| Vec::new())
    }
}

impl Asked {
    fn asks(&self, what: String) -> Result<(), Refusal> {
        self.changes.lock().unwrap().push(what);
        match self.refuses {
            true => Err(Refusal::new("the plan is locked")),
            false => Ok(()),
        }
    }
}

/// The desk whose requests [`SMALL`] and [`LARGE`] merged with a finding of a low and of a medium severity open, and whose
/// request [`OPEN`] has one of a low severity.
fn desk() -> Desk {
    let desk = Desk::planned(&[]);
    for (url, severity, merged) in [
        (SMALL, Severity::Low, true),
        (LARGE, Severity::Medium, true),
        (OPEN, Severity::Low, false),
    ] {
        let found = Tags {
            place: "a.txt:3".into(),
            severity: Some(severity),
            mend: None,
            goes_out: None,
            trigger: Trigger::Realistic,
            fix: Fix::Small,
            rule: "none".into(),
            text: "drops the row.".into(),
        };
        let left = Verdict {
            subject: subject(url).into(),
            findings: vec![found],
            ..verdict_of("developer", Decision::Approve)
        };
        let mut bodies = vec![linked(url), left.into()];
        if merged {
            let settled = PrSettled {
                url: pull(url).into(),
                state: PrState::Merged,
            };
            bodies.push(settled.into());
        }
        for body in bodies {
            desk.tasks
                .append(TASK, &session("local_developer"), body, None)
                .unwrap();
        }
    }
    desk.knows(Runners::default());
    desk
}

impl Desk {
    /// The duty that has what is left over written by `writer`.
    fn hands_over(&self, writer: Asked) -> LeftoverDuty<Asked> {
        LeftoverDuty {
            staff: Arc::new(KeptStaff::of(Arc::clone(self.store.reading()))),
            settings: settings(StaffLimits::default()),
            sends: self.duties.sends.clone(),
            writer,
            tried: Vec::new(),
        }
    }
}

/// Breaks: hand over a request that is open yet, or one that left a finding for later alone; pass over one that a person merged
/// over a finding; or leave the tasks out whose rows are due.
#[test]
fn what_a_person_merged_over_is_handed_over_and_then_what_is_due() {
    let desk = desk();
    let asked = Asked::default();
    desk.at(NOW);
    desk.duties.turn(&mut desk.hands_over(asked.clone()));
    let handed = [
        format!("{TASK} {}", ChangeName::from(pull(LARGE))),
        format!("later {STANDING}"),
    ];
    assert_eq!(*asked.changes.lock().unwrap(), handed);
}

/// Break: drop the error of a write, and nobody hears that the findings stand nowhere.
#[test]
fn a_write_that_fails_is_kept_as_tried() {
    let desk = desk();
    let refusing = Asked {
        refuses: true,
        ..Asked::default()
    };
    let mut duty = desk.hands_over(refusing);
    desk.at(NOW);
    desk.duties.turn(&mut duty);
    let handed = [
        format!("findings {TASK} {}", ChangeName::from(pull(LARGE))),
        "findings due".to_owned(),
        format!("findings later {STANDING}"),
    ];
    let keys: Vec<String> = duty.tried.iter().map(|one| one.key.to_string()).collect();
    assert_eq!(keys, handed);
    let error = duty.tried[0].failed.as_deref();
    assert_eq!(error, Some("the plan is locked"));
}

/// Breaks: tell of the first refusal, which the next pass may mend; wait an hour with the word; tell the manager, who
/// does not write the plan; or tell it at each pass.
#[test]
fn a_task_whose_plan_refuses_twice_is_told_to_its_lead_once() {
    let desk = desk();
    let mut duty = desk.hands_over(Asked {
        refuses: true,
        ..Asked::default()
    });
    let heard = |member: &str| {
        desk.room.read(|mailroom| {
            let inbox = mailroom.inbox(member);
            let told = inbox.unread().filter(|sent| {
                sent.text.contains(LARGE) && sent.text.contains("the plan is locked")
            });
            told.count()
        })
    };
    for (now, times) in [
        (NOW, 0),
        ("2026-12-18T00:01:00Z", 1),
        ("2026-12-18T00:02:00Z", 1),
    ] {
        desk.at(now);
        desk.duties.turn(&mut duty);
        assert_eq!(heard("local_team-lead"), times, "{now}");
        assert_eq!(heard("local_manager"), 0, "{now}");
    }
}
