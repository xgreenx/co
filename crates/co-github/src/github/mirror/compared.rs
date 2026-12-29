//! What two commits of a copy differ by, as git compares them there. A compare kept on disk is told again only while this
//! file stands as it did when the compare was made.

use co_core::{
    Ancestry as _,
    CommandRunner as _,
    Done,
    Sha,
};

use super::Mirror;
use crate::github::{
    Result,
    copied::{
        AS_GITHUB_DIFFS,
        DIFF,
        PATCHES,
    },
    error::GitHubError,
    pull_request::Compare,
};

/// How many bytes of files a compare reads at most to tell their lines: whoever writes a change says how large they are.
const COMPARED: u64 = 128 * 1024 * 1024;
/// The variable that names git's list of commits whose parents a copy lacks.
pub(crate) const SHALLOW: &str = "GIT_SHALLOW_FILE";
/// The settings under which git takes each commit as it was written. A line in a file of the copy could else give it other
/// parents, or put another object in its place. No file can stand at the two paths; of a list of grafts that opens, an empty
/// one too, git prints a hint each time.
pub(crate) const AS_THEY_STAND: [(&str, &str); 3] = [
    ("GIT_GRAFT_FILE", "/dev/null/grafts"),
    ("GIT_NO_REPLACE_OBJECTS", "1"),
    (SHALLOW, "/dev/null/shallow"),
];

impl Mirror<'_> {
    /// What `head` changes since it left `base`; none where it lacks one of them.
    pub fn compare(&self, base: &Sha, head: &Sha) -> Result<Option<Compare>> {
        self.differ(base, head, true)
    }

    /// The same without the lines of any file: naming the files alone reads none of them.
    pub fn listed(&self, base: &Sha, head: &Sha) -> Result<Option<Compare>> {
        self.differ(base, head, false)
    }

    fn differ(&self, base: &Sha, head: &Sha, lines: bool) -> Result<Option<Compare>> {
        if !self.whole()? {
            return Ok(None);
        }
        let Some(start) = self.shared(base, head)? else {
            return Ok(None);
        };
        let failed = |command: String| move |source| GitHubError::Run { command, source };
        let odd = |answer: &str| self.odd(base, head, answer);
        let patched = lines && self.weight(&start, head)? <= COMPARED;
        let patches: &[&str] = if patched { &PATCHES } else { &[] };
        let ends = [start.as_str(), head.as_str()];
        let done = self.ran(&[&DIFF[..], &AS_GITHUB_DIFFS, patches, &ends].concat());
        let done = done
            .and_then(Done::checked)
            .map_err(failed(format!("git diff-tree {start} {head}")))?;
        let compare = Compare::printed(&start, &done.stdout, patched)
            .ok_or_else(|| odd("git's diff does not read"))?;
        Ok(Some(compare))
    }

    /// How many bytes the files hold that differ between `start` and `head`, on both sides.
    fn weight(&self, start: &Sha, head: &Sha) -> Result<u64> {
        let listed = self.git(&[
            "diff-tree",
            "-r",
            "--raw",
            "--no-renames",
            "--no-abbrev",
            start.as_str(),
            head.as_str(),
        ])?;
        // `:<mode> <mode> <blob> <blob> <kind>\t<path>`; a side without the file has a blob of zeros, which is not there.
        let blobs = listed
            .lines()
            .flat_map(|line| line.split(' ').skip(2).take(2));
        let asks: String = blobs.flat_map(|blob| [blob, "\n"]).collect();
        if asks.is_empty() {
            return Ok(0);
        }
        self.sizes(&asks)
    }

    /// How many bytes the objects hold that `asks` names, a line each; one that is not there holds none.
    pub(crate) fn sizes(&self, asks: &str) -> Result<u64> {
        let printed = self.objects("--batch-check=%(objectsize)", asks)?;
        let printed = String::from_utf8_lossy(&printed);
        // What is not there has a line that is no number.
        let sizes = printed.lines().filter_map(|size| size.parse::<u64>().ok());
        Ok(sizes.fold(0, u64::saturating_add))
    }

    /// What `git cat-file` prints in the way `how` of the objects that `asks` names, a line each.
    pub(crate) fn objects(&self, how: &str, asks: &str) -> Result<Vec<u8>> {
        let done = self
            .git
            .process
            .run(&self.command(&["cat-file", how]).input(asks.to_owned()))
            .and_then(Done::checked);
        done.map(|done| done.stdout)
            .map_err(|source| GitHubError::Run {
                command: format!("git cat-file {how}"),
                source,
            })
    }
}
