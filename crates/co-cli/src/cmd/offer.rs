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
use co_review::passed_on::PassedOn;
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
    /// The small free rows that a take gives with it.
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
        let beside = self.beside.iter().map(|row| format!("`{}`", row.id()));
        write!(
            f,
            "\nThe take gives you these small ones for the same pull request too, {} points in all: {}.",
            points.map(|points| u32::from(u8::from(points))).sum::<u32>(),
            beside.collect::<Vec<_>>().join(", ")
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
        let mut company = self.looks.company();
        let mut round = Round {
            idle: Idle::of(&company, &roster, &self.machine)?,
            last: company.last_heard(&roster)?,
            told: BTreeSet::new(),
            given: BTreeSet::new(),
        };
        let freed = |one: &Vacancy<'_>| Freed::of(one.row.clone(), one.task, &roster, &asked, &limits);
        let mut offers: Vec<(usize, Option<Freed>)> = rows.iter().map(freed).enumerate().collect();
        // Fewer members may rest than rows are free: those the owner asked for lately go out first.
        offers.sort_by_key(|(_, freed)| freed.as_ref().is_none_or(|freed| freed.asks.is_empty()));
        let offer = |(at, freed): (usize, Option<Freed>)| {
            let offer = match (rows.get(at), freed) {
                (Some(one), Some(freed)) => self.offer(one, &freed, &mut round, &mut company),
                _ => Offer::Nobody(None),
            };
            (at, offer)
        };
        let offers: BTreeMap<usize, Offer> = offers.into_iter().map(offer).collect();
        Ok(offers.into_values().collect())
    }
}

/// The offers that go out together.
struct Round<'m> {
    /// Who hears an offer.
    idle: Idle<'m>,
    /// When each member last heard of a piece, by its session.
    last: BTreeMap<String, Timestamp>,
    /// The sessions of the members who hear of a row in this round.
    told: BTreeSet<String>,
    /// The rows that went out beside another, each behind the id of its task.
    given: BTreeSet<(String, String)>,
}

impl Round<'_> {
    /// Whether `member` can hear of `one` in this round.
    fn hears(&self, member: &Member, one: &Vacancy<'_>) -> bool {
        let heard = self.told.contains(&member.session) || one.heard.contains(&member.session);
        !heard && self.idle.hears(member, one.row)
    }
}

impl LiveOffers {
    /// What the next members hear as `member`'s turn is over: the free rows it heard of last and did not take.
    pub fn pass_on(&self, member: &Member, roster: &Roster) -> Result<Vec<Tell>, Refusal> {
        self.to_next(&self.looks.company().passed_on(member, roster)?)
    }

    /// What the next members hear at `now` of the free rows that nobody took minutes after the last one heard of them, and
    /// when the next such rows come up.
    pub fn overdue(&self, now: Timestamp) -> Result<(Vec<Tell>, Option<Timestamp>), Refusal> {
        let roster = Roster::of(&**self.store.reading())?;
        let (over, next) = self.looks.company().overdue(&roster, now)?;
        Ok((self.to_next(&over)?, next))
    }

    /// The offers of `passed`, each to a member who did not hear of it today.
    fn to_next(&self, passed: &[PassedOn]) -> Result<Vec<Tell>, Refusal> {
        let rows: Vec<Vacancy<'_>> = passed
            .iter()
            .map(|passed| Vacancy {
                task: &passed.task,
                row: &passed.row,
                had: None,
                heard: passed.heard.clone(),
            })
            .collect();
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        // A lead heard of a row that nobody can take when it came free.
        let told = self.offers(&rows)?.into_iter().filter_map(|offer| match offer {
            Offer::Told(tells) => Some(tells),
            Offer::Nobody(_) => None,
        });
        Ok(told.flatten().collect())
    }

    /// The offer of `one` to the one of its takers in `round` who heard of a piece the longest ago.
    fn offer(&self, one: &Vacancy<'_>, freed: &Freed, round: &mut Round<'_>, company: &mut Company<'_>) -> Offer {
        let key = |row: &Row| (one.task.id.clone(), row.id().to_owned());
        if round.given.contains(&key(one.row)) {
            return Offer::Told(Vec::new());
        }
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
        let resting = others.into_iter().filter(|member| round.hears(member, one));
        let turn = |member: &&Member| (Some(member.name.as_str()) != left, round.last.get(&member.session));
        let Some(taker) = resting.min_by_key(turn) else {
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
        let group: Vec<&Row> = [one.row].into_iter().chain(&beside).collect();
        if let Err(error) = company.offered(taker, &one.task.id, &group) {
            tracing::warn!(%error, "co daemon: an offer is not recorded, so its member may hear of it again");
        }
        round.told.insert(taker.session.clone());
        round.given.extend(beside.iter().map(key));
        let text = Offered {
            task: &one.task.id,
            freed,
            orbit: one.task.row_place(one.row).map(|place| place.orbit),
            beside: &beside,
            co: &self.co,
        }
        .to_string();
        Offer::Told(vec![Tell::notice(&taker.session, text, Wake::Now)])
    }
}
