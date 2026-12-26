//! The free rows that nobody took minutes after their offer: whoever came to rest since hears of them, and their leads hear
//! why nobody did.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use co_core::{MANAGER, Refusal};
use co_messages::messages::record::Wake;
use co_review::next_piece::OFFERED;
use co_review::untaken::Untaken;
use co_store::roster::Roster;
use co_watch::duty::{Duty, Tell};
use jiff::Timestamp;

use crate::cmd::offer::LiveOffers;

/// How the message to a lead begins; how long the rows were free follows.
pub const NOBODY_TOOK: &str = "Nobody took these free rows ";

/// The duty over the rows that members heard of and nobody took.
pub struct LeftFree {
    /// Who hears of a free row.
    pub offers: LiveOffers,
    /// When the next rows come up, as the last pass saw them.
    pub next: Option<Timestamp>,
}

impl LeftFree {
    /// `one` for its lead: who heard of it, and what each said.
    fn line(one: &Untaken, roster: &Roster) -> String {
        let name = |member: &String| one.task.name_of(member, roster).to_owned();
        let said = one.heard.iter().filter_map(|(member, why)| {
            let why = why.as_ref()?;
            Some(format!("{}: {why}", name(member)))
        });
        let silent = one.heard.iter().filter(|(_, why)| why.is_none());
        let silent: Vec<String> = silent.map(|(member, _)| name(member)).collect();
        let silent = (!silent.is_empty()).then(|| format!("no reason from {}", silent.join(", ")));
        let all: Vec<String> = said.chain(silent).collect();
        format!("- {} `{}`: {}", one.task.id, one.row.id(), all.join("; "))
    }
}

impl Duty for LeftFree {
    const NAME: &'static str = "left-free";
    /// The rows whose leads heard, each behind its task and with when its offer began.
    type Told = BTreeSet<(String, String, Timestamp)>;
    type Error = Refusal;

    /// No offer comes up unseen: one made after a pass is due [`OFFERED`] later, when the next pass has run.
    fn every(&self, now: Timestamp) -> Duration {
        let next = self.next.map_or(OFFERED, |next| next.duration_since(now).min(OFFERED));
        next.try_into().unwrap_or_default()
    }

    fn pass(&mut self, told: &mut Self::Told, now: Timestamp) -> Result<Vec<Tell>, Refusal> {
        // A pass that fails names no moment, or the next one would run at once.
        self.next = None;
        let roster = self.offers.store.reading().roster()?;
        let all = self
            .offers
            .looks
            .company(&self.offers.looks.settings())
            .untaken(&roster)?;
        let (due, waits): (Vec<Untaken>, Vec<Untaken>) = all.into_iter().partition(|one| one.due() <= now);
        self.next = waits.iter().map(Untaken::due).min();
        let mut tells = self.offers.to_others(&due)?;
        let key = |one: &Untaken| (one.task.id.clone(), one.row.id().to_owned(), one.since);
        let mut lists: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        for one in due.iter().filter(|one| !told.contains(&key(one))) {
            let lead = one.task.standing_lead(&roster).unwrap_or(MANAGER);
            lists.entry(lead).or_default().push(LeftFree::line(one, &roster));
        }
        tells.extend(lists.into_iter().map(|(lead, rows)| {
            let text = format!(
                "{NOBODY_TOOK}in the {} minutes after their offer. Change what keeps members from \
                 them.\n{}",
                OFFERED.as_mins(),
                rows.join("\n")
            );
            Tell::notice(lead, text, Wake::Now)
        }));
        *told = due.iter().map(key).collect();
        Ok(tells)
    }
}
