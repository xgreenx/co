//! The news of the tasks a member runs that the owner has not been told: a step, a row done, a version live; each named
//! once to the task's lead as its turn ends, at most once in three hours unless something went live.

use std::{
    collections::BTreeSet,
    slice,
};

use co_core::{
    Assigned,
    Body,
    Conclusion,
    Deployed,
    Every,
    Finished,
    ForWhom,
    KeptBack,
    StepTaken,
    TaskId,
    Told,
};
use co_ledger::decisions::{
    Draft,
    Ends,
    Ledger,
    Level,
    Reach,
};
use co_review::news::{
    Looking,
    News,
};
use co_store::roster::Roster;

use crate::fixture::{
    Desk,
    LATER,
    Outcome,
};

/// Three hours after [`LATER`]: the line of the task's opening holds the next one back no more.
const AFTER: &str = "2026-12-17T14:00:00+00:00";
/// An hour after [`AFTER`].
const HOUR_ON: &str = "2026-12-17T15:00:00+00:00";
/// A minute after [`HOUR_ON`].
const MINUTE_ON: &str = "2026-12-17T15:01:00+00:00";
/// Three hours after [`HOUR_ON`].
const PAUSED_OUT: &str = "2026-12-17T18:00:00+00:00";
/// A day after [`LATER`].
const NEXT_DAY: &str = "2026-12-18T11:00:00+00:00";

/// A desk an hour on, whose task's team lead and a developer are on the staff, and where the company names news to all;
/// its lead has heard what the task did as it opened, and three hours have gone by.
fn desk() -> Outcome<Desk> {
    let desk = Desk::open()?.later();
    desk.hire("team-lead", "team-lead", "claude")?;
    desk.hire("developer", "developer", "claude")?;
    let mut desk = desk.telling(ForWhom::Every(Every::All));
    desk.news("team-lead")?
        .ok_or("the task's opening is no news")?;
    desk.go_to(AFTER.parse()?);
    Ok(desk)
}

impl Desk {
    /// The news named now to the member `key`, where the page never shows the tasks `hidden`, which the member then has.
    fn news_beside(&self, key: &str, hidden: &BTreeSet<String>) -> Outcome<Option<News>> {
        let roster = Roster::of(self.store())?;
        let member = roster
            .by_session(&format!("local_{key}"))
            .ok_or("no member")?;
        let looking = Looking {
            member,
            hidden,
            now: self.store().now(),
        };
        let mut co = self.co(key);
        let news = co.untold(&looking)?;
        if let Some(news) = &news {
            co.news_reached(news.given(member))?;
        }
        Ok(news)
    }

    /// The lines named now to the member `key`.
    fn news(&self, key: &str) -> Outcome<Option<String>> {
        Ok(self
            .news_beside(key, &BTreeSet::new())?
            .map(|news| news.to_string()))
    }

    /// A decision of the owner for the task, recorded now.
    fn decide(&self) -> Outcome {
        let task: TaskId = self.task.parse()?;
        let draft = Draft {
            said: self.store().now().to_string().parse()?,
            words: "ship the oven".to_owned(),
            settles: "whether the oven ships".to_owned(),
            task: Some(self.task.clone()),
            source: "chat:1".parse()?,
            supersedes: None,
            reach: Some(Reach::of(
                Level::Task {
                    task,
                    rows: Vec::new(),
                },
                Ends::Task,
            )?),
            word: None,
            message: None,
            question: None,
            keeps: None,
            wanted: None,
        };
        let store = self.store();
        let draft = draft.checked(&self.config().approvals, store)?;
        let (_, line) = Ledger::of(store)?.add(draft, store.now().into())?;
        store.write(|write| write.add_rows(slice::from_ref(&line), "decision"))?;
        Ok(())
    }
}

/// A step the task took.
fn step(name: &str) -> StepTaken {
    StepTaken {
        step: name.to_owned(),
        note: String::new(),
    }
}

/// A row done, or given up where `dropped` says why.
fn finished(row: &str, dropped: Option<&str>) -> Finished {
    Finished {
        row: row.to_owned(),
        results: Vec::new(),
        dropped: dropped.map(str::to_owned),
        seen: None,
        parts: Vec::new(),
        met: Vec::new(),
        beside: None,
        asked: Vec::new(),
    }
}

/// The end of a deploy of `name`.
fn deployed(name: &str, how: Conclusion) -> Outcome<Body> {
    let at = LATER.parse()?;
    Ok(Deployed {
        run: "https://github.com/acme/shop/actions/runs/7".parse()?,
        attempt: 1,
        name: name.to_owned(),
        how,
        started: at,
        ended: at,
    }
    .into())
}

/// A note to the owner in the task's chat.
fn told() -> Told {
    Told {
        text: "the oven is in".to_owned(),
        files: Vec::new(),
        row: None,
        late: None,
    }
}

/// Breaks: leave out the step, the row done, or the version live; name a row given up, a deploy that failed, a step
/// taken again twice, or a decision, which the owner took himself; or record nothing once the lead has it, and it hears
/// it all again.
#[test]
fn the_lead_hears_once_of_what_its_task_did() -> Outcome {
    let mut desk = desk()?;
    desk.write_as("team-lead", step("execution"))?;
    desk.write_as("team-lead", step("execution"))?;
    desk.write_as("developer", finished("Oven", None))?;
    desk.write_as("developer", finished("Kiln", Some("not needed")))?;
    desk.write_as("manager", deployed("shop 1.2", Conclusion::Success)?)?;
    desk.write_as("manager", deployed("shop 1.3", Conclusion::Failure)?)?;
    desk.decide()?;
    assert_eq!(
        desk.news("team-lead")?.ok_or("no news")?,
        format!(
            "News of the tasks you run that the owner has not been told:\n- {} Gate dry run: step execution taken; \
             row Oven done; shop 1.2 live\nTell him in each task's chat what he needs of it: `co tell <task> \
             --body-file -`. Each is named once.",
            desk.task
        )
    );
    assert_eq!(desk.news("team-lead")?, None);
    desk.go_to(NEXT_DAY.parse()?);
    desk.write_as("developer", finished("Lamp", None))?;
    let lines = desk.news("team-lead")?.ok_or("no news")?;
    assert!(lines.contains(": row Lamp done\n"), "{lines}");
    Ok(())
}

/// Break: let a note to the owner end nothing, and the step before it is named.
#[test]
fn a_note_to_the_owner_ends_the_news_before_it() -> Outcome {
    let mut desk = desk()?;
    desk.write_as("team-lead", step("execution"))?;
    desk.write_as("team-lead", told())?;
    assert_eq!(desk.news("team-lead")?, None);
    desk.go_to(NEXT_DAY.parse()?);
    desk.write_as("team-lead", step("knowledge"))?;
    let lines = desk.news("team-lead")?.ok_or("no news")?;
    assert!(lines.contains(": step knowledge taken\n"), "{lines}");
    Ok(())
}

/// Breaks: name news to a member that does not run the task, or with the switch off.
#[test]
fn only_the_lead_hears_and_only_where_the_company_names_news() -> Outcome {
    let desk = desk()?;
    desk.write_as("team-lead", step("execution"))?;
    assert_eq!(desk.news("developer")?, None);
    let off = desk.telling(ForWhom::default());
    assert_eq!(off.news("team-lead")?, None);
    let on = off.telling(ForWhom::Members(vec!["team-lead".to_owned()]));
    assert!(on.news("team-lead")?.is_some());
    Ok(())
}

/// Breaks: tell of a task kept back from every chat, or of one the page never shows.
#[test]
fn a_task_kept_back_or_hidden_has_no_line() -> Outcome {
    let desk = desk()?;
    desk.write_as("team-lead", step("execution"))?;
    assert!(
        desk.news_beside("team-lead", &BTreeSet::from([desk.task.clone()]))?
            .is_none()
    );
    desk.write_as("manager", KeptBack { auditor: None })?;
    assert_eq!(desk.news("team-lead")?, None);
    Ok(())
}

/// Breaks: name news at every turn's end, and another task's row done is named within the hour; time the wait by each
/// task; or hold back what went live too.
#[test]
fn the_next_news_waits_three_hours_but_what_went_live_brings_it_at_once() -> Outcome {
    let mut desk = desk()?;
    let other = desk.open_task("Kiln")?;
    let lead = Assigned {
        role: "team-lead".into(),
        member: "local_team-lead".to_owned(),
        name: "dry-team-lead".to_owned(),
        repo: None,
        reviews: String::new(),
    };
    desk.write_to(&other, "manager", lead)?;
    desk.write_as("team-lead", step("execution"))?;
    desk.news("team-lead")?.ok_or("no news")?;
    desk.go_to(HOUR_ON.parse()?);
    desk.write_to(&other, "developer", finished("Oven", None))?;
    assert_eq!(desk.news("team-lead")?, None);
    desk.write_as("manager", deployed("shop 1.2", Conclusion::Success)?)?;
    let lines = desk.news("team-lead")?.ok_or("no news")?;
    assert!(
        lines.contains(&format!("- {other} Kiln: row Oven done\n")),
        "{lines}"
    );
    assert!(lines.contains(": shop 1.2 live\n"), "{lines}");
    desk.go_to(MINUTE_ON.parse()?);
    desk.write_to(&other, "developer", finished("Lamp", None))?;
    assert_eq!(desk.news("team-lead")?, None);
    desk.go_to(PAUSED_OUT.parse()?);
    let lines = desk.news("team-lead")?.ok_or("no news")?;
    assert!(lines.contains(": row Lamp done\n"), "{lines}");
    Ok(())
}

/// Break: take news of any age, and a step of yesterday is named.
#[test]
fn work_a_day_old_is_no_news() -> Outcome {
    let mut desk = desk()?;
    desk.write_as("team-lead", step("execution"))?;
    desk.go_to("2026-12-18T14:02:00+00:00".parse()?);
    assert_eq!(desk.news("team-lead")?, None);
    Ok(())
}
