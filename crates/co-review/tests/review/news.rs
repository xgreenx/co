//! The news of the tasks a member runs that the owner has not been told: a step, a row done, a version live, a decision
//! he gave elsewhere; each named once to the task's lead, as its turn ends.

use std::collections::{BTreeMap, BTreeSet};

use co_core::{
    Body, Conclusion, DecisionId, Deployed, Every, Finished, ForWhom, KeptBack, StepTaken, TaskId, Told, Way, WordId,
};
use co_ledger::decisions::{Draft, Ends, Ledger, Level, Reach, Spoken};
use co_review::news::{Looking, News};
use co_store::roster::Roster;

use crate::fixture::{Desk, LATER, Outcome};

/// A minute after [`LATER`].
const SOON: &str = "2026-12-17T11:01:00+00:00";
/// A day after [`LATER`].
const NEXT_DAY: &str = "2026-12-18T11:00:00+00:00";

/// A desk an hour on, whose task's team lead and a developer are on the staff, and where the company names news to all;
/// its lead has heard what the task did as it opened, and a minute has gone by.
fn desk() -> Outcome<Desk> {
    let desk = Desk::open()?.later();
    desk.hire("team-lead", "team-lead", "claude")?;
    desk.hire("developer", "developer", "claude")?;
    let mut desk = desk.telling(ForWhom::Every(Every::All));
    desk.news("team-lead")?.ok_or("the task's opening is no news")?;
    desk.go_to(SOON.parse()?);
    Ok(desk)
}

/// What the page holds beside the store.
#[derive(Default)]
struct Page {
    hidden: BTreeSet<String>,
    talk: BTreeMap<WordId, TaskId>,
}

impl Desk {
    /// The news named now to the member `key`, `page` beside the store, which the member then has.
    fn news_beside(&self, key: &str, page: &Page) -> Outcome<Option<News>> {
        let roster = Roster::of(self.store())?;
        let member = roster.by_session(&format!("local_{key}")).ok_or("no member")?;
        let looking = Looking {
            member,
            hidden: &page.hidden,
            talk: &page.talk,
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
        Ok(self.news_beside(key, &Page::default())?.map(|news| news.to_string()))
    }

    /// The id of a decision for the task, recorded now, from the owner's word `word` where one is given.
    fn decision_now(&self, word: Option<WordId>) -> Outcome<DecisionId> {
        let task: TaskId = self.task.parse()?;
        let draft = Draft {
            said: self.store().now().to_string().parse()?,
            words: "ship the oven".to_owned(),
            settles: "whether the oven ships".to_owned(),
            task: Some(self.task.clone()),
            source: "chat:1".parse()?,
            supersedes: None,
            reach: Some(Reach::of(Level::Task { task, rows: Vec::new() }, Ends::Task)?),
            word: word.map(|id| Spoken {
                id,
                sentence: "ship the oven".to_owned(),
                way: Way::Inside,
            }),
            keeps: None,
        };
        let store = self.store();
        let draft = draft.checked(&self.config().approvals, store)?;
        let (decision, line) = Ledger::of(store)?.add(draft, store.now().into())?;
        store.write(|write| write.add_rows(&[line], "decision"))?;
        Ok(decision.id)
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
    }
}

/// Breaks: leave out the step, the row done, or the version live; name a row given up, a deploy that failed, or a step
/// taken again twice; or record nothing once the lead has it, and it hears it all again.
#[test]
fn the_lead_hears_once_of_what_its_task_did() -> Outcome {
    let mut desk = desk()?;
    desk.write_as("team-lead", step("execution"))?;
    desk.write_as("team-lead", step("execution"))?;
    desk.write_as("developer", finished("Oven", None))?;
    desk.write_as("developer", finished("Kiln", Some("not needed")))?;
    desk.write_as("manager", deployed("shop 1.2", Conclusion::Success)?)?;
    desk.write_as("manager", deployed("shop 1.3", Conclusion::Failure)?)?;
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
    let hidden = Page {
        hidden: BTreeSet::from([desk.task.clone()]),
        ..Page::default()
    };
    assert!(desk.news_beside("team-lead", &hidden)?.is_none());
    desk.write_as("manager", KeptBack { auditor: None })?;
    assert_eq!(desk.news("team-lead")?, None);
    Ok(())
}

/// Breaks: drop a decision the owner gave to the manager, or name one he gave in the task's own talk.
#[test]
fn a_decision_counts_unless_the_owner_gave_it_in_the_tasks_talk() -> Outcome {
    let mut desk = desk()?;
    let elsewhere = desk.decision_now(None)?;
    let lines = desk.news("team-lead")?.ok_or("no news")?;
    assert!(lines.contains(&format!(": decision {elsewhere} recorded\n")), "{lines}");
    desk.go_to(NEXT_DAY.parse()?);
    let word: WordId = "W-0001".parse()?;
    desk.decision_now(Some(word))?;
    let talk = Page {
        talk: BTreeMap::from([(word, desk.task.parse()?)]),
        ..Page::default()
    };
    assert!(desk.news_beside("team-lead", &talk)?.is_none());
    Ok(())
}

/// Break: take news of any age, and a step of yesterday is named.
#[test]
fn work_a_day_old_is_no_news() -> Outcome {
    let mut desk = desk()?;
    desk.write_as("team-lead", step("execution"))?;
    desk.go_to("2026-12-18T11:02:00+00:00".parse()?);
    assert_eq!(desk.news("team-lead")?, None);
    Ok(())
}
