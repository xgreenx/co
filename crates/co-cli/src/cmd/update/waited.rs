//! How long the changes of a version waited between their merge and the moment it served.

use std::{
    fmt,
    fs,
    io,
    str::FromStr as _,
};

use co_core::{
    IfThere as _,
    Refusal,
    Sha,
};
use co_github::Commit;
use jiff::Timestamp;

use super::version::{
    LIVE,
    Passed,
    Way,
};
use crate::git_in::GitIn;

/// The minutes of each change, the shortest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waited(Vec<i64>);

impl Waited {
    /// Those of the changes that merged at `merged`, where their version serves since `served`; none without a change.
    pub fn of(
        served: Timestamp,
        merged: impl IntoIterator<Item = Timestamp>,
    ) -> Option<Waited> {
        let mut minutes: Vec<i64> = merged
            .into_iter()
            .map(|merged| (served.as_second() - merged.as_second()).max(0) / 60)
            .collect();
        minutes.sort_unstable();
        (!minutes.is_empty()).then_some(Waited(minutes))
    }
}

impl fmt::Display for Waited {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (middle, worst) = (self.0[self.0.len() / 2], self.0[self.0.len() - 1]);
        write!(
            f,
            "changes: {}; from a merge to serving: {middle} min in the middle, {worst} min at worst",
            self.0.len()
        )
    }
}

impl Way<'_> {
    /// How long the changes of `version` waited that the last version that passed its look had not; none where it passed
    /// one before, or where nothing came with it.
    pub(crate) fn waited(&self, version: &Commit) -> Result<Option<Waited>, Refusal> {
        if self.proofs().looked(version)? {
            return Ok(None);
        }
        let Some(before) = self.last_live(version)? else {
            return Ok(None);
        };
        let served = self.serves_since()?;
        let history = self.history(version)?;
        let there = GitIn::of(&history, self.update.env);
        let range = format!("{}..{}", before.rev, version.rev);
        let told = there.git(&["log", "--first-parent", "--format=%ct", &range])?;
        let merged = told.lines().map(|line| {
            let second =
                i64::from_str(line).map_err(|e| Refusal::new(format!("{line}: {e}")))?;
            Timestamp::from_second(second)
                .map_err(|e| Refusal::new(format!("{line}: {e}")))
        });
        Ok(Waited::of(served, merged.collect::<Result<Vec<_>, _>>()?))
    }

    /// The version of the repository of `like` that passed its look last.
    fn last_live(&self, like: &Commit) -> Result<Option<Commit>, Refusal> {
        let folder = self.folder();
        let unread = |e: io::Error| Refusal::new(format!("{}: {e}", folder.display()));
        let mut last: Option<(Timestamp, Commit)> = None;
        for entry in fs::read_dir(&folder)
            .if_there()
            .map_err(unread)?
            .into_iter()
            .flatten()
        {
            let name = entry.map_err(unread)?.file_name();
            // The folder holds more than the versions.
            let Some(rev) = name.to_str().and_then(|name| name.parse::<Sha>().ok())
            else {
                continue;
            };
            let commit = Commit {
                repo: like.repo.clone(),
                rev,
            };
            let Some(Passed { at }) = self.proofs().kept(&commit, LIVE)? else {
                continue;
            };
            if last.as_ref().is_none_or(|(before, _)| *before < at) {
                last = Some((at, commit));
            }
        }
        Ok(last.map(|(_, commit)| commit))
    }
}
