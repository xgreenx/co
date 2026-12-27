//! `/stumble`: a page that is open tells what it met, in names, places and numbers alone.

use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Whole as _,
    daemon::{
        self,
        Daemon,
    },
};
use co_page::stumble::{
    Engine,
    Spot,
    Stumble,
    StumbleRoute,
    Stumbled,
};
use co_watch::request::{
    RequestError,
    RequestHead,
};
use serde::Deserialize;

use crate::{
    answer::Answer,
    question::DEADLINE,
    web_page::WebPage,
};

/// The most faults one list names.
const NAMED: usize = 20;
/// How many lists are read in [`SPAN`], from all browsers together: a page sends one in 30 seconds at most.
const LISTS: usize = 10;
const SPAN: Duration = Duration::from_secs(60);

/// What a page sends.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct List {
    /// The sum of its files; none where it had no answer yet that names it.
    page: Option<String>,
    stumbles: Vec<Stumble>,
}

impl List {
    /// The list in `body`; none for one that does not fit.
    fn read(body: &[u8]) -> Option<List> {
        let list: List = serde_json::from_slice(body).ok()?;
        (1..=NAMED).contains(&list.stumbles.len()).then_some(list)
    }

    /// Its faults, each script in the words of `page`; none where `page` has no such script.
    fn within(self, page: &WebPage) -> Option<Vec<Stumble>> {
        let mut stumbles = self.stumbles;
        for stumble in &mut stumbles {
            if let Stumble::Error {
                at: Some(Spot { file, .. }),
                ..
            }
            | Stumble::Promise {
                at: Some(Spot { file, .. }),
                ..
            } = stumble
            {
                *file = page.script(file)?.to_owned();
            }
        }
        Some(stumbles)
    }
}

/// When the last lists came.
#[derive(Default)]
pub(crate) struct Stumbles(Mutex<VecDeque<Instant>>);

impl Stumbles {
    /// Whether one more list is read `now`.
    fn takes(&self, now: Instant) -> bool {
        let mut came = self.0.lock().whole();
        while came
            .front()
            .is_some_and(|first| now.duration_since(*first) >= SPAN)
        {
            came.pop_front();
        }
        let room = came.len() < LISTS;
        if room {
            came.push_back(now);
        }
        room
    }

    /// Writes what a signed-in browser sent into the log and hands it to `daemon`. Its lines count for the files of
    /// `page` alone, so a list of another page is dropped.
    pub(crate) fn hear(
        &self,
        head: &RequestHead,
        body: &[u8],
        page: &WebPage,
        daemon: &dyn Daemon,
    ) -> Result<Answer, RequestError> {
        if head.one("content-type")? != Some("application/json") {
            return Ok(Answer::Forbidden);
        }
        if head.one("content-encoding")?.is_some() {
            return Ok(Answer::BadRequest);
        }
        if !self.takes(Instant::now()) {
            return Ok(Answer::TooMany);
        }
        let Some(list) = List::read(body) else {
            return Ok(Answer::BadRequest);
        };
        let named = list.page.is_some();
        // Before its scripts are looked for: another page may have one that this one lacks.
        if list.page.as_ref().is_some_and(|sum| sum != page.sum()) {
            return Ok(Answer::Taken);
        }
        let Some(stumbles) = list.within(page) else {
            return Ok(Answer::BadRequest);
        };
        let engine = head.one("user-agent")?.and_then(Engine::named);
        let commit = page.commit();
        for stumble in &stumbles {
            tracing::warn!(
                %stumble,
                engine = engine.map(tracing::field::display),
                commit = commit.map(tracing::field::display),
                named,
                "co web: the page stumbled"
            );
        }
        if let Some(commit) = commit.cloned() {
            let stumbled = Stumbled {
                commit,
                engine,
                stumbles,
            };
            if let Err(error) = daemon::ask::<StumbleRoute>(daemon, &stumbled, DEADLINE) {
                tracing::warn!(%error, "co web: nobody was told of these faults");
            }
        }
        Ok(Answer::Taken)
    }
}
