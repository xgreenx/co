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
    Conditions,
    Index,
    Lost,
    NoIndex,
    Reading,
};

/// The file that holds it.
const FILE: &str = "mended.json";

/// How a try is kept that was lost.
#[derive(Clone, Copy, Debug)]
pub struct Loss {
    /// That it was.
    pub(super) lost: Lost,
    /// How many tries are counted with it.
    pub(super) tries: u32,
    /// When the next one comes at the latest; none where the commit is given up.
    pub again: Option<Timestamp>,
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

    /// How one more try at `commit` is kept that was lost at `now`. One that came before its time leaves that as it is and is not
    /// counted among the [`TRIES`](super::TRIES), so that a machine which fails on and off uses up none of them.
    pub fn loss(&self, commit: &Sha, now: Timestamp) -> Result<Loss, ShelfError> {
        let before = self.note(commit)?;
        let early = before.as_ref().and_then(|note| note.lost);
        let early = early.map_or(0, |lost| lost.early);
        let at = Timestamp::now();
        if let Some(note) = before.filter(|note| note.lost.is_some())
            && note.reading.again().is_none_or(|again| again > now)
        {
            return Ok(Loss {
                lost: Lost {
                    at,
                    early: early.saturating_add(1),
                },
                tries: note.tries,
                again: note.reading.again(),
            });
        }
        Ok(Loss {
            lost: Lost { at, early },
            tries: self.tries(commit)?.saturating_add(1),
            again: self.next_try(commit, now)?,
        })
    }

    /// Keeps that the reading of `commit`, compared with `base`, was lost for `why`, beside the index that is kept of it, where
    /// there is one.
    pub fn keep_lost(
        &self,
        (commit, base): (&Sha, Option<&Sha>),
        why: NoIndex,
        loss: Loss,
    ) -> Result<(), ShelfError> {
        match self.read(commit)? {
            Some(index) => self.keep_part(&index.waits_on(), base, loss),
            None => self.write((commit, base), (Reading::None(why), Some(loss)), None),
        }
    }

    /// Keeps `index`, compared with `base`, of which a part was lost.
    pub fn keep_part(
        &self,
        index: &Index,
        base: Option<&Sha>,
        loss: Loss,
    ) -> Result<(), ShelfError> {
        self.keep_index(index, base, (loss.again, Some(loss)))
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
