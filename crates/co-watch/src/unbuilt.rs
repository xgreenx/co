//! The author of a request whose head does not build hears what the compiler said, where no lint tells it.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    path::PathBuf,
    sync::Arc,
    time::Duration,
};

use co_callers::{
    Compiler,
    Shelf,
};
use co_core::{
    Refusal,
    Sha,
    UnreadFiles,
};
use co_lints::Gap;
use co_messages::{
    members::KeptStaff,
    messages::record::Wake,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    authors::Authors as _,
    callersindex::{
        Reviewed,
        UnderReview,
    },
    duty::{
        Duty,
        PassError,
        Tell,
        To,
    },
    lints::HeadLooks,
};

/// How often the kept reasons are looked at: that asks nobody anything.
const EVERY: Duration = Duration::from_secs(60);

/// The duty.
pub struct Unbuilt {
    /// The folder below which the indexes are kept, and why a head has none.
    pub state: PathBuf,
    /// Tells the requests under review.
    pub reviewed: Arc<dyn Reviewed>,
    /// The tasks, which name the authors.
    pub staff: Arc<KeptStaff>,
    /// What the lints said of each head: where its fault keeps one from a changed file, their own duty tells the author.
    pub looks: HeadLooks,
}

/// The head of each open request, by its link, whose author heard that it does not build.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnbuiltTold(pub BTreeMap<String, Sha>);

impl Duty for Unbuilt {
    const NAME: &'static str = "unbuilt";
    const EVERY: Duration = EVERY;
    const PAUSE: Duration = EVERY;
    type Told = UnbuiltTold;
    type Error = PassError;

    /// A draft is passed over until it is ready.
    fn pass(
        &mut self,
        told: &mut UnbuiltTold,
        _: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let repos = self.reviewed.repositories();
        let known: Option<Vec<Vec<UnderReview>>> = repos
            .iter()
            .map(|repo| self.reviewed.under_review(repo))
            .collect();
        let Some(open) = known.filter(|_| !repos.is_empty()) else {
            return Ok(Vec::new());
        };
        let open: Vec<UnderReview> = open.into_iter().flatten().collect();
        let links: BTreeSet<String> = open
            .iter()
            .map(|request| request.name.to_string())
            .collect();
        told.0.retain(|link, _| links.contains(link));
        let mut unbuilt = Vec::new();
        for request in open.iter().filter(|one| one.ours && !one.draft) {
            let is_told = told.0.get(&request.name.to_string()) == Some(&request.head);
            let fault = || {
                let shelf = Shelf::of(&self.state, request.name.repo());
                shelf.fault(&request.head, None).map_err(Refusal::of)
            };
            let by_lints = || {
                let stop = self.looks.stops(
                    &request.name.change(),
                    &request.head,
                    &UnreadFiles::default(),
                );
                matches!(stop, Some(Gap::Author(_) | Gap::NotYet(_)))
            };
            if !is_told
                && !by_lints()
                && let Some(why) = fault()?
            {
                unbuilt.push((request, why));
            }
        }
        if unbuilt.is_empty() {
            return Ok(Vec::new());
        }
        let authors = self.staff.authors()?;
        let mut tells = Vec::new();
        for (request, why) in unbuilt {
            let link = request.name.to_string();
            if let Some(author) = authors.get(&request.name.change()) {
                let text = format!(
                    "**{link} does not build whole** with Rust {}, at {}: the lints and the call paths leave out what does not.\n{why}",
                    Compiler::SERVES.version(),
                    request.head
                );
                let to = To::piece(&author.session, [request.name.change()]);
                tells.push(Tell::act(to, text, Wake::Now));
            }
            told.0.insert(link, request.head.clone());
        }
        Ok(tells)
    }
}
