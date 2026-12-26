//! What the daemon asked of GitHub, minute by minute: a log on the disk, its sums for `co github`, and a word to a
//! developer when a limit runs out.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        VecDeque,
    },
    fmt,
    fs::{
        self,
        OpenOptions,
    },
    io::{
        self,
        Write as _,
    },
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    DEVELOPER,
    IfThere as _,
};
use co_github::{
    Counted,
    Counts,
    Gh,
    Limit,
    Limits,
    Part,
    Payer,
    Quota,
    Route,
    Times,
};
use co_messages::messages::record::Wake;
use co_store::stamp::UtcDay as _;
use jiff::{
    SignedDuration,
    Timestamp,
    civil::Date,
};
use serde::{
    Deserialize,
    Serialize,
};

use crate::duty::{
    Duty,
    Records,
    Tell,
};

/// How often the calls are written down.
const EVERY: Duration = Duration::from_secs(60);
/// The minutes that tell how fast a limit is used.
const PACE: SignedDuration = SignedDuration::from_mins(10);
/// The least of them that tell it.
const LEAST: SignedDuration = SignedDuration::from_mins(4);
/// A limit that is used up sooner than this is told.
const SOON: SignedDuration = SignedDuration::from_mins(30);
/// How long GitHub's last word on a limit stands before GitHub is asked for it.
const SILENT: SignedDuration = SignedDuration::from_mins(10);
/// How many days of the log stay beside the present one.
const DAYS: i32 = 7;

/// What one login was asked for in a minute.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Minute {
    /// When it ended.
    pub at: At,
    /// Whose limits it took from.
    pub payer: Payer,
    /// What GitHub said of them then; none where it did not say.
    pub limits: Option<Limits>,
    /// The calls.
    pub calls: Vec<Call>,
}

/// The calls of one part of the daemon at one route.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Call {
    /// The limit they took from.
    pub quota: Quota,
    /// The part.
    pub part: Part,
    /// The route.
    pub route: Route,
    /// How many.
    #[serde(flatten)]
    pub times: Times,
}

/// The minutes on the disk: a file of JSON lines for each day in UTC, a week of them.
#[derive(Clone, Debug)]
pub struct CallLog(PathBuf);

impl CallLog {
    /// The log beside the duties' `records`.
    pub fn of(records: &Records) -> CallLog {
        CallLog(records.folder.join("github-calls"))
    }

    fn file(&self, day: Date) -> PathBuf {
        self.0.join(format!("{day}.jsonl"))
    }

    /// Writes `minutes` at the end of the file of the day of `now`. Its first line deletes the file that is too old.
    fn add(&self, minutes: &[Minute], now: Timestamp) -> io::Result<()> {
        let day = now.utc_day();
        let file = self.file(day);
        if !file.try_exists()? {
            fs::create_dir_all(&self.0)?;
            for age in 1..=DAYS {
                let old = day
                    .checked_sub(jiff::Span::new().days(DAYS + age))
                    .map_err(io::Error::other)?;
                fs::remove_file(self.file(old)).if_there()?;
            }
        }
        let mut lines = Vec::new();
        for minute in minutes {
            serde_json::to_writer(&mut lines, minute)?;
            lines.push(b'\n');
        }
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(file)?
            .write_all(&lines)
    }

    /// The minutes of the last `span` before `now`, at most a day, the oldest first. A line that a death cut short is
    /// left out.
    fn last(&self, span: SignedDuration, now: Timestamp) -> io::Result<Vec<Minute>> {
        let from = now - span;
        let mut days = vec![from.utc_day(), now.utc_day()];
        days.dedup();
        let mut minutes = Vec::new();
        for day in days {
            let text = fs::read_to_string(self.file(day))
                .if_there()?
                .unwrap_or_default();
            let read = text
                .lines()
                .filter_map(|line| serde_json::from_str::<Minute>(line).ok());
            minutes.extend(read.filter(|minute| Timestamp::from(minute.at) > from));
        }
        Ok(minutes)
    }
}

/// The duty over `counts`.
pub struct GitHubCalls {
    /// The calls of the daemon's readers.
    counts: Counts,
    /// What asks GitHub for the limits.
    github: Arc<Gh>,
    log: CallLog,
    /// The minutes within [`PACE`].
    recent: VecDeque<Minute>,
    /// GitHub's last word on each limit, and when it was heard.
    heard: BTreeMap<Payer, BTreeMap<Quota, (Limit, Timestamp)>>,
}

impl GitHubCalls {
    /// The duty over `counts`, which asks `github` for the limits and writes `log`.
    pub fn new(counts: Counts, github: Arc<Gh>, log: CallLog) -> GitHubCalls {
        GitHubCalls {
            counts,
            github,
            log,
            recent: VecDeque::new(),
            heard: BTreeMap::new(),
        }
    }

    /// The minute that ends at `now`, for each login that was asked for something in it.
    fn minutes(&mut self, now: Timestamp) -> Vec<Minute> {
        let mut payers: BTreeMap<Payer, Vec<Call>> = BTreeMap::new();
        for (
            Counted {
                payer,
                quota,
                part,
                route,
            },
            times,
        ) in self.counts.take()
        {
            payers.entry(payer).or_default().push(Call {
                quota,
                part,
                route,
                times,
            });
        }
        let minutes = payers.into_iter().map(|(payer, calls)| Minute {
            at: now.into(),
            limits: self.limits(&payer, now),
            payer,
            calls,
        });
        minutes.collect()
    }

    /// The limits of `payer` as the answers last told them. GitHub is asked where they told nothing of one for [`SILENT`],
    /// or since it began anew.
    fn limits(&mut self, payer: &Payer, now: Timestamp) -> Option<Limits> {
        let heard = self.heard.entry(payer.clone()).or_default();
        let told = self.github.told(payer).into_iter();
        heard.extend(told.map(|(quota, limit)| (quota, (limit, now))));
        let stands = |quota| {
            let (limit, at) = heard.get(&quota)?;
            (now.duration_since(*at) < SILENT && now.as_second() < limit.reset)
                .then_some(*limit)
        };
        if let (Some(rest), Some(graphql)) = (stands(Quota::Rest), stands(Quota::GraphQl))
        {
            return Some(Limits { rest, graphql });
        }
        let asked = self.github.limits(payer).unwrap_or_else(|error| {
            tracing::warn!(%payer, %error, "GitHub's limits did not read");
            None
        })?;
        heard.extend([
            (Quota::Rest, (asked.rest, now)),
            (Quota::GraphQl, (asked.graphql, now)),
        ]);
        Some(asked)
    }

    /// How fast `quota` of `payer` is used, by the recent minutes; none where it lasts.
    fn runs_out(&self, payer: &Payer, quota: Quota, now: Timestamp) -> Option<RunsOut> {
        let of = |minute: &Minute| {
            Some((Timestamp::from(minute.at), minute.limits?.of(quota)?))
        };
        let minutes: Vec<&Minute> = self
            .recent
            .iter()
            .filter(|minute| minute.payer == *payer)
            .collect();
        let (at, limit) = minutes.last().and_then(|minute| of(minute))?;
        // Those since the limit began anew.
        let since = |minute: &&&Minute| {
            of(minute).is_some_and(|(_, one)| one.reset == limit.reset)
        };
        let (from, first) = minutes.iter().find(since).and_then(|minute| of(minute))?;
        let (span, used) = (
            at.duration_since(from),
            limit.used.saturating_sub(first.used),
        );
        let left = limit.limit.saturating_sub(limit.used);
        let lasts = match (left, used) {
            (0, _) => SignedDuration::ZERO,
            (_, 0) => return None,
            _ if span < LEAST => return None,
            (left, used) => SignedDuration::try_from_secs_f64(
                span.as_secs_f64() * left as f64 / used as f64,
            )
            .ok()?,
        };
        let again = Timestamp::from_second(limit.reset).ok()?;
        (lasts <= SOON && now + lasts < again).then(|| RunsOut {
            limit,
            lasts,
            again,
            calls: Sums::of(
                minutes
                    .iter()
                    .filter(since)
                    .flat_map(|minute| &minute.calls)
                    .filter(|call| call.quota == quota),
            ),
            span,
            used,
        })
    }
}

/// A limit that is used up before it begins anew.
struct RunsOut {
    limit: Limit,
    lasts: SignedDuration,
    again: Timestamp,
    /// The daemon's own calls in `span`.
    calls: Sums,
    span: SignedDuration,
    /// What was used of the limit in `span`, by the daemon and everybody else.
    used: u64,
}

/// When a developer heard of a limit: by its login and name, the time it begins anew at.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RanOut(BTreeMap<String, i64>);

impl Duty for GitHubCalls {
    const NAME: &'static str = "github-calls";
    const EVERY: Duration = EVERY;
    type Told = RanOut;
    type Error = io::Error;

    fn pass(
        &mut self,
        told: &mut RanOut,
        now: Timestamp,
    ) -> Result<Vec<Tell>, io::Error> {
        let minutes = self.minutes(now);
        if minutes.is_empty() {
            return Ok(Vec::new());
        }
        self.log.add(&minutes, now)?;
        let payers: Vec<Payer> =
            minutes.iter().map(|minute| minute.payer.clone()).collect();
        self.recent.extend(minutes);
        self.recent
            .retain(|minute| now.duration_since(minute.at.into()) <= PACE);
        told.0.retain(|_, again| *again > now.as_second());
        let mut tells = Vec::new();
        for payer in payers {
            for (quota, name) in [(Quota::GraphQl, "GraphQL"), (Quota::Rest, "REST")] {
                let key = format!("{payer}: {name}");
                let Some(out) = self.runs_out(&payer, quota, now) else {
                    continue;
                };
                if told.0.insert(key.clone(), out.limit.reset).is_none() {
                    tells.push(Tell::ask(DEVELOPER, out.said(&key), Wake::Now));
                }
            }
        }
        Ok(tells)
    }
}

impl RunsOut {
    /// What the developer hears of the limit `key`.
    fn said(&self, key: &str) -> String {
        let Limit { limit, used, .. } = self.limit;
        let lasts = match self.lasts.as_mins() {
            0 if used >= limit => "is used up".to_owned(),
            minutes => format!("runs out in {} minutes", minutes.max(1)),
        };
        let largest = self.calls.parts().into_iter().next();
        let cause = largest.map_or_else(
            || {
                "The daemon asked nothing of it: others on this login did, and `co github` does not show their calls. \
                 Find who asks so often and mend that."
                    .to_owned()
            },
            |(part, routes)| {
                format!(
                    "Of the daemon's {} calls the largest caller is {part}: {routes}. What these do not account for went \
                     to others on this login, whose calls `co github` does not show. Find why the largest asks so often \
                     and mend that; `co github` shows the daemon's hour.",
                    self.calls.calls()
                )
            },
        );
        format!(
            "**GitHub's limit of {key} {lasts}:** {used} of {limit} are used, and it begins anew at {}. In the last {} \
             minutes {} went. {cause}",
            self.again.strftime("%H:%M UTC"),
            self.span.as_mins(),
            self.used,
        )
    }
}

/// Calls summed by part and route.
#[derive(Clone, Debug, Default)]
struct Sums(BTreeMap<Part, BTreeMap<Route, Times>>);

impl Sums {
    fn of<'c>(calls: impl IntoIterator<Item = &'c Call>) -> Sums {
        let mut sums = Sums::default();
        for call in calls {
            let times = sums
                .0
                .entry(call.part.clone())
                .or_default()
                .entry(call.route.clone())
                .or_default();
            times.calls += call.times.calls;
            times.refused += call.times.refused;
        }
        sums
    }

    fn calls(&self) -> u64 {
        self.0
            .values()
            .flat_map(BTreeMap::values)
            .map(|times| times.calls)
            .sum()
    }

    fn refused(&self) -> u64 {
        self.0
            .values()
            .flat_map(BTreeMap::values)
            .map(|times| times.refused)
            .sum()
    }

    /// Each part with its routes, the one that asked most first.
    fn parts(&self) -> Vec<(&Part, Routes<'_>)> {
        let mut parts: Vec<_> = self
            .0
            .iter()
            .map(|(part, routes)| (part, Routes(routes)))
            .collect();
        parts.sort_by_key(|(_, routes)| Reverse(routes.calls()));
        parts
    }
}

/// The routes of one part: `212; graphql Head 180, pulls/N 32`.
struct Routes<'s>(&'s BTreeMap<Route, Times>);

impl Routes<'_> {
    fn calls(&self) -> u64 {
        self.0.values().map(|times| times.calls).sum()
    }
}

impl fmt::Display for Routes<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut routes: Vec<_> = self.0.iter().collect();
        routes.sort_by_key(|(_, times)| Reverse(times.calls));
        write!(f, "{}; ", self.calls())?;
        for (at, (route, times)) in routes.into_iter().enumerate() {
            write!(
                f,
                "{}{route} {}",
                if at == 0 { "" } else { ", " },
                times.calls
            )?;
        }
        Ok(())
    }
}

/// What `co github` prints: each login's calls of the last hour or day, by part and route.
pub struct Report {
    minutes: Vec<Minute>,
    day: bool,
}

impl Report {
    /// The last hour of `log` before `now`, or the last `day`.
    pub fn of(log: &CallLog, day: bool, now: Timestamp) -> io::Result<Report> {
        let span = SignedDuration::from_hours(if day { 24 } else { 1 });
        Ok(Report {
            minutes: log.last(span, now)?,
            day,
        })
    }

    /// The hour in which `minute` ended.
    fn hour(minute: &Minute) -> String {
        Timestamp::from(minute.at)
            .strftime("%d %b %H:00")
            .to_string()
    }
}

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let span = if self.day { "day" } else { "hour" };
        if self.minutes.is_empty() {
            return writeln!(f, "The daemon asked GitHub nothing in the last {span}.");
        }
        let mut payers: BTreeMap<&Payer, Vec<&Minute>> = BTreeMap::new();
        for minute in &self.minutes {
            payers.entry(&minute.payer).or_default().push(minute);
        }
        for (payer, minutes) in payers {
            let sums = Sums::of(minutes.iter().flat_map(|minute| &minute.calls));
            write!(
                f,
                "{payer}, the last {span}: {} calls, {} refused",
                sums.calls(),
                sums.refused()
            )?;
            if let Some(limits) = minutes.iter().rev().find_map(|minute| minute.limits) {
                let used = |limit: Limit| format!("{} of {}", limit.used, limit.limit);
                write!(
                    f,
                    "; GitHub counts {} of GraphQL, {} of REST",
                    used(limits.graphql),
                    used(limits.rest)
                )?;
            }
            writeln!(f)?;
            for (part, routes) in sums.parts() {
                writeln!(f, "  {part}: {routes}")?;
            }
            if self.day {
                // The minutes stand in their order, so those of one hour stand together.
                let hours =
                    minutes.chunk_by(|one, next| Report::hour(one) == Report::hour(next));
                let hours: Vec<String> = hours
                    .map(|hour| {
                        let calls =
                            Sums::of(hour.iter().flat_map(|minute| &minute.calls))
                                .calls();
                        format!("{} {calls}", Report::hour(hour[0]))
                    })
                    .collect();
                writeln!(f, "  by the hour, UTC: {}", hours.join(", "))?;
            }
        }
        Ok(())
    }
}
