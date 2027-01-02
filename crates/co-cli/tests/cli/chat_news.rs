//! What the threads of the tasks from the chat hear, over a real store.

use std::{
    collections::BTreeSet,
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
    Chatted,
    Clock as _,
    Event,
    Finished,
    Found,
    KeptBack,
    LookEnded,
    LookLater,
    MANAGER,
    PrLinked,
    PrRow,
    PrSettled,
    PrState,
    PullRequestRef,
    Released,
    RowCancelled,
    RowOpened,
    RowsDesigned,
    TaskId,
    WordId,
};
use co_fixtures::tasks::{
    URL,
    commit_id,
    numbered,
    session,
    step,
    takes,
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

/// The pull request `number` of one repository.
fn request(number: u32) -> Outcome<PullRequestRef> {
    Ok(format!("https://github.com/acme/doors/pull/{number}").parse()?)
}

/// The end of the row `row`, given up where `dropped` says why.
fn ends(row: &str, dropped: Option<&str>) -> Finished {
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

impl Given {
    /// An office whose open task links the request 1 for the row `Door` and merged the request 2, and then takes Ada's first
    /// message, for `row`.
    fn filed(row: Option<&str>) -> Outcome<Given> {
        let office = Office::open()?;
        office.tasks.hand(&words(ADA, 1, 1, "Paint the door"))?;
        let id = office
            .company
            .create("Doors", &session(MANAGER))
            .id
            .parse()?;
        let given = Given { office, id };
        given.links(1, "Door")?;
        given.links(2, "Wall")?;
        given.merges(2)?;
        given.names(row)?;
        Ok(given)
    }

    /// The task takes the message for `row`, at first or anew.
    fn names(&self, row: Option<&str>) -> Outcome {
        let handed = self.office.tasks.file.read()?;
        let id = handed.given().first().ok_or("nobody gave it")?.id;
        self.writes(Chatted {
            row: row.map(str::to_owned),
            ..handed.chatted(id)?
        })
    }

    /// The task links the request `number` for `row`.
    fn links(&self, number: u32, row: &str) -> Outcome {
        self.writes(PrLinked {
            url: request(number)?.into(),
            author: String::new(),
        })?;
        self.writes(PrRow {
            url: request(number)?.into(),
            row: row.to_owned(),
            beside: Vec::new(),
        })
    }

    fn merges(&self, number: u32) -> Outcome {
        self.writes(PrSettled {
            url: request(number)?.into(),
            state: PrState::Merged,
        })
    }

    /// What the thread hears after the opening, which comes first and once.
    fn after_opening(&self) -> Outcome<Vec<TaskNewsKind>> {
        let mut kinds = self.kinds(None)?;
        let id = self.id.clone();
        assert_eq!(kinds.first(), Some(&TaskNewsKind::Opened { id }));
        Ok(kinds.split_off(1))
    }
}

/// Breaks: tell what the task did before the message; or tell each request of the task where no row is named.
#[test]
fn a_message_filed_into_an_old_task_brings_no_old_request() -> Outcome {
    for row in [None, Some("Door")] {
        let given = Given::filed(row)?;
        assert_eq!(given.after_opening()?, [], "{row:?}");
        given.links(1, "Door")?;
        assert_eq!(given.after_opening()?, [], "{row:?}: linked anew");
    }
    let given = Given::filed(None)?;
    given.links(3, "Door")?;
    given.writes(ends("Door", None))?;
    assert_eq!(given.after_opening()?, [], "nobody named the row");
    given.writes(step(Step::Done, "painted"))?;
    assert_eq!(given.after_opening()?, [TaskNewsKind::Done]);
    Ok(())
}

/// Breaks: tell the requests of the other rows; end the thread with the task alone; or go on after the row's end.
#[test]
fn a_thread_hears_of_its_row_alone_until_the_row_ends() -> Outcome {
    let given = Given::filed(Some("Door"))?;
    given.links(3, "Wall")?;
    given.links(4, "Door")?;
    given.merges(3)?;
    given.merges(4)?;
    given.writes(ends("Wall", None))?;
    let request = request(4)?;
    let mut heard = vec![
        TaskNewsKind::RequestOpened {
            request: request.clone(),
        },
        TaskNewsKind::RequestMerged { request },
    ];
    assert_eq!(given.after_opening()?, heard);
    given.writes(ends("Door", None))?;
    given.links(5, "Door")?;
    given.writes(step(Step::Done, "painted"))?;
    heard.push(TaskNewsKind::Done);
    assert_eq!(given.after_opening()?, heard);
    Ok(())
}

/// Breaks: take a row that was given up for one that is done; or let a task that closes first end no thread.
#[test]
fn a_row_given_up_or_its_task_s_end_ends_the_thread() -> Outcome {
    let given = Given::filed(Some("Door"))?;
    given.writes(ends("Door", Some("not wanted")))?;
    assert_eq!(given.after_opening()?, [TaskNewsKind::Dropped]);
    let given = Given::filed(Some("Door"))?;
    given.writes(step(Step::Done, "painted"))?;
    assert_eq!(given.after_opening()?, [TaskNewsKind::Done]);
    Ok(())
}

/// The owner's cancel of the row `row`, or with `is_back` the word that takes it back.
fn cancels(row: &str, is_back: bool) -> Outcome<RowCancelled> {
    Ok(RowCancelled {
        row: row.to_owned(),
        state: (!is_back).then(|| "open".to_owned()),
        word: WordId::after(0),
    })
}

/// Each way in which a row that ended opens again. Breaks: close the thread with the first end; or tell what comes while
/// the row is over.
#[test]
fn a_row_that_opens_again_is_heard_of_to_its_next_end() -> Outcome {
    let fails: Body = LookEnded {
        row: "Door".to_owned(),
        found: Found::Fails("it sticks".to_owned()),
        shown: Vec::new(),
        unsaid: Vec::new(),
    }
    .into();
    let later: Body = LookLater {
        row: "Door".to_owned(),
        requests: BTreeSet::new().into(),
        comes: "the handle".to_owned(),
    }
    .into();
    let opened: Body = RowOpened {
        row: "Door".to_owned(),
    }
    .into();
    let done = || Body::from(ends("Door", None));
    let ways = [
        (done(), takes("Door"), TaskNewsKind::Done),
        (done(), opened, TaskNewsKind::Done),
        (done(), fails, TaskNewsKind::Done),
        (done(), later, TaskNewsKind::Done),
        (
            cancels("Door", false)?.into(),
            cancels("Door", true)?.into(),
            TaskNewsKind::Dropped,
        ),
    ];
    for (end, again, first) in ways {
        let given = Given::filed(Some("Door"))?;
        given.writes(end)?;
        given.links(5, "Door")?;
        assert_eq!(given.after_opening()?, slice::from_ref(&first));
        given
            .office
            .company
            .clock()
            .pass(SignedDuration::from_hours(1));
        given.writes(again)?;
        given.links(6, "Door")?;
        given.merges(6)?;
        given.writes(ends("Door", None))?;
        given.writes(step(Step::Done, "painted"))?;
        let request = request(6)?;
        let expected = [
            first,
            TaskNewsKind::RequestOpened {
                request: request.clone(),
            },
            TaskNewsKind::RequestMerged { request },
            TaskNewsKind::Done,
        ];
        assert_eq!(given.after_opening()?, expected);
    }
    Ok(())
}

/// Break: count a row of a design that is open again as over, and the other's end ends the thread.
#[test]
fn a_design_is_not_over_while_a_row_of_it_is_open_again() -> Outcome {
    let given = Given::filed(Some("Door"))?;
    given.writes(RowsDesigned {
        rows: vec!["Frame".to_owned(), "Leaf".to_owned()],
        of: "Door".to_owned(),
        url: request(6)?,
        commit: commit_id("d"),
    })?;
    given.writes(cancels("Leaf", false)?)?;
    given.writes(cancels("Leaf", true)?)?;
    given.writes(ends("Frame", None))?;
    assert_eq!(given.after_opening()?, []);
    given.writes(ends("Leaf", None))?;
    assert_eq!(given.after_opening()?, [TaskNewsKind::Done]);
    Ok(())
}

/// A design ends its row as given up and brings the rows it is built in. Breaks: tell that end; hear of none of the new
/// rows; or end with the first of them.
#[test]
fn the_rows_of_a_design_take_the_place_of_their_row() -> Outcome {
    let given = Given::filed(Some("Door"))?;
    given.writes(ends("Door", Some("its design made it two rows")))?;
    given.writes(RowsDesigned {
        rows: vec!["Frame".to_owned(), "Leaf".to_owned()],
        of: "Door".to_owned(),
        url: request(6)?,
        commit: commit_id("d"),
    })?;
    given.links(7, "Leaf")?;
    given.writes(ends("Leaf", None))?;
    let opened = TaskNewsKind::RequestOpened {
        request: request(7)?,
    };
    assert_eq!(given.after_opening()?, slice::from_ref(&opened));
    given.writes(ends("Frame", Some("not wanted")))?;
    assert_eq!(given.after_opening()?, [opened, TaskNewsKind::Done]);
    Ok(())
}

/// Breaks: tell the opening again; or count the row from its naming, and miss what it did since the message.
#[test]
fn a_row_named_later_counts_from_the_message() -> Outcome {
    let given = Given::filed(None)?;
    given.links(3, "Door")?;
    given.names(Some("Door"))?;
    given.writes(ends("Door", None))?;
    let request = request(3)?;
    let expected = [TaskNewsKind::RequestOpened { request }, TaskNewsKind::Done];
    assert_eq!(given.after_opening()?, expected);
    Ok(())
}

/// The daemon's file may hold old requests of a task kept back, as an older co wrote them. Break: keep them, and the release
/// tells them.
#[test]
fn a_release_brings_no_request_that_waited_from_before() -> Outcome {
    let given = Given::filed(None)?;
    let (file, now) = (&given.office.tasks.file, given.office.clock.now().into());
    let task = given.office.company.store().load(given.id.as_str())?;
    let mut old = Happened::all(&task);
    old[0].news.kind = TaskNewsKind::RequestOpened {
        request: request(1)?,
    };
    given.writes(KeptBack::default())?;
    file.change(|handed| handed.tell(&old, &[message(1)], None, now))?;
    let heard = given.hears(None)?;
    assert_eq!(heard.len(), 1, "the opening alone: {heard:?}");
    given.names(Some("Door"))?;
    given.writes(Released {})?;
    assert_eq!(given.hears(heard.last().map(|(id, _)| *id))?, []);
    Ok(())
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
