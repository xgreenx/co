//! What the threads of the tasks from the chat hear, over a real store.

use std::{
    fs,
    slice,
    thread,
    time::{
        Duration,
        Instant,
    },
};

use co_cli::cmd::slack::news::Happened;
use co_core::{
    Body,
    Clock as _,
    Event,
    KeptBack,
    PrLinked,
    PrSettled,
    PrState,
    PullRequestRef,
    Released,
    TaskId,
};
use co_fixtures::tasks::{
    URL,
    numbered,
    step,
};
use co_messages::messages::room::Part;
use co_slack::{
    News,
    NewsId,
    NewsKind,
    TaskNews,
    TaskNewsKind,
};
use co_store::task::{
    Step,
    Tasks as _,
};
use jiff::SignedDuration;

use crate::chat_tasks::{
    ADA,
    Office,
    Outcome,
    message,
    words,
};

/// An office with an open task that Ada gave by the first message.
struct Given {
    office: Office,
    id: TaskId,
}

impl Given {
    fn open() -> Outcome<Given> {
        let office = Office::open()?;
        office.tasks.hand(&words(ADA, 1, 1, "Paint the door"))?;
        let id = office.opens(&message(1))?;
        Ok(Given { office, id })
    }

    /// The store writes `body` of the task.
    fn writes(&self, body: impl Into<Body>) -> Outcome {
        self.office.writes(&self.id.to_string(), body)
    }

    /// The numbers and kinds of the news after `after` that is there already.
    fn hears(&self, after: Option<NewsId>) -> Outcome<Vec<(NewsId, TaskNewsKind)>> {
        let news = self.office.tasks.news(after, Instant::now())?;
        news.into_iter()
            .map(|news| Ok((news.id, Given::kind(news)?)))
            .collect()
    }

    /// What `news` tells, once it is seen to go to the thread of the first message.
    fn kind(news: News) -> Outcome<TaskNewsKind> {
        let NewsKind::Task(TaskNews { thread, kind, .. }) = news.what else {
            return Err("no news of a task".into());
        };
        assert_eq!(thread, message(1));
        Ok(kind)
    }

    /// The kinds alone.
    fn kinds(&self, after: Option<NewsId>) -> Outcome<Vec<TaskNewsKind>> {
        Ok(self
            .hears(after)?
            .into_iter()
            .map(|(_, kind)| kind)
            .collect())
    }
}

fn linked() -> PrLinked {
    PrLinked {
        url: URL
            .parse::<PullRequestRef>()
            .expect("a pull request link")
            .into(),
        author: String::new(),
    }
}

/// Break: number the news anew at each call.
#[test]
fn a_thread_hears_of_its_task_from_the_opening_to_the_end() -> Outcome {
    let given = Given::open()?;
    let request = URL.parse()?;
    let opened = TaskNewsKind::Opened {
        id: given.id.clone(),
    };
    assert_eq!(given.kinds(None)?, slice::from_ref(&opened));
    given.writes(linked())?;
    given.writes(PrSettled {
        url: URL.parse::<PullRequestRef>()?.into(),
        state: PrState::Merged,
    })?;
    given.writes(step(Step::Done, "painted"))?;
    let all = given.hears(None)?;
    let expected = [
        opened,
        TaskNewsKind::RequestOpened { request },
        TaskNewsKind::RequestMerged {
            request: URL.parse()?,
        },
        TaskNewsKind::Done,
    ];
    assert_eq!(
        all.iter().map(|(_, kind)| kind.clone()).collect::<Vec<_>>(),
        expected
    );
    assert!(
        all.is_sorted_by(|(one, _), (next, _)| one < next),
        "{all:?}"
    );
    assert_eq!(given.hears(None)?, all, "each keeps its number");
    assert_eq!(given.hears(Some(all[1].0))?, all[2..]);
    assert_eq!(given.hears(Some(all[3].0))?, []);
    Ok(())
}

/// Break: tell the requests that were linked alone, and none that shows a change opened before it.
#[test]
fn a_thread_hears_of_a_request_that_shows_a_change() -> Outcome {
    let given = Given::open()?;
    for body in numbered(URL) {
        given.writes(body)?;
    }
    let kinds = given.kinds(None)?;
    let request = URL.parse()?;
    assert_eq!(kinds[1..], [TaskNewsKind::RequestOpened { request }]);
    Ok(())
}

/// Break: tell a request linked twice as two.
#[test]
fn a_request_linked_anew_later_is_no_news() -> Outcome {
    let given = Given::open()?;
    given.writes(linked())?;
    let mut task = given.office.company.store().load(given.id.as_str())?;
    let told = Happened::all(&task);
    let mut anew = Event::clone(task.events.last().ok_or("no event")?);
    anew.at = (given.office.clock.now() + SignedDuration::from_hours(1)).into();
    task.events.push(anew.into());
    assert_eq!(told.len(), 2, "{told:?}");
    assert_eq!(Happened::all(&task), told);
    Ok(())
}

/// Break: tell a request whatever was said last, or leave out the end too.
#[test]
fn of_a_task_kept_back_the_thread_hears_no_request() -> Outcome {
    let given = Given::open()?;
    given.writes(KeptBack::default())?;
    given.writes(linked())?;
    given.writes(step(Step::Done, "stopped: not wanted"))?;
    let heard = given.hears(None)?;
    let opened = TaskNewsKind::Opened {
        id: given.id.clone(),
    };
    assert_eq!(
        heard
            .iter()
            .map(|(_, kind)| kind.clone())
            .collect::<Vec<_>>(),
        [opened, TaskNewsKind::Dropped]
    );
    given.writes(Released {})?;
    let request = URL.parse()?;
    assert_eq!(
        given.kinds(heard.last().map(|(id, _)| *id))?,
        [TaskNewsKind::RequestOpened { request }]
    );
    Ok(())
}

/// Break: let go of what is old and derive it again from the store.
#[test]
fn what_is_a_month_old_is_not_told_again() -> Outcome {
    let given = Given::open()?;
    assert_eq!(given.hears(None)?.len(), 1);
    given.office.clock.on(SignedDuration::from_hours(31 * 24));
    assert_eq!(given.hears(None)?, []);
    Ok(())
}

/// Break: count from the file alone, and what happens next has a number below the last one heard.
#[test]
fn news_after_the_file_is_gone_still_reaches_the_thread() -> Outcome {
    let given = Given::open()?;
    given.writes(linked())?;
    given.hears(None)?;
    fs::remove_file(given.office.folder.path().join("slack.json"))?;
    given.writes(step(Step::Done, "painted"))?;
    // Above any number the store's own news come to.
    let last = NewsId(100);
    let heard = given.hears(Some(last))?;
    assert!(heard.iter().all(|(id, _)| *id > last), "{heard:?}");
    assert_eq!(
        heard.last().map(|(_, kind)| kind),
        Some(&TaskNewsKind::Done),
        "{heard:?}"
    );
    assert_eq!(given.hears(heard.last().map(|(id, _)| *id))?, []);
    Ok(())
}

/// An update may read an event that the co before it left out. Break: know what is told by its event's place in the
/// log.
#[test]
fn nothing_is_told_twice_once_an_older_event_is_read() -> Outcome {
    let given = Given::open()?;
    given.writes(linked())?;
    let last = given.hears(None)?.last().map(|(id, _)| *id);
    let mut task = given.office.company.store().load(given.id.as_str())?;
    let first = task.events.first().ok_or("no event")?.clone();
    task.events.insert(0, first);
    let (file, now) = (&given.office.tasks.file, given.office.clock.now().into());
    let told =
        file.change(|handed| handed.tell(&Happened::all(&task), &[], last, now))?;
    assert_eq!(told, []);
    Ok(())
}

/// Break: count on from whatever number is asked, and the count ends.
#[test]
fn a_number_no_count_reaches_leaves_the_count_alone() -> Outcome {
    let given = Given::open()?;
    let first = given.hears(None)?;
    assert_eq!(given.hears(Some(NewsId(u32::MAX.into())))?, []);
    given.writes(step(Step::Done, "painted"))?;
    assert_eq!(given.hears(first.last().map(|(id, _)| *id))?.len(), 1);
    Ok(())
}

/// Break: look once and wait out the time.
#[test]
fn whoever_waits_hears_as_the_store_moves() -> Outcome {
    let given = Given::open()?;
    let last = given.hears(None)?.last().map(|(id, _)| *id);
    let tasks = &given.office.tasks;
    let heard = thread::scope(|scope| {
        let waits =
            scope.spawn(|| tasks.news(last, Instant::now() + Duration::from_secs(60)));
        let written = given.writes(step(Step::Done, "painted"));
        tasks.now.room.moved(Part::Store);
        written.map(|()| waits.join())
    })?;
    let news = heard.map_err(|_| "the wait panicked")??;
    let kinds = news
        .into_iter()
        .map(Given::kind)
        .collect::<Outcome<Vec<_>>>()?;
    assert_eq!(kinds, [TaskNewsKind::Done]);
    Ok(())
}
