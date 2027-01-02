//! What earlier rounds found of the folders that stay, so that a round looks again only into one that changed. An answer
//! only ever keeps a folder: that one may go is found anew each time.

use std::{
    collections::BTreeMap,
    fs,
    io,
    os::unix::fs::MetadataExt as _,
    path::{
        Path,
        PathBuf,
    },
};

use co_core::{
    At,
    IfThere as _,
    PrState,
    PullRequestRef,
    Sha,
};
use co_github::ByPr;
use jiff::SignedDuration;
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Checkout,
    Finished,
    Told,
};
use crate::unpressed::WORKED;

/// How long an answer stands at most: an edit deep in a folder changes nothing at its top.
const STANDS: SignedDuration = SignedDuration::from_hours(24);

/// What the rounds found of the folders that stay, by the name of each.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Answers(pub(crate) BTreeMap<String, Answer>);

impl Answers {
    /// Their file, in the daemon's folder.
    pub const FILE: &str = "disk-finished-answers.json";
}

/// What a round found of one folder.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Answer {
    /// When that round began.
    pub(crate) at: At,
    /// How the folder stood before it was looked into.
    pub(crate) stood: Stood,
    pub(crate) says: Says,
}

/// Why a folder stays.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Says {
    /// It holds what is saved nowhere else.
    Unsaved {
        /// What that is; none for a folder without git, of which nothing is saved.
        holds: Option<Holds>,
        /// The bytes of the folder.
        bytes: u64,
    },
    /// Somebody outside it needs it.
    Needed(Holds),
}

/// What keeps a folder.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Holds {
    /// As its owner reads it.
    pub(crate) why: String,
    /// A path without which this may hold no more: the unsaved file, or who needs the folder.
    pub(crate) by: Option<String>,
    /// The commits that GitHub lacks.
    pub(crate) lacks: Vec<Sha>,
}

impl Holds {
    /// That `why` holds while there is something at `by`.
    pub(crate) fn by(why: String, by: &Path) -> Holds {
        Holds {
            why,
            by: Some(by.to_string_lossy().into_owned()),
            lacks: Vec::new(),
        }
    }
}

/// How a folder stands by what can be seen without a walk through it and without git.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Stood {
    /// The folder's number on the disk.
    pub(crate) ino: u64,
    /// When its top and the files in which git notes work last changed, in seconds and nanoseconds; none for one that is
    /// not there.
    changed: Vec<Option<(i64, i64)>>,
    /// The commit at which it stands; none without git.
    head: Option<Sha>,
    /// Its pull requests, and how each stands.
    requests: Vec<(PullRequestRef, Option<PrState>)>,
}

impl Stood {
    /// The folder `path` without git.
    pub(crate) fn plain(path: &Path) -> io::Result<Stood> {
        Ok(Stood {
            ino: fs::symlink_metadata(path)?.ino(),
            changed: vec![Stood::changed(path)?],
            head: None,
            requests: Vec::new(),
        })
    }

    /// `checkout`, by what GitHub `told` and the `states` of its pull requests.
    pub(crate) fn checkout(
        checkout: &Checkout,
        told: &Told,
        states: &ByPr<PrState>,
    ) -> io::Result<Stood> {
        let mut stood = Stood::plain(&checkout.top)?;
        for file in WORKED {
            let file = checkout.git.own().join(file);
            stood.changed.push(Stood::changed(&file)?);
        }
        // The branches and the stash of a work tree are its clone's.
        if !checkout.is_linked() {
            let packed = checkout.common.join("packed-refs");
            stood.changed.push(Stood::changed(&packed)?);
            stood.refs(&checkout.common.join("refs"))?;
        }
        let (headed, carried) = told.of(checkout);
        let prs = headed.into_iter().chain(carried);
        stood.requests = prs
            .map(|pr| {
                let state = states.get(&pr).copied();
                (pr, state)
            })
            .collect();
        stood.head = Some(checkout.head.clone());
        Ok(stood)
    }

    /// Adds the folders of `refs`: git puts a new file in place of a ref that moves, which changes its folder. What a clone
    /// heard of a remote is no work of its own.
    fn refs(&mut self, refs: &Path) -> io::Result<()> {
        let mut left: Vec<PathBuf> = vec![refs.to_owned()];
        while let Some(path) = left.pop() {
            self.changed.push(Stood::changed(&path)?);
            let mut below = Vec::new();
            for entry in fs::read_dir(&path).if_there()?.into_iter().flatten() {
                let entry = entry?;
                if entry.file_type()?.is_dir() && entry.path() != refs.join("remotes") {
                    below.push(entry.path());
                }
            }
            below.sort();
            left.extend(below);
        }
        Ok(())
    }

    fn changed(path: &Path) -> io::Result<Option<(i64, i64)>> {
        let held = fs::symlink_metadata(path).if_there()?;
        Ok(held.map(|held| (held.ctime(), held.ctime_nsec())))
    }
}

impl Finished<'_> {
    /// What `answers` has of the folder `name`, where that still holds: the folder is as it `stood`, what keeps it is there,
    /// GitHub has none of the commits that it lacked, by what it `told`, and no open row has one of its pull requests.
    pub(crate) fn known(
        &self,
        answers: &Answers,
        name: &str,
        stood: &Stood,
        told: Option<&Told>,
    ) -> io::Result<Option<Answer>> {
        let Some(answer) = answers.0.get(name).filter(|one| one.stood == *stood) else {
            return Ok(None);
        };
        let mut requests = stood.requests.iter();
        if requests.any(|(pr, _)| self.work.requests.contains(pr)) {
            return Ok(None);
        }
        let age = self.now.duration_since(answer.at.into());
        if age.is_negative() || age >= STANDS {
            return Ok(None);
        }
        let holds = match &answer.says {
            Says::Unsaved { holds, .. } => holds.as_ref(),
            Says::Needed(holds) => Some(holds),
        };
        if let Some(Holds { by, lacks, .. }) = holds {
            if let Some(by) = by
                && fs::symlink_metadata(by).if_there()?.is_none()
            {
                return Ok(None);
            }
            let has = |commit| told.is_some_and(|told| told.commits.contains(commit));
            if lacks.iter().any(has) {
                return Ok(None);
            }
        }
        Ok(Some(answer.clone()))
    }
}
