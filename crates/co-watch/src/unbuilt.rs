//! The author of a request whose head does not build hears what the compiler said.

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
    NoIndex,
    Reading,
    Shelf,
    Why,
};
use co_core::{
    Refusal,
    Sha,
};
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
    },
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
}

/// The head of each open request, by its link, whose author heard that it does not build.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UnbuiltTold(pub BTreeMap<String, Sha>);

impl Unbuilt {
    /// What of the head of `request` can't be built, by its own fault; none where that is not known, or where the commit that
    /// it began from can't be built either.
    fn fault(&self, request: &UnderReview) -> Result<Option<String>, Refusal> {
        let shelf = Shelf::of(&self.state, &request.pr.repo);
        let Some(head) = shelf.note(&request.head).map_err(Refusal::of)? else {
            return Ok(None);
        };
        let base = match &head.base {
            Some(base) => shelf.note(base).map_err(Refusal::of)?,
            None => None,
        };
        let Some(Reading::Index { unread: before }) = base.map(|base| base.reading)
        else {
            return Ok(None);
        };
        Ok(match head.reading {
            Reading::None(NoIndex::Never(Why::Hindered(why))) => Some(why),
            Reading::None(_) => None,
            Reading::Index { unread } => {
                let new: Vec<String> = unread
                    .into_iter()
                    .filter(|(part, _)| !before.contains_key(part))
                    .map(|(part, why)| format!("- {part}: {why}"))
                    .collect();
                (!new.is_empty()).then(|| new.join("\n"))
            }
        })
    }
}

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
        let links: BTreeSet<String> =
            open.iter().map(|request| request.pr.to_string()).collect();
        told.0.retain(|link, _| links.contains(link));
        let mut unbuilt = Vec::new();
        for request in open.iter().filter(|one| one.ours && !one.draft) {
            let is_told = told.0.get(&request.pr.to_string()) == Some(&request.head);
            if !is_told && let Some(why) = self.fault(request)? {
                unbuilt.push((request, why));
            }
        }
        if unbuilt.is_empty() {
            return Ok(Vec::new());
        }
        let authors = self.staff.authors()?;
        let mut tells = Vec::new();
        for (request, why) in unbuilt {
            let link = request.pr.to_string();
            if let Some(author) = authors.get(&request.pr) {
                let text = format!(
                    "**{link} does not build whole** with Rust {}, at {}: the lints and the call paths leave out what does not.\n{why}",
                    Compiler::SERVES.version(),
                    request.head
                );
                tells.push(Tell::ask(author.clone(), text, Wake::Now));
            }
            told.0.insert(link, request.head.clone());
        }
        Ok(tells)
    }
}
