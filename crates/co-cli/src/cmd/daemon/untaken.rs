//! The free rows that nobody took minutes after their offer: the next members at rest hear of them, and their leads hear
//! why nobody did once none is left.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    time::Duration,
};

use co_core::{
    MANAGER,
    Refusal,
};
use co_messages::messages::record::Wake;
use co_review::{
    next_piece::OFFERED,
    untaken::Untaken,
};
use co_store::roster::Roster;
use co_watch::{
    duty::{
        Duty,
        Tell,
    },
    resolved::{
        Offer,
        Offering as _,
    },
};
use jiff::Timestamp;

use crate::cmd::offer::LiveOffers;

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
        let silent =
            (!silent.is_empty()).then(|| format!("no reason from {}", silent.join(", ")));
        let all: Vec<String> = said.chain(silent).collect();
        format!("- {} `{}`: {}", one.task.id, one.row.id(), all.join("; "))
    }
}

impl Duty for LeftFree {
    const NAME: &'static str = "left-free";
    const EVERY: Duration = OFFERED.unsigned_abs();
    /// The rows whose leads heard, each behind its task and with when its offer began.
    type Told = BTreeSet<(String, String, Timestamp)>;
    type Error = Refusal;

    /// No offer comes up unseen: one made after a pass is due [`OFFERED`] later, when the next pass has run.
    fn next(&self, _: Timestamp) -> Option<Timestamp> {
        self.next
    }

    fn posted(&mut self, tells: &[&Tell]) {
        self.offers.heard(tells);
    }

    fn pass(
        &mut self,
        told: &mut Self::Told,
        now: Timestamp,
    ) -> Result<Vec<Tell>, Refusal> {
        let roster = self.offers.store.reading().roster()?;
        let all = self
            .offers
            .looks
            .company(&self.offers.looks.settings())
            .untaken(&roster)?;
        let (due, waits): (Vec<Untaken>, Vec<Untaken>) =
            all.into_iter().partition(|one| one.due() <= now);
        self.next = waits.iter().map(Untaken::due).min();
        let others = self.offers.to_others(&due)?;
        let key =
            |one: &Untaken| (one.task.id.clone(), one.row.id().to_owned(), one.since);
        let gone = roster.gone(&self.offers.looks.settings().limits);
        let mut lists: BTreeMap<&str, Vec<String>> = BTreeMap::new();
        let mut heard: Self::Told = due.iter().chain(&waits).map(key).collect();
        heard.retain(|key| told.contains(key));
        let mut tells = Vec::new();
        for (one, offer) in due.iter().zip(others) {
            match offer {
                Offer::Told(offered) => {
                    tells.extend(offered);
                    continue;
                }
                // Somebody is left who hears of it at a later pass, or as its turn ends.
                Offer::Later | Offer::Beside => continue,
                Offer::Exhausted | Offer::Nobody(_) => {}
            }
            if !heard.insert(key(one)) {
                continue;
            }
            let lead = one.task.lead(&gone).unwrap_or(MANAGER);
            lists
                .entry(lead)
                .or_default()
                .push(LeftFree::line(one, &roster));
        }
        tells.extend(lists.into_iter().map(|(lead, rows)| {
            let text = format!(
                "Nobody took these free rows in the {} minutes after the last member at rest heard of them. Change what keeps members \
                 from them.\n{}",
                OFFERED.as_mins(),
                rows.join("\n")
            );
            Tell::notice(lead, text, Wake::Now)
        }));
        *told = heard;
        Ok(tells)
    }
}
