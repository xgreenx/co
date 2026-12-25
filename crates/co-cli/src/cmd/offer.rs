//! Which members the daemon's offer of a free plan row reaches.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use co_core::{Build, CompanySession, DecisionId, Orbit, Presence, Refusal};
use co_ledger::LogError;
use co_ledger::decisions::Ledger;
use co_messages::messages::record::Wake;
use co_review::allowance::InWork;
use co_review::company::Company;
use co_review::free::FreeRow;
use co_review::plan::Freed;
use co_staff::card::RECENT_ASK;
use co_store::Row;
use co_store::called::{self, called};
use co_store::roster::{Member, Roster};
use co_store::store::{ReadStore, Store};
use co_watch::duty::Tell;
use co_watch::resolved::{Offer, Offering, Vacancy};
use co_watch::ring::{Cuts, Processes as _};
use jiff::{SignedDuration, Timestamp};

use super::daemon::pressing::LiveLooks;
use super::msg::ring::Machine;

/// How long a decision the owner took marks the offers of the rows citing it as a recent ask.
const ASKED: SignedDuration = SignedDuration::from_hours(24);

/// The owner's recent asks, by the store that records them.
pub trait RecentAsks {
    /// The decisions the owner took in the last [`ASKED`] before `now`, with those they replaced.
    fn recent_asks(&self, now: Timestamp) -> Result<BTreeSet<DecisionId>, LogError>;
}

impl RecentAsks for ReadStore {
    fn recent_asks(&self, now: Timestamp) -> Result<BTreeSet<DecisionId>, LogError> {
        Ok(Ledger::of(self)?.said_between(now.checked_sub(ASKED).unwrap_or(Timestamp::MIN), now))
    }
}

/// The offer of a freed row: the owner's recent asks it cites, then the row, its role and its take line, then the row
/// as written, then the small rows for the same pull request.
pub struct Offered<'a> {
    /// The row's task.
    pub task: &'a str,
    /// The row, and who takes it.
    pub freed: &'a Freed,
    /// The orbit the row was placed on; none where nobody placed it.
    pub orbit: Option<Orbit>,
    /// The small free rows that fit in one pull request with it.
    pub beside: &'a [Row],
    /// The `co` a take line names.
    pub co: &'a Path,
}

impl fmt::Display for Offered<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (task, row) = (self.task, &self.freed.row);
        if !self.freed.asks.is_empty() {
            let asks: Vec<String> = self.freed.asks.iter().map(ToString::to_string).collect();
            write!(f, "{RECENT_ASK} ({}): ", asks.join(", "))?;
        }
        let orbit = self.orbit.map(|orbit| format!(", wanted {orbit}")).unwrap_or_default();
        write!(
            f,
            "{task} row {} is free for a {}{orbit}: run `{} take {task} {}`.\n{}",
            row.id(),
            called(&self.freed.free_for),
            self.co.display(),
            row.id(),
            called::row(&row.line)
        )?;
        if self.beside.is_empty() {
            return Ok(());
        }
        let points = [row].into_iter().chain(self.beside).filter_map(|row| row.points);
        let takes = self
            .beside
            .iter()
            .map(|row| format!("`{} take {task} {}`", self.co.display(), row.id()));
        write!(
            f,
            "\nSmall free rows for the same pull request, {} points with this one: {}.",
            points.map(|points| u32::from(u8::from(points))).sum::<u32>(),
            takes.collect::<Vec<_>>().join(", ")
        )
    }
}

/// The members that no person stopped and that have no row to work on now, or rest between two turns: what such a member
/// has open waits for somebody else. One hears a row that fits what it has in work, and one whose session is down with a row
/// to work on hears nothing, nor does one that has to begin an empty conversation first.
pub struct Idle<'m> {
    /// What those have in work who have some.
    in_work: BTreeMap<String, InWork>,
    /// The sessions of those at work, and of those that begin an empty conversation first.
    busy: BTreeSet<String>,
    cuts: Box<dyn Cuts + 'm>,
}

impl<'m> Idle<'m> {
    /// Those of `roster` by the open tasks of `co`, and by the sessions and the cuts that `machine` reads. Where the
    /// sessions do not read, each member with a row to work on counts as at work.
    pub fn of<S: AsRef<ReadStore>>(
        co: &Company<'_, S>,
        roster: &Roster,
        machine: &'m Machine,
    ) -> Result<Idle<'m>, Refusal> {
        let in_work = co.busy(roster)?;
        let mut busy: BTreeSet<String> = in_work.keys().cloned().collect();
        if !busy.is_empty() {
            match machine.records() {
                Ok(sessions) => busy.retain(|member| {
                    let state = machine.presence(member, &sessions);
                    !matches!(state, Presence::Idle | Presence::Headless)
                }),
                Err(error) => tracing::warn!(%error, "the offers count each member with an open row as at work"),
            }
        }
        busy.extend(co.awaiting_fresh(roster)?.into_keys());
        Ok(Idle {
            in_work,
            busy,
            cuts: machine.cuts(),
        })
    }

    /// Whether an offer of `row` reaches `member`.
    pub fn hears(&self, member: &Member, row: &Row) -> bool {
        let running = |session: CompanySession| !self.cuts.cut(&session);
        let fits = self
            .in_work
            .get(&member.session)
            .is_none_or(|in_work| in_work.fits(row));
        fits && !self.busy.contains(&member.session) && member.session.parse().is_ok_and(running)
    }
}

/// The daemon's offers of the rows that somebody can take now.
pub struct LiveOffers {
    /// The company over the daemon's mailroom.
    pub looks: LiveLooks,
    /// The company's build folder, for its members' limits.
    pub build: Build,
    /// The tasks, the decisions and the roster.
    pub store: Arc<Store>,
    /// The sessions of this computer.
    pub machine: Machine,
    /// The `co` a take line names.
    pub co: PathBuf,
}

impl Offering for LiveOffers {
    fn offers(&self, rows: &[Vacancy<'_>]) -> Result<Vec<Offer>, Refusal> {
        let store = self.store.reading();
        let roster = Roster::of(&**store)?;
        let asked = store.recent_asks(Timestamp::now()).unwrap_or_else(|error| {
            tracing::warn!(%error, "co daemon: an offer carries no mark of the owner's asks");
            BTreeSet::new()
        });
        let limits = self.build.limits()?;
        let company = self.looks.company();
        let idle = Idle::of(&company, &roster, &self.machine)?;
        let freed = |one: &Vacancy<'_>| Freed::of(one.row.clone(), one.task, &roster, &asked, &limits);
        let offer = |one| freed(one).map_or(Offer::Nobody(None), |freed| self.offer(one, &freed, &idle, &company));
        Ok(rows.iter().map(offer).collect())
    }
}

impl LiveOffers {
    /// The offer of `one` to those of its takers that `idle` lets hear it.
    fn offer(&self, one: &Vacancy<'_>, freed: &Freed, idle: &Idle<'_>, company: &Company<'_>) -> Offer {
        let takers = match &freed.takers {
            Err(why) => return Offer::Nobody(Some(format!("`co take` refuses it to anyone: {why}"))),
            Ok(takers) if takers.is_empty() => {
                let over: Vec<String> = freed.passed_over.iter().map(ToString::to_string).collect();
                return Offer::Nobody((!over.is_empty()).then(|| format!("It passes over {}.", over.join("; "))));
            }
            Ok(takers) => takers,
        };
        // Whoever let the row go goes on with it first, while they can: the others find it free in `co take`. One who
        // had it and did not let it go lost it to a lead, who meant it for somebody else.
        let left = one.task.row_lefts.get(one.row.id()).map(|left| left.name.as_str());
        let lost = one.had.filter(|had| left != Some(*had));
        let others: Vec<&Member> = takers
            .iter()
            .filter(|member| Some(member.name.as_str()) != lost)
            .collect();
        if let ([], Some(lost)) = (&others[..], lost) {
            return Offer::Nobody(Some(format!("Only {lost} could, from whom it was taken.")));
        }
        let resting: Vec<&Member> = others
            .into_iter()
            .filter(|member| idle.hears(member, one.row))
            .collect();
        let first: Vec<&Member> = resting
            .iter()
            .copied()
            .filter(|member| Some(member.name.as_str()) == left)
            .collect();
        let hearing = if first.is_empty() { resting } else { first };
        let Some(taker) = hearing.first() else {
            return Offer::Told(Vec::new());
        };
        let first = FreeRow {
            task: one.task.id.clone(),
            row: one.row.clone(),
        };
        let beside = company.small_rows_with(taker, &first).unwrap_or_else(|error| {
            tracing::warn!(%error, "co daemon: an offer names no small rows beside it");
            Vec::new()
        });
        let text = Offered {
            task: &one.task.id,
            freed,
            orbit: one.task.row_place(one.row).map(|place| place.orbit),
            beside: &beside,
            co: &self.co,
        }
        .to_string();
        let tell = |member: &Member| Tell::notice(&member.session, text.clone(), Wake::Now);
        Offer::Told(hearing.into_iter().map(tell).collect())
    }
}
