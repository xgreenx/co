//! A compare of two commits as git prints it from a copy of their repository, in the words GitHub has for one.

use std::{
    path::Path,
    time::Duration,
};

use co_core::{
    Command,
    CommandRunner,
    Done,
    Env,
    Sha,
};

use crate::github::{
    Result,
    error::GitHubError,
    pull_request::{
        Compare,
        FileDiff,
    },
};

/// git's call for the files between two commits. What a setting could change is said here.
pub(crate) const DIFF: [&str; 15] = [
    "--no-replace-objects",
    "diff-tree",
    "-r",
    "-z",
    "--raw",
    "--full-index",
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--submodule=short",
    "--inter-hunk-context=0",
    "--diff-algorithm=myers",
    "--indent-heuristic",
    "--find-renames=50%",
    "-l1000",
];

/// What has [`DIFF`] print each file's patch too. The number of lines around a change would do that alone.
pub(crate) const PATCHES: [&str; 2] = ["--patch", "--unified=3"];

/// How long git may take to list the files of a change.
const LIST: Duration = Duration::from_secs(60);
/// The mode of a file on the side where there is none.
const NO_FILE: &str = "000000";
/// The mode of a plain file.
const PLAIN: &str = "100644";

impl Compare {
    /// The files that differ from `start` to `head` in the repository at `clone`, without their lines.
    pub fn listed(
        clone: &Path,
        (start, head): (&Sha, &Sha),
        runner: &dyn CommandRunner,
    ) -> Result<Compare> {
        let words = DIFF.into_iter().chain([start.as_str(), head.as_str()]);
        let command = Command::git(words, LIST)
            .cwd(clone)
            .env(Env::current().real().for_repo());
        let done = runner.run(&command).and_then(Done::checked);
        let done = done.map_err(|source| GitHubError::Run {
            command: format!("git diff-tree {start} {head}"),
            source,
        })?;
        Compare::printed(start, &done.stdout, false).ok_or_else(|| GitHubError::Shape {
            what: format!("the files between {start} and {head}"),
            answer: "git's list does not read".to_owned(),
        })
    }

    /// What [`DIFF`] `printed` between `merge_base` and a head, with [`PATCHES`] where it is `patched`; none where it reads
    /// otherwise.
    pub(crate) fn printed(
        merge_base: &Sha,
        printed: &[u8],
        patched: bool,
    ) -> Option<Compare> {
        let mut files = Vec::new();
        if !printed.is_empty() {
            let (listed, each) = match patched {
                true => {
                    let end = printed.windows(2).position(|two| two == [0, 0])?;
                    (&printed[..end], Some(Patch::each(&printed[end + 2..])))
                }
                false => (printed.strip_suffix(&[0])?, None),
            };
            let mut fields = listed.split(|byte| *byte == 0);
            let mut patches = each.unwrap_or_default().into_iter();
            while let Some(entry) = fields.next() {
                let mut next = || match patched {
                    true => patches.next(),
                    false => Some(Patch(&[])),
                };
                files.push(FileDiff::printed(entry, &mut fields, &mut next)?);
            }
            if patches.next().is_some() {
                return None;
            }
        }
        Some(Compare {
            files,
            merge_base: merge_base.to_string(),
        })
    }
}

/// One file's patch, a part of what git printed: many short lines take no more room than their bytes.
struct Patch<'p>(&'p [u8]);

impl<'p> Patch<'p> {
    /// How each begins.
    const HEAD: &'static [u8] = b"diff --git ";

    /// Each patch of `printed`. A line of a file has a sign before it, so none starts as a patch does.
    fn each(printed: &'p [u8]) -> Vec<Patch<'p>> {
        let mut patches = Vec::new();
        let mut from = None;
        let mut at = 0;
        for line in printed.split_inclusive(|byte| *byte == b'\n') {
            if line.starts_with(Patch::HEAD) {
                patches.extend(from.replace(at).map(|from| Patch(&printed[from..at])));
            }
            at += line.len();
        }
        patches.extend(from.map(|from| Patch(&printed[from..])));
        patches
    }

    /// Its hunks; none where it has none, and where they are no text: two files that differ would read alike.
    fn text(&self) -> Option<String> {
        let mut at = 0;
        let mut lines = self.0.split_inclusive(|byte| *byte == b'\n');
        lines.find(|line| {
            let hunk = line.starts_with(b"@@ ");
            at += if hunk { 0 } else { line.len() };
            hunk
        })?;
        let hunks = &self.0[at..];
        let hunks = hunks.strip_suffix(b"\n").unwrap_or(hunks);
        str::from_utf8(hunks).ok().map(str::to_owned)
    }
}

impl FileDiff {
    /// The file of `entry`, git's line for it, whose paths come next in `fields` and whose patch `patch` gives. One whose
    /// mode or type changes has no patch: its lines alone would hide that, and its status names the new mode. So does that of
    /// an added one that is a link or a program, as its lines would be those of a plain file.
    fn printed<'p>(
        entry: &[u8],
        fields: &mut impl Iterator<Item = &'p [u8]>,
        next: &mut impl FnMut() -> Option<Patch<'p>>,
    ) -> Option<FileDiff> {
        let entry: Vec<&str> = str::from_utf8(entry)
            .ok()?
            .strip_prefix(':')?
            .split(' ')
            .collect();
        let [was, is, old, new, kind] = entry[..] else {
            return None;
        };
        let mut path = || String::from_utf8(fields.next()?.to_vec()).ok();
        let mut filename = path()?;
        let mut previous_filename = None;
        let patch = next()?;
        let status = match kind.as_bytes().first()? {
            b'A' => "added",
            b'D' => "removed",
            b'M' => "modified",
            b'R' => {
                previous_filename = Some(filename);
                filename = path()?;
                "renamed"
            }
            b'T' => {
                // git takes the old one out and puts the new one in.
                next()?;
                "changed"
            }
            _ => return None,
        };
        let same_mode = was == is || [was, is].contains(&NO_FILE);
        let patch = patch.text().filter(|_| same_mode && status != "changed");
        let signed = |text: &String| {
            text.split('\n')
                .filter(|line| line.starts_with(['+', '-']))
                .count() as u64
        };
        Some(FileDiff {
            filename,
            status: match (status, is) {
                (_, mode) if !same_mode => format!("changed to {mode}"),
                ("added", mode) if mode != PLAIN => format!("added as {mode}"),
                _ => status.to_owned(),
            },
            previous_filename,
            blob: Some(if status == "removed" { old } else { new }.to_owned()),
            changes: patch.as_ref().map_or(0, signed),
            patch,
        })
    }
}
