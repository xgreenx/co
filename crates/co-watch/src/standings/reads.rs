//! Whether GitHub's answers on the open requests read, as a duty tells what it tried: one that does not read, such as the
//! time of a merge, is a failure that stands until a look is told everything, and a list of the open requests one that
//! stands until that list reads.

use std::{
    collections::BTreeSet,
    convert::Infallible,
    io,
    mem,
    sync::Arc,
    time::Duration,
};

use co_core::TEAM_LEAD;
use co_messages::messages::room::Part;
use jiff::Timestamp;

use super::OpenRequests;
use crate::{
    duty::{
        Duty,
        News,
        Tell,
        news::CountNews,
    },
    tried::{
        PATIENCE,
        Tried,
        TryKey,
    },
};

/// The duty: after each look at GitHub, whether it was told how the open requests stand, and which are open.
pub struct RequestReads {
    /// The open requests, as the last look left them.
    pub requests: Arc<OpenRequests>,
    /// What came of that look and of the last lists. A list that is asked for no longer stays here as one that works.
    pub tried: Vec<Tried>,
}

impl Duty for RequestReads {
    /// A look may come each few seconds, and what fails is told after an hour.
    const REST: Duration = Duration::from_secs(60);
    const NAME: &'static str = "request-reads";
    const EVERY: Duration = Duration::from_secs(60 * 60);
    /// It tells nobody.
    const WAITS: bool = false;
    type Told = ();
    type Error = Infallible;

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        let looks = CountNews::since(None, &self.requests.room, |room, _| {
            room.moves(Part::Looks)
        });
        Ok(Some(Box::new(looks)))
    }

    fn pass(&mut self, (): &mut (), _: Timestamp) -> Result<Vec<Tell>, Infallible> {
        let told = self.requests.told();
        // Before the first look nothing was tried.
        let looked = told.at().map(|_| Tried {
            key: TryKey::only("requests"),
            what: "the read of how the open requests stand".to_owned(),
            to: TEAM_LEAD.to_owned(),
            patience: PATIENCE,
            failed: told.fault.clone(),
        });
        let listed = told.listed.reads().map(|(name, fault)| Tried {
            what: format!("what GitHub lists of {name}"),
            key: TryKey::of("list", name),
            to: TEAM_LEAD.to_owned(),
            patience: PATIENCE,
            failed: fault.map(str::to_owned),
        });
        let mut tried: Vec<Tried> = looked.into_iter().chain(listed).collect();
        let asked: BTreeSet<TryKey> = tried.iter().map(|one| one.key.clone()).collect();
        let left = mem::take(&mut self.tried).into_iter();
        // At each pass, not at the first alone: a turn may not save that it works.
        tried.extend(
            left.filter(|one| !asked.contains(&one.key))
                .map(|one| Tried {
                    failed: None,
                    ..one
                }),
        );
        self.tried = tried;
        Ok(Vec::new())
    }

    fn tried(&self) -> &[Tried] {
        &self.tried
    }
}
