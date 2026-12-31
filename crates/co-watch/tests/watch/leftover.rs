//! The duty that has a merged request's open findings written down as a row: which requests it hands over, and a write
//! that fails.

use std::{
    slice,
    sync::{
        Arc,
        Mutex,
    },
};

use co_core::{
    Body,
    ChangeName,
    Decision,
    Fix,
    Leftover,
    PrSettled,
    PrState,
    Refusal,
    Severity,
    Tags,
    TaskId,
    Trigger,
    Verdict,
};
use co_fixtures::{
    pr,
    tasks::{
        linked,
        pull,
        session,
        subject,
        takes,
        verdict_of,
    },
};
use co_messages::{
    members::KeptStaff,
    messages::mailroom::Runners,
};
use co_watch::{
    duty::Passed,
    leftover::{
        LeftoverDuty,
        WritesLeftover,
    },
};

use crate::duties::Desk;

const TASK: &str = "T-0001";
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
    fn write(&self, task: &TaskId, change: &ChangeName) -> Result<Vec<String>, Refusal> {
        self.changes
            .lock()
            .unwrap()
            .push(format!("{task} {change}"));
        match self.refuses {
            true => Err(Refusal::new("the plan is locked")),
            false => Ok(Vec::new()),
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
            sends: self.duties.sends.clone(),
            writer,
            tried: Vec::new(),
        }
    }
}

/// Breaks: hand over a request that is open yet; or pass over one whose merge left a medium finding.
#[test]
fn each_merged_request_with_a_finding_left_is_handed_over() {
    let desk = desk();
    let asked = Asked::default();
    desk.at(NOW);
    desk.duties.turn(&mut desk.hands_over(asked.clone()));
    let handed =
        [SMALL, LARGE].map(|url| format!("{TASK} {}", ChangeName::from(pull(url))));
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
    let handed = [SMALL, LARGE]
        .map(|url| format!("findings {TASK} {}", ChangeName::from(pull(url))));
    let keys: Vec<String> = duty.tried.iter().map(|one| one.key.to_string()).collect();
    assert_eq!(keys, handed);
    let error = duty.tried[0].failed.as_deref();
    assert_eq!(error, Some("the plan is locked"));
}

/// Breaks: say nothing to who has the row that took a finding, or lose it with a turn that failed or a write of another request
/// that did; say it twice; or say it of the finding that a row was made for, or of a row that nobody has.
#[test]
fn who_has_a_row_hears_of_the_findings_that_came_to_it() {
    let desk = desk();
    desk.hire("local_developer", "dry-developer", "developer");
    let work = format!("developer/work/{TASK}/Left31");
    desk.works(&[(&work, "local_developer")], &[(&work, "local_developer")]);
    let writes = |body: Body| {
        let by = session("local_developer");
        desk.tasks.append(TASK, &by, body, None).unwrap();
    };
    let holds = |row: &str, url: &str| {
        let held = Leftover {
            url: ChangeName::from(pull(url)).into(),
            row: row.to_owned(),
            findings: Vec::new(),
        };
        writes(held.into());
    };
    for (row, url) in [("Left31", SMALL), ("Left32", LARGE)] {
        holds(row, url);
    }
    writes(takes("Left31"));
    let mut duty = desk.hands_over(Asked {
        refuses: true,
        ..Asked::default()
    });
    desk.at(NOW);
    let told = |passed: Passed| match passed {
        Passed::Told(ids) => ids,
        _ => panic!("the turn did not run"),
    };
    assert!(told(desk.duties.turn(&mut duty)).is_empty());

    for row in ["Left31", "Left32"] {
        holds(row, OPEN);
    }
    assert_eq!(desk.failing_after(0).turn(&mut duty), Passed::Failed);
    let ids = told(desk.duties.turn(&mut duty));
    let [id] = ids[..] else {
        panic!("{} messages", ids.len())
    };
    let sent = desk.room.logged(id);
    assert_eq!(sent.to, slice::from_ref(&work));
    for part in [OPEN, "your row Left31", "`co take T-0001 Left31`"] {
        assert!(sent.text.contains(part), "{part}: {}", sent.text);
    }
    assert!(told(desk.duties.turn(&mut duty)).is_empty());
}
