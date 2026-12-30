//! What the watcher told each member, as its own log holds it: a text reaches a member once, across the daemon's
//! restarts too.

use crate::hook::notices::Notify;
use co_messages::messages::record::Wake;
use co_store::action::Action;
use std::{
    collections::{
        BTreeSet,
        HashMap,
        HashSet,
    },
    sync::Arc,
};

/// News left untold because a read or a notice failed; its warning is logged where it failed.
#[derive(Debug)]
pub(crate) struct Untold;

/// Where the watcher's notices go, and the members each text was told to: those its log held when first looked at, and
/// those told since.
pub(crate) struct Logged {
    notify: Arc<dyn Notify>,
    told: Option<HashMap<String, HashSet<String>>>,
}

impl Logged {
    /// The log `notify` writes, not yet read.
    pub(crate) fn of(notify: Arc<dyn Notify>) -> Logged {
        Logged { notify, told: None }
    }

    /// The members each text was told to; the first look reads the log.
    fn told(&mut self) -> Result<&mut HashMap<String, HashSet<String>>, Untold> {
        match &mut self.told {
            Some(told) => Ok(told),
            none => Ok(none.insert(self.notify.told().map_err(|e| {
                tracing::warn!(error = %e, "co watch.github: the notices told were not read");
                Untold
            })?)),
        }
    }

    /// Whether `member` was told `text`. Untold when the log did not read.
    pub(crate) fn holds(&mut self, member: &str, text: &str) -> Result<bool, Untold> {
        // One that lies at a piece went to whoever had that.
        let is_to = |to: &String| to == member || Action::is_named(to);
        let told = self.told()?.get(text);
        Ok(told.is_some_and(|to| to.iter().any(is_to)))
    }

    /// Whether any member was told a text that opens with `opening`. Untold when the log did not read.
    pub(crate) fn opened(&mut self, opening: &str) -> Result<bool, Untold> {
        Ok(self.told()?.keys().any(|text| text.starts_with(opening)))
    }

    /// The members told a text that opens with `opening`. Untold when the log did not read.
    pub(crate) fn told_opening(
        &mut self,
        opening: &str,
    ) -> Result<BTreeSet<String>, Untold> {
        let told = self
            .told()?
            .iter()
            .filter(|(text, _)| text.starts_with(opening));
        Ok(told.flat_map(|(_, to)| to.iter().cloned()).collect())
    }

    /// Tells `member` `text`, which reaches its session as `wake` says, unless it was told. Untold when the log did
    /// not read or take it.
    pub(crate) fn once(
        &mut self,
        member: &str,
        text: &str,
        wake: Wake,
    ) -> Result<(), Untold> {
        if self.holds(member, text)? {
            return Ok(());
        }
        self.notify.notify(member, text, wake).map_err(|e| {
            tracing::warn!(%member, error = %e, "co watch.github: a notice was not logged");
            Untold
        })?;
        self.note(member, text.to_owned())
    }

    /// Notes that `to` was told `text`, logged past this log's own notices. Untold when the log did not read.
    pub(crate) fn note(&mut self, to: &str, text: String) -> Result<(), Untold> {
        self.told()?.entry(text).or_default().insert(to.to_owned());
        Ok(())
    }
}
