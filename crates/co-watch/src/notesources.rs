//! The note sources duty: a shown note whose file is gone, or no longer holds the words the note quotes, goes back to
//! its reader.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    NoteId,
    Repo,
    WATCHER,
};
use co_github::{
    GitHub,
    GitHubError,
};
use co_ledger::{
    Signature,
    notes::{
        Move,
        Moving,
        Notes,
        Quotation,
        Source,
    },
};
use co_store::{
    settings::Settings,
    store::Store,
};
use jiff::Timestamp;
use serde::{
    Deserialize,
    Serialize,
};

use crate::{
    day::DAY,
    duty::{
        Duty,
        PassError,
        Tell,
    },
};

/// The ref a file is read at: the tip of its repository's default branch.
const DEFAULT_BRANCH: &str = "HEAD";

/// The note sources duty: each day it reads the file each shown note rests on, once a file.
pub struct NoteSources<G> {
    /// The store, whose notes it reads and moves.
    pub store: Arc<Store>,
    /// Where the files are read.
    pub github: Arc<G>,
    /// The patterns no line of the notes log may hold.
    pub settings: Settings,
}

/// What the note sources duty keeps between passes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SourcesTold {
    /// The notes sent back for the words their file lacks. One its reader shows again all the same stays shown, until
    /// the words stood there once more and went again.
    #[serde(default)]
    pub lost: BTreeSet<NoteId>,
}

/// A file a note rests on, and what a pass found there.
struct Files<'g, G> {
    github: &'g G,
    read: BTreeMap<(Repo, String), Result<Option<String>, GitHubError>>,
}

impl<G: GitHub> Files<'_, G> {
    /// Why the words `quote` do not stand in the file `path` of `repository`, none when they do. An error says nothing
    /// of the file.
    fn lacks(
        &mut self,
        repository: &Repo,
        path: &str,
        quote: &str,
    ) -> Result<Option<String>, &GitHubError> {
        let github = self.github;
        let text = self
            .read
            .entry((repository.clone(), path.to_owned()))
            .or_insert_with(|| github.file_text(repository, path, DEFAULT_BRANCH));
        match text {
            Ok(Some(text)) if Quotation::of(quote).stands_in(text) => Ok(None),
            Ok(Some(_)) => Ok(Some(format!(
                "{path} in {repository} no longer holds the words it quotes"
            ))),
            Ok(None) => Ok(Some(format!("{repository} no longer has {path}"))),
            Err(error) => Err(error),
        }
    }
}

impl<G: GitHub> NoteSources<G> {
    /// Each shown note whose file lacks its words, with why, once per loss; `told` counts it from then on. A file that
    /// does not read is logged and changes nothing.
    fn lost(
        &self,
        told: &mut SourcesTold,
    ) -> Result<BTreeMap<NoteId, String>, PassError> {
        let notes = Notes::of(&*self.store)?;
        let mut files = Files {
            github: &*self.github,
            read: BTreeMap::new(),
        };
        let mut lost = BTreeMap::new();
        for standing in notes.live() {
            let id = standing.note.id;
            let Source::File {
                repository,
                path,
                quote,
            } = &standing.note.form.source
            else {
                continue;
            };
            match files.lacks(repository, path, quote) {
                Ok(None) => {
                    told.lost.remove(&id);
                }
                Ok(Some(why)) => {
                    if told.lost.insert(id) {
                        lost.insert(id, why);
                    }
                }
                Err(error) => {
                    tracing::warn!(%error, %id, %repository, %path, "a note's source did not read")
                }
            }
        }
        Ok(lost)
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for NoteSources<G> {
    const NAME: &'static str = "note-sources";
    const EVERY: Duration = DAY;
    /// It tells nobody.
    const WAITS: bool = false;

    type Told = SourcesTold;
    type Error = PassError;

    /// The files are read before the store is locked, so a note that moved meanwhile stays where it went.
    fn pass(
        &mut self,
        told: &mut SourcesTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let lost = self.lost(told)?;
        if lost.is_empty() {
            return Ok(Vec::new());
        }
        self.store.write(|write| {
            let notes = Notes::of(write)?;
            let mut lines = Vec::new();
            for standing in notes.live() {
                let id = standing.note.id;
                if let Some(why) = lost.get(&id) {
                    let moving = Moving {
                        to: Move::Waiting,
                        because: why,
                    };
                    let signature = Signature {
                        by: WATCHER,
                        at: At::from(now),
                    };
                    let (_, line) = notes.move_to(
                        id,
                        moving,
                        signature,
                        &self.settings.now().config.approvals,
                    )?;
                    lines.push(line);
                }
            }
            write.add_rows(&lines, "notes whose source changed")?;
            Ok(Vec::new())
        })
    }
}
