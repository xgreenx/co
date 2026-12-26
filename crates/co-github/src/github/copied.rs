//! A compare of two commits as git prints it from a copy of their repository, in the words GitHub has for one.

use co_core::Sha;

use crate::github::pull_request::{
    Compare,
    FileDiff,
};

/// git's call for the files between two commits, each with its patch. What a setting could change is said here.
pub(crate) const DIFF: [&str; 19] = [
    "--no-replace-objects",
    "-c",
    "core.hooksPath=/dev/null",
    "diff-tree",
    "-r",
    "-z",
    "--raw",
    "--patch",
    "--full-index",
    "--no-color",
    "--no-ext-diff",
    "--no-textconv",
    "--submodule=short",
    "--unified=3",
    "--inter-hunk-context=0",
    "--diff-algorithm=myers",
    "--indent-heuristic",
    "--find-renames=50%",
    "-l1000",
];

/// The mode of a file on the side where there is none.
const NO_FILE: &str = "000000";
/// The mode of a plain file.
const PLAIN: &str = "100644";

impl Compare {
    /// What [`DIFF`] `printed` between `merge_base` and a head; none where it reads otherwise.
    pub(crate) fn printed(merge_base: &Sha, printed: &[u8]) -> Option<Compare> {
        let mut files = Vec::new();
        if !printed.is_empty() {
            let end = printed.windows(2).position(|two| two == [0, 0])?;
            let mut fields = printed[..end].split(|byte| *byte == 0);
            let mut patches = Patch::each(&printed[end + 2..]).into_iter();
            while let Some(entry) = fields.next() {
                files.push(FileDiff::printed(entry, &mut fields, &mut patches)?);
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

/// The lines of one file's patch.
struct Patch<'p>(Vec<&'p [u8]>);

impl<'p> Patch<'p> {
    /// Each patch of `printed`. A line of a file has a sign before it, so none starts as a patch does.
    fn each(printed: &'p [u8]) -> Vec<Patch<'p>> {
        let mut patches: Vec<Patch<'p>> = Vec::new();
        let printed = printed.strip_suffix(b"\n").unwrap_or(printed);
        for line in printed.split(|byte| *byte == b'\n') {
            match patches.last_mut() {
                _ if line.starts_with(b"diff --git ") => patches.push(Patch(Vec::new())),
                Some(patch) => patch.0.push(line),
                None => {}
            }
        }
        patches
    }

    /// Its hunks; none where it has none, and where they are no text: two files that differ would read alike.
    fn text(&self) -> Option<String> {
        let start = self.0.iter().position(|line| line.starts_with(b"@@ "))?;
        String::from_utf8(self.0[start..].join(&b'\n')).ok()
    }
}

impl FileDiff {
    /// The file of `entry`, git's line for it, whose paths come next in `fields` and its patch next in `patches`. One whose
    /// mode or type changes has no patch: its lines alone would hide that, and its status names the new mode. So does that of
    /// an added one that is a link or a program, as its lines would be those of a plain file.
    fn printed<'p>(
        entry: &[u8],
        fields: &mut impl Iterator<Item = &'p [u8]>,
        patches: &mut impl Iterator<Item = Patch<'p>>,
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
        let patch = patches.next()?;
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
                patches.next()?;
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
