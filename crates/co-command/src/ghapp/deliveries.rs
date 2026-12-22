//! The App's webhook deliveries: GitHub sends each event once and lists for three days whether the attempt was taken;
//! an event whose attempt failed comes again only when GitHub is asked for another.

use std::collections::HashSet;
use std::fs;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;

use co_core::Clock;
use jiff::Timestamp;
use serde::Deserialize;

use crate::ghapp::{API, App, AppError, Http};

/// The most attempts GitHub lists on one page.
const PAGE: usize = 100;

/// One attempt to deliver an event, as GitHub lists it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
struct Attempt {
    /// The attempt's own id, by which GitHub is asked for another.
    id: u64,
    /// The event's delivery id, the same on each attempt.
    guid: String,
    /// When GitHub made the attempt.
    delivered_at: Timestamp,
    /// The listener's HTTP status, or the one GitHub gives an attempt nobody answered.
    status_code: u16,
}

impl Attempt {
    /// Whether the listener took it.
    fn taken(&self) -> bool {
        (200..400).contains(&self.status_code)
    }
}

/// Up to when GitHub was asked for the events whose delivery failed: a file holding that time.
#[derive(Clone, Debug)]
pub struct Asked(PathBuf);

impl Asked {
    /// The file's name in the daemon's state folder.
    pub const FILE: &'static str = "deliveries-asked";

    /// The time kept in `folder`.
    pub fn of(folder: &Path) -> Asked {
        Asked(folder.join(Asked::FILE))
    }

    /// The time it holds; None before the first ask, and, with a warning, for a file that holds no time.
    fn read(&self) -> Result<Option<Timestamp>, io::Error> {
        let text = match fs::read_to_string(&self.0) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e),
        };
        let read = text.trim().parse();
        if let Err(error) = &read {
            tracing::warn!(file = %self.0.display(), %error, "holds no time; missed deliveries are asked for from now on");
        }
        Ok(read.ok())
    }

    fn write(&self, at: Timestamp) -> Result<(), io::Error> {
        fs::write(&self.0, format!("{at}\n"))
    }
}

impl<H: Http, C: Clock> App<H, C> {
    /// [`App::redeliver`], and after an error once more at each event that `arrived` announces, until one ask ends
    /// without: an event that came shows that GitHub is reached.
    pub fn bring(&self, asked: &Asked, arrived: &Receiver<()>) {
        loop {
            match self.redeliver(asked) {
                Ok(events) => {
                    tracing::info!(events, "asked GitHub for the events whose delivery failed");
                    return;
                }
                Err(error) => tracing::warn!(
                    %error,
                    "GitHub was not asked for the events whose delivery failed; the next event asks again"
                ),
            }
            if arrived.recv().is_err() {
                return;
            }
        }
    }

    /// Asks GitHub for another attempt of each event it tried to deliver since `asked` and no attempt brought, then
    /// moves `asked` to now; how many it asked for. The first ask only starts the time. An attempt GitHub refuses holds
    /// up no newer one, and `asked` moves only to the oldest such attempt, which the next ask covers again. After an
    /// error `asked` stays, so the next ask covers the same time: an event brought meanwhile is not asked for twice.
    pub fn redeliver(&self, asked: &Asked) -> Result<usize, AppError> {
        let now = self.clock.now();
        let mut until = now;
        let mut events = 0;
        if let Some(since) = asked.read()? {
            let headers = self.headers(&format!("Bearer {}", self.jwt(self.key()?)?));
            for attempt in self.missed(since, &headers)? {
                let url = format!("{API}/app/hook/deliveries/{}/attempts", attempt.id);
                match self.http.call("POST", &url, &headers, None) {
                    Ok(_) => events += 1,
                    Err(error @ AppError::Refused { .. }) => {
                        tracing::warn!(event = attempt.guid, %error, "GitHub does not deliver this event again now");
                        until = until.min(attempt.delivered_at);
                    }
                    Err(error) => return Err(error),
                }
            }
        }
        asked.write(until)?;
        Ok(events)
    }

    /// The last attempt of each event GitHub tried to deliver since `since` and no attempt brought, oldest first.
    fn missed(&self, since: Timestamp, headers: &[(&str, String)]) -> Result<Vec<Attempt>, AppError> {
        let mut attempts: Vec<Attempt> = Vec::new();
        let mut next = Some(format!("{API}/app/hook/deliveries?per_page={PAGE}"));
        // GitHub lists the newest first.
        while let Some(url) = next.filter(|_| attempts.last().is_none_or(|oldest| oldest.delivered_at >= since)) {
            let answer = self.http.call("GET", &url, headers, None)?;
            let page: Vec<Attempt> = serde_json::from_str(&answer.body).map_err(|source| AppError::Answer {
                method: "GET".to_owned(),
                url,
                expected: "list of deliveries",
                source,
            })?;
            attempts.extend(page);
            next = answer.next;
        }
        let taken = attempts.iter().filter(|attempt| attempt.taken());
        let mut seen: HashSet<String> = taken.map(|attempt| attempt.guid.clone()).collect();
        attempts.retain(|attempt| attempt.delivered_at >= since && seen.insert(attempt.guid.clone()));
        attempts.reverse();
        Ok(attempts)
    }
}
