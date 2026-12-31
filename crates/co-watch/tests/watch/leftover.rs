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
    ChangeName,
    Decision,
    Fix,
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
        verdict_of,
    },
};
use co_messages::{
    members::KeptStaff,
    messages::mailroom::Runners,
};
use co_store::task::TookFindings;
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
    /// The rows that took them.
    rows: Vec<TookFindings>,
}

impl WritesLeftover for Asked {
    fn write(
        &self,
        task: &TaskId,
        change: &ChangeName,
    ) -> Result<Vec<TookFindings>, Refusal> {
        self.changes
            .lock()
            .unwrap()
            .push(format!("{task} {change}"));
        match self.refuses {
            true => Err(Refusal::new("the plan is locked")),
            false => Ok(self.rows.clone()),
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

/// Breaks: say nothing to who has the row that took a finding; or say it of a new row, or of one that nobody has.
#[test]
fn who_has_a_row_hears_of_the_findings_that_came_to_it() {
    let desk = desk();
    let work = format!("developer/work/{TASK}/Left9");
    desk.hire("local_peer", "dry-peer", "developer");
    desk.works(&[(&work, "local_peer")], &[(&work, "local_peer")]);
    let row = |row: &str, taker: Option<&str>| TookFindings {
        row: row.to_owned(),
        taker: taker.map(str::to_owned),
    };
    let asked = Asked {
        rows: vec![row("Left9", Some("dry-peer")), row("Left31", None)],
        ..Asked::default()
    };
    desk.at(NOW);
    let Passed::Told(ids) = desk.duties.turn(&mut desk.hands_over(asked)) else {
        panic!("the turn did not run")
    };
    // One for each of the two requests that merged.
    assert_eq!(ids.len(), 2);
    for (id, url) in ids.into_iter().zip([SMALL, LARGE]) {
        let sent = desk.room.logged(id);
        assert_eq!(sent.to, slice::from_ref(&work));
        for part in [url, "your row Left9", "`co take T-0001 Left9`"] {
            assert!(sent.text.contains(part), "{part}: {}", sent.text);
        }
    }
}
