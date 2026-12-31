//! What the watcher told each member, as its own log holds it: a text reaches a member once, across the daemon's
//! restarts too.

use crate::hook::notices::Notify;
use co_github::Note;
use co_messages::{
    messages::record::Wake,
    msg::acted::Named,
};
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
        self.holds_on(member, &Named::in_text(text), text)
    }

    /// The same of a text about what `on` names.
    fn holds_on(
        &mut self,
        member: &str,
        on: &BTreeSet<Named>,
        text: &str,
    ) -> Result<bool, Untold> {
        let Some(to) = self.told()?.get(text) else {
            return Ok(false);
        };
        if to.contains(member) {
            return Ok(true);
        }
        // Where it would go now, at a piece or to a lead, it is already.
        let to = to.clone();
        Ok(!to.is_disjoint(&self.places(member, on)?))
    }

    /// Those of `notes` on what `on` names whose words `member` was not told, each by its heading. Untold when the log did not read.
    pub(crate) fn lacks(
        &mut self,
        member: &str,
        on: &BTreeSet<Named>,
        notes: &[Note],
    ) -> Result<Vec<Note>, Untold> {
        let mut places = self.places(member, on)?;
        places.insert(member.to_owned());
        let told = self.told()?;
        let has = |note: &Note| {
            let heading = note.heading();
            told.iter()
                .any(|(text, to)| !to.is_disjoint(&places) && text.contains(&heading))
        };
        Ok(notes.iter().filter(|note| !has(note)).cloned().collect())
    }

    /// Where a text for `member` about what `on` names would go now. Untold when that did not read.
    fn places(
        &self,
        member: &str,
        on: &BTreeSet<Named>,
    ) -> Result<HashSet<String>, Untold> {
        self.notify.places(member, on).map_err(|e| {
            tracing::warn!(%member, error = %e, "co watch.github: where a notice goes was not read");
            Untold
        })
    }

    /// Whether a text for `action` about what `on` names would lie there now, where somebody reads. Untold when that did not read.
    pub(crate) fn lies_at(
        &self,
        action: &Action,
        on: &BTreeSet<Named>,
    ) -> Result<bool, Untold> {
        let action = action.to_string();
        Ok(self.places(&action, on)?.contains(&action))
    }

    /// Whether anybody would read `text` for `member`: nobody reads what is for one who left the staff. Untold when that did not
    /// read.
    pub(crate) fn reaches(&self, member: &str, text: &str) -> Result<bool, Untold> {
        Ok(!self.places(member, &Named::in_text(text))?.is_empty())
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

    /// Tells `member` `text`, which reaches its session as `wake` says, unless it was told: at the piece of theirs that the
    /// text names. Untold when the log did not read or take it.
    pub(crate) fn once(
        &mut self,
        member: &str,
        text: &str,
        wake: Wake,
    ) -> Result<(), Untold> {
        self.once_on(member, &Named::in_text(text), text, wake)
    }

    /// The same of a text about what `on` names, whatever else it names beside.
    pub(crate) fn once_on(
        &mut self,
        member: &str,
        on: &BTreeSet<Named>,
        text: &str,
        wake: Wake,
    ) -> Result<(), Untold> {
        if self.holds_on(member, on, text)? {
            return Ok(());
        }
        self.notify.notify((member, on), text, wake).map_err(|e| {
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
