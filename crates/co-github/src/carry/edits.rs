//! Where the lines that a compare changes stand: whether two compares make the same edits, each at its place, though the
//! base between them changed the same files.

use std::collections::HashMap;

use crate::github::pull_request::{Compare, FileDiff};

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
        let out = self.0.iter().filter(above).filter(|edit| edit.takes_out()).count() as u64;
        let added = self.0.iter().filter(above).filter(|edit| edit.adds()).count() as u64;
        let here = self.0.iter().filter(|edit| edit.adds() && edit.at == at).count() as u64;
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
            let Some([above, below]) = between.map_or(Some([edit.at; 2]), |between| between.moves(edit.at)) else {
                return false;
            };
            let place = match edit.takes_out() {
                // The line that stands there now is another one, though it may read the same.
                true => now.at == below && !between.is_some_and(|between| between.lack(edit.at)),
                false => {
                    let together = before.is_none_or(|(at, placed)| at != edit.at || placed == now.at);
                    before = Some((edit.at, now.at));
                    together && (now.at == above || now.at == below)
                }
            };
            edit.line == now.line && place
        })
    }
}

impl Compare {
    /// Whether `later` makes the same edits to the same files, each at its place: as it was, or moved by what `between`,
    /// the compare of the two starts, changed above it. No for a file whose patch does not hold all it changes, or that
    /// `between` added, took out or renamed.
    pub(crate) fn makes_the_edits_of(&self, later: &Compare, between: Option<&Compare>) -> bool {
        let moved: HashMap<&str, &FileDiff> = between
            .into_iter()
            .flat_map(|between| &between.files)
            .flat_map(|file| file.paths().map(move |path| (path, file)))
            .collect();
        self.files.len() == later.files.len()
            && self.files.iter().zip(&later.files).all(|(file, now)| {
                let named = (&file.filename, &file.status, &file.previous_filename)
                    == (&now.filename, &now.status, &now.previous_filename);
                let mut base = file.paths().filter_map(|path| moved.get(path)).peekable();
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
            })
    }
}
