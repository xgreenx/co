//! What ends the wait of a commit whose reading was lost: another one of the repository ended well, or the settings changed.

use co_core::{
    IfThere as _,
    Replace as _,
    Sha,
    attached::Sum,
};
use co_sys::OwnFolder as _;
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};
use std::fs;

use super::{
    Shelf,
    ShelfError,
    failed,
    garbled,
};
use crate::{
    Limits,
    NoIndex,
    Note,
    Reading,
};

/// The file that holds it.
const FILE: &str = "mended.json";

/// By what a commit that waits is due.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Conditions {
    /// How much a build may take.
    pub limits: Limits,
    /// When the cause of a lost reading was last seen gone; none where it never was.
    pub mended: Option<Timestamp>,
}

/// The file's content.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Mended {
    /// When a reading last ended well, or the settings changed.
    #[serde(default)]
    at: Option<Timestamp>,
    /// By which the settings are known that held last.
    #[serde(default)]
    settings: Option<Sum>,
}

impl Shelf {
    fn mended(&self) -> Result<Mended, ShelfError> {
        let path = self.folder.join(FILE);
        let Some(text) = fs::read(&path).if_there().map_err(failed(&path))? else {
            return Ok(Mended::default());
        };
        // Without it a lost commit waits for its time.
        Ok(serde_json::from_slice(&text).unwrap_or_else(|error| {
            tracing::warn!(path = %path.display(), %error, "what ends the wait of lost commits counts as none");
            Mended::default()
        }))
    }

    fn keep_mended(&self, mended: &Mended) -> Result<(), ShelfError> {
        self.folder.make_own().map_err(failed(&self.folder))?;
        let path = self.folder.join(FILE);
        let text = serde_json::to_vec(mended).map_err(garbled(&path))?;
        path.replace_with(&text).map_err(failed(&path))
    }

    /// By what its commits are due now.
    pub fn conditions(&self) -> Result<Conditions, ShelfError> {
        Ok(Conditions {
            limits: self.read_by.limits,
            mended: self.mended()?.at,
        })
    }

    /// Keeps that a reading ended well just now: each commit that was lost before is due.
    pub fn ended_well(&self) -> Result<(), ShelfError> {
        self.keep_mended(&Mended {
            at: Some(Timestamp::now()),
            ..self.mended()?
        })
    }

    /// Keeps that the settings are those of `sum` now. Where they were others, each commit that was lost before is due.
    pub fn settings_are(&self, sum: &Sum) -> Result<(), ShelfError> {
        let before = self.mended()?;
        if before.settings.as_ref() == Some(sum) {
            return Ok(());
        }
        let at = match before.settings {
            Some(_) => Some(Timestamp::now()),
            None => before.at,
        };
        self.keep_mended(&Mended {
            at,
            settings: Some(sum.clone()),
        })
    }

    /// Keeps that the reading of `commit`, compared with `base`, was lost for `why`, beside the index that is kept of it, where
    /// there is one. It is due once the cause is gone, and at `again` at the latest, where that is given.
    pub fn keep_lost(
        &self,
        commit: &Sha,
        base: Option<&Sha>,
        (why, again): (NoIndex, Option<Timestamp>),
    ) -> Result<(), ShelfError> {
        let lost = Some(Timestamp::now());
        match self.read(commit)? {
            Some(index) => self.keep_index(&index.waits_on(), base, (again, lost)),
            None => self.write((commit, base), (Reading::None(why), lost), None),
        }
    }

    /// Whether `commit`, or the one that it was compared with, was lost and the cause is gone.
    pub fn is_freed(&self, commit: &Sha) -> Result<bool, ShelfError> {
        let Some(note) = self.note(commit)? else {
            return Ok(false);
        };
        let mended = self.mended()?.at;
        if note.is_freed(mended) {
            return Ok(true);
        }
        let base = note.base.as_ref().map(|base| self.note(base)).transpose()?;
        Ok(base.flatten().is_some_and(|base| base.is_freed(mended)))
    }
}

impl Note {
    /// Whether it waits for a reading that was lost before the cause was `mended`.
    pub(crate) fn is_freed(&self, mended: Option<Timestamp>) -> bool {
        self.reading.waits()
            && self
                .lost
                .zip(mended)
                .is_some_and(|(lost, mended)| lost < mended)
    }
}
