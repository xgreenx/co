//! Where the lines that a compare changes stand: whether two compares make the same edits, each at its place, though the
//! base between them changed the same files.

use std::collections::{
    BTreeSet,
    HashMap,
};

use serde::{
    Deserialize,
    Serialize,
};

use crate::github::pull_request::{
    Compare,
    FileDiff,
};

/// A line that a patch adds or takes out, by the line of the old file it stands at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Edit<'p> {
    /// The line with its sign.
    line: &'p str,
    /// The number of the old file's line that it takes out or stands before.
    at: u64,
}

impl Edit<'_> {
    fn adds(&self) -> bool {
        self.line.starts_with('+')
    }

    fn takes_out(&self) -> bool {
        self.line.starts_with('-')
    }
}

/// The edits of one file, in the patch's order.
#[derive(Debug)]
struct Edits<'p>(Vec<Edit<'p>>);

impl<'p> Edits<'p> {
    /// Those of `file`; none where its patch does not hold all it changes.
    fn of(file: &'p FileDiff) -> Option<Edits<'p>> {
        file.lines()?;
        let mut edits = Vec::new();
        let mut at = 0;
        for line in file.patch.as_deref()?.split('\n') {
            if let Some(header) = line.strip_prefix("@@ -") {
                let old = header.split(' ').next()?;
                let (start, count) = old.split_once(',').unwrap_or((old, "1"));
                let start: u64 = start.parse().ok()?;
                // A hunk that holds no old line names the one before it.
                at = if count == "0" { start + 1 } else { start };
                continue;
            }
            match line.as_bytes().first() {
                Some(b'+' | b'\\') => edits.push(Edit { line, at }),
                Some(b'-') => {
                    edits.push(Edit { line, at });
                    at += 1;
                }
                _ => at += 1,
            }
        }
        Some(Edits(edits))
    }

    /// Whether one of these takes out the old file's line `at`.
    fn lack(&self, at: u64) -> bool {
        self.0.iter().any(|edit| edit.takes_out() && edit.at == at)
    }

    /// Where the old file's line `at` stands once these are made, before and after what they add at that very line.
    fn moves(&self, at: u64) -> Option<[u64; 2]> {
        let above = |edit: &&Edit<'p>| edit.at < at;
        let out = self
            .0
            .iter()
            .filter(above)
            .filter(|edit| edit.takes_out())
            .count() as u64;
        let added = self
            .0
            .iter()
            .filter(above)
            .filter(|edit| edit.adds())
            .count() as u64;
        let here = self
            .0
            .iter()
            .filter(|edit| edit.adds() && edit.at == at)
            .count() as u64;
        let start = (at + added).checked_sub(out)?;
        Some([start, start + here])
    }

    /// Whether `later` holds the same lines in the same order, each where `between` moved it. Lines added where `between`
    /// added some too stand together, before or after those.
    fn stand(&self, later: &Edits<'_>, between: Option<&Edits<'_>>) -> bool {
        if self.0.len() != later.0.len() {
            return false;
        }
        let mut before: Option<(u64, u64)> = None;
        self.0.iter().zip(&later.0).all(|(edit, now)| {
            let Some([above, below]) =
                between.map_or(Some([edit.at; 2]), |between| between.moves(edit.at))
            else {
                return false;
            };
            let place = match edit.takes_out() {
                // The line that stands there now is another one, though it may read the same.
                true => {
                    now.at == below
                        && !between.is_some_and(|between| between.lack(edit.at))
                }
                false => {
                    let together = before
                        .is_none_or(|(at, placed)| at != edit.at || placed == now.at);
                    before = Some((edit.at, now.at));
                    together && (now.at == above || now.at == below)
                }
            };
            edit.line == now.line && place
        })
    }
}

/// What a pull request changes otherwise at a later head than where a verdict was given.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    /// The files it changes otherwise, or no more, or now beside those it changed.
    pub changed: BTreeSet<String>,
    /// The files it did not bring before.
    pub new: BTreeSet<String>,
    /// The first of them that its reviewer reads whatever its approve names.
    pub all_read: Option<String>,
    /// Those, changed or new, that only reviewers in other positions read; in neither of the two above.
    #[serde(default)]
    pub others: BTreeSet<String>,
}

impl Step {
    /// Every file of it that its reviewer reads.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.changed.iter().chain(&self.new).map(String::as_str)
    }
}

/// The files that the base changed between the starts of two compares, by each of their paths.
struct Between<'c>(HashMap<&'c str, &'c FileDiff>);

impl<'c> Between<'c> {
    fn of(between: Option<&'c Compare>) -> Between<'c> {
        let files = between.into_iter().flat_map(|between| &between.files);
        Between(
            files
                .flat_map(|file| file.paths().map(move |path| (path, file)))
                .collect(),
        )
    }

    /// Whether `now` makes the edits of `file`, each at its place: as it was, or moved by what the base changed above
    /// it. No where a patch does not hold all it changes, or where the base added, took out or renamed the file.
    fn alike(&self, file: &FileDiff, now: &FileDiff) -> bool {
        let named = (&file.filename, &file.status, &file.previous_filename)
            == (&now.filename, &now.status, &now.previous_filename);
        let mut base = file.paths().filter_map(|path| self.0.get(path)).peekable();
        if base.peek().is_none() && file.patch.is_none() {
            return named && file.blob.is_some() && file.blob == now.blob;
        }
        let base = match (base.next(), base.next()) {
            (None, _) => None,
            (Some(base), None) if base.status == "modified" => match Edits::of(base) {
                Some(edits) => Some(edits),
                None => return false,
            },
            _ => return false,
        };
        let (Some(edits), Some(later)) = (Edits::of(file), Edits::of(now)) else {
            return false;
        };
        named && edits.stand(&later, base.as_ref())
    }
}

impl Compare {
    /// Whether `later` makes the same edits to the same files, each at its place: as it was, or moved by what `between`,
    /// the compare of the two starts, changed above it.
    pub(crate) fn makes_the_edits_of(
        &self,
        later: &Compare,
        between: Option<&Compare>,
    ) -> bool {
        let between = Between::of(between);
        self.files.len() == later.files.len()
            && self
                .files
                .iter()
                .zip(&later.files)
                .all(|(file, now)| between.alike(file, now))
    }

    /// The files that `later` changes otherwise than this compare does, as [`Compare::makes_the_edits_of`] tells two
    /// alike; every one of a rename's paths.
    pub(crate) fn step_to(&self, later: &Compare, between: Option<&Compare>) -> Step {
        let between = Between::of(between);
        let now: HashMap<&str, &FileDiff> = later
            .files
            .iter()
            .map(|file| (file.filename.as_str(), file))
            .collect();
        let before: BTreeSet<&str> = self
            .files
            .iter()
            .map(|file| file.filename.as_str())
            .collect();
        let mut step = Step::default();
        for file in &self.files {
            let later = now.get(file.filename.as_str());
            if later.is_some_and(|now| between.alike(file, now)) {
                continue;
            }
            let paths = file
                .paths()
                .chain(later.into_iter().flat_map(|now| now.paths()));
            step.changed.extend(paths.map(str::to_owned));
        }
        for file in later
            .files
            .iter()
            .filter(|file| !before.contains(file.filename.as_str()))
        {
            let files = match file.status.as_str() {
                "modified" | "removed" => &mut step.changed,
                status if status.starts_with("changed") => &mut step.changed,
                _ => &mut step.new,
            };
            files.insert(file.filename.clone());
            step.changed.extend(file.previous_filename.clone());
        }
        step
    }
}
