//! The App's webhook deliveries: GitHub sends each event once and lists for three days whether the attempt was taken;
//! an event whose attempt failed comes again only when GitHub is asked for another: at the daemon's start, once the
//! listener says that it missed some, once none came for a while, and at a steady pace.

use std::{
    collections::HashSet,
    fs,
    io,
    mem,
    path::{
        Path,
        PathBuf,
    },
    sync::mpsc::{
        Receiver,
        RecvTimeoutError,
    },
    time::{
        Duration,
        Instant,
    },
};

use co_core::{
    Clock,
    IfThere as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::Deserialize;

use crate::ghapp::{
    API,
    App,
    AppError,
    Http,
};

/// The most attempts GitHub lists on one page.
const PAGE: usize = 100;
/// How long GitHub waits for the answer to an attempt before it lists it as failed.
const ANSWERED: SignedDuration = SignedDuration::from_secs(10);

/// The waits before GitHub is asked for what the listener may have missed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Waits {
    /// How long no delivery comes before that is a silence, in which GitHub is asked. Each further ask of a silence waits
    /// as long as it lasted by then, up to the longest wait.
    pub quiet: Duration,
    /// The first after a word of missed events, or after the delivery that follows a failed ask, by whose end GitHub lists the attempts nobody answered as failed. Each
    /// further ask waits twice the wait before it. The ask after a silence waits for it too.
    pub first: Duration,
    /// The longest; once nothing was missed for that long, the next wait is the first again.
    pub longest: Duration,
    /// The longest between two asks, whatever comes: a few events may be lost among others that come.
    pub steady: Duration,
}

impl Waits {
    /// The daemon's: a missed event comes about ten minutes late at the most, as no ask is longer ago than that.
    pub const DAEMON: Waits = Waits {
        quiet: Duration::from_secs(300),
        first: ANSWERED.unsigned_abs(),
        longest: Duration::from_secs(600),
        steady: Duration::from_secs(600),
    };
}

/// What the App waits on to ask for failed deliveries again.
pub struct Signals {
    /// Each delivery that reached the listener, taken or missed, after which a failed ask runs again.
    pub arrived: Receiver<()>,
    /// Each word of the listener's that it may have missed some, on a channel of one place, sent before `arrived` tells
    /// of it.
    pub missed: Receiver<()>,
}

/// Why GitHub is asked.
#[derive(Clone, Copy, Debug)]
enum Why {
    /// The daemon started.
    Start,
    /// The listener may have missed some.
    Missed,
    /// No delivery came for a while.
    Silence,
    /// The first delivery after a silence came.
    SilenceEnded,
    /// The ask before failed, and a delivery came.
    Failed,
    /// The last ask was long ago.
    Steady,
}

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
        let Some(text) = fs::read_to_string(&self.0).if_there()? else {
            return Ok(None);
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
    /// [`App::redeliver`] now, and again after each word of missed events, one ask at a time at `waits`: what is missed
    /// while an ask waits or runs makes one more after it. It asks in a silence too, and once more after the first
    /// delivery that ends one, as GitHub may still wait for the last attempts of it. A delivery after
    /// an ask that failed makes one more too, at the same waits: it shows that GitHub is reached. No ask is longer ago
    /// than the steady wait. Returns once nobody can tell of any.
    pub fn follow(&self, asked: &Asked, signals: &Signals, waits: Waits) {
        let mut failed = !self.ask(asked, Why::Start);
        // Whether a delivery came since the ask that failed.
        let mut reached = false;
        let mut came = Instant::now();
        let mut last = came;
        // When the next ask of a silence is due, and whether this one had one.
        let mut quiet = came + waits.quiet;
        let mut silent = false;
        let mut wait = waits.first;
        let mut calm = came;
        let mut due: Option<(Instant, Why)> = None;
        loop {
            let now = Instant::now();
            let free = due.is_none();
            let missed = free && signals.missed.try_recv().is_ok();
            let why = match missed {
                true => Some(Why::Missed),
                false => (free && reached).then_some(Why::Failed),
            };
            if let Some(why) = why {
                if now >= calm {
                    wait = waits.first;
                }
                due = Some((now + wait, why));
                wait = (wait * 2).min(waits.longest);
            }
            let idle = quiet.min(last + waits.steady);
            let is_due = due.take_if(|(at, _)| *at <= now);
            let why = match is_due {
                Some((_, why)) => Some(why),
                None if quiet <= now => Some(Why::Silence),
                None => (idle <= now).then_some(Why::Steady),
            };
            if let Some(why) = why {
                failed = !self.ask(asked, why);
                reached = false;
                last = Instant::now();
                if is_due.is_some() {
                    calm = last + waits.longest;
                }
                silent |= matches!(why, Why::Silence);
                // By the time that passed: the ask may have outlasted several waits, and what came meanwhile is read first.
                if quiet <= last {
                    quiet = last + (last - came).min(waits.longest);
                }
                continue;
            }
            let next = due.map_or(idle, |(at, _)| at.min(idle));
            match signals.arrived.recv_timeout(next - now) {
                Ok(()) => {
                    came = Instant::now();
                    quiet = came + waits.quiet;
                    if mem::take(&mut silent) {
                        due = Some((came + waits.first, Why::SilenceEnded));
                    }
                    reached = failed;
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// [`App::redeliver`], logged with `why` it runs; whether it ended without an error.
    fn ask(&self, asked: &Asked, why: Why) -> bool {
        self.redeliver(asked)
            .inspect(|events| {
                tracing::info!(
                    events,
                    ?why,
                    "asked GitHub for the events whose delivery failed"
                );
            })
            .inspect_err(|error| {
                tracing::warn!(
                    %error,
                    ?why,
                    "GitHub was not asked for the events whose delivery failed; one more ask follows the next event"
                );
            })
            .is_ok()
    }

    /// Asks GitHub for another attempt of each event it tried to deliver since `asked` and no attempt brought, then
    /// moves `asked` to now, less the time in which GitHub may still wait for an attempt's answer; how many it asked
    /// for. The first ask only starts the time. An attempt GitHub refuses holds
    /// up no newer one, and `asked` moves only to the oldest such attempt, which the next ask covers again. After an
    /// error `asked` stays, so the next ask covers the same time: an event brought meanwhile is not asked for twice.
    pub fn redeliver(&self, asked: &Asked) -> Result<usize, AppError> {
        let now = self.clock.now();
        let mut until = now - ANSWERED;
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
    fn missed(
        &self,
        since: Timestamp,
        headers: &[(&str, String)],
    ) -> Result<Vec<Attempt>, AppError> {
        let mut attempts: Vec<Attempt> = Vec::new();
        let mut next = Some(format!("{API}/app/hook/deliveries?per_page={PAGE}"));
        // GitHub lists the newest first.
        while let Some(url) = next.filter(|_| {
            attempts
                .last()
                .is_none_or(|oldest| oldest.delivered_at >= since)
        }) {
            let answer = self.http.call("GET", &url, headers, None)?;
            let page: Vec<Attempt> =
                serde_json::from_str(&answer.body).map_err(|source| {
                    AppError::Answer {
                        method: "GET".to_owned(),
                        url,
                        expected: "list of deliveries",
                        source,
                    }
                })?;
            attempts.extend(page);
            next = answer.next;
        }
        let taken = attempts.iter().filter(|attempt| attempt.taken());
        let mut seen: HashSet<String> =
            taken.map(|attempt| attempt.guid.clone()).collect();
        attempts.retain(|attempt| {
            attempt.delivered_at >= since && seen.insert(attempt.guid.clone())
        });
        attempts.reverse();
        Ok(attempts)
    }
}
