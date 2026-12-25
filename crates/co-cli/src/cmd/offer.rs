//! Which members an offer of a free plan row reaches, for the command that frees one and for the daemon.

use std::collections::BTreeSet;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use co_core::{Build, CompanySession, DecisionId, Refusal};
use co_ledger::LogError;
use co_ledger::decisions::Ledger;
use co_messages::messages::record::Wake;
use co_review::company::Company;
use co_review::plan::Freed;
use co_staff::card::RECENT_ASK;
use co_store::Row;
use co_store::called::{self, called};
use co_store::roster::{Member, Roster};
use co_store::store::{ReadStore, Store};
use co_store::task::Task;
use co_watch::duty::Tell;
use co_watch::resolved::Offering;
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
/// as written.
pub struct Offered<'a> {
    /// The row's task.
    pub task: &'a str,
    /// The row, and who takes it.
    pub freed: &'a Freed,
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
        write!(
            f,
            "{task} row {} is free for a {}: run `{} take {task} {}`.\n{}",
            row.id(),
            called(&self.freed.free_for),
            self.co.display(),
            row.id(),
            called::row(&row.line)
        )
    }
}

/// The members with no row to work on now, whom no person stopped.
pub struct Idle<'m> {
    busy: BTreeSet<String>,
    cuts: Box<dyn Cuts + 'm>,
}

impl<'m> Idle<'m> {
    /// Those of `roster` by the open tasks of `co` and the cuts that `machine` reads.
    pub fn of<S: AsRef<ReadStore>>(
        co: &Company<'_, S>,
        roster: &Roster,
        machine: &'m Machine,
    ) -> Result<Idle<'m>, Refusal> {
        Ok(Idle {
            busy: co.busy(roster)?,
            cuts: machine.cuts(),
        })
    }

    /// Whether an offer reaches `member`.
    pub fn hears(&self, member: &Member) -> bool {
        let running = |session: CompanySession| !self.cuts.cut(&session);
        !self.busy.contains(&member.session) && member.session.parse().is_ok_and(running)
    }
}

/// The daemon's offers of the rows that wait no more.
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
    fn offers(&self, task: &Task, row: &Row) -> Result<Vec<Tell>, Refusal> {
        let store = self.store.reading();
        let roster = Roster::of(&**store)?;
        let asked = store.recent_asks(Timestamp::now()).unwrap_or_else(|error| {
            tracing::warn!(%error, "co daemon: an offer carries no mark of the owner's asks");
            BTreeSet::new()
        });
        let Some(freed) = Freed::of(row.clone(), task, &roster, &asked, &self.build.limits()?) else {
            return Ok(Vec::new());
        };
        let company = self.looks.company();
        let idle = Idle::of(&company, &roster, &self.machine)?;
        let text = Offered {
            task: &task.id,
            freed: &freed,
            co: &self.co,
        }
        .to_string();
        let takers = freed.takers.iter().flatten().filter(|member| idle.hears(member));
        Ok(takers
            .map(|member| Tell::notice(&member.session, text.clone(), Wake::Now))
            .collect())
    }
}
