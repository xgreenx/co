//! The patches of a change with as many of its functions whole as there is room for, the others by their changed lines.

use std::{
    mem,
    ops::Range,
};

use co_core::TestPath as _;

use co_core::Sha;

use super::{
    Head,
    OfFile,
};
use crate::kept::Chunk;

/// The same change twice, as git writes it.
#[derive(Clone, Copy, Debug)]
pub struct Patches<'d> {
    /// With three lines around what changed.
    pub plain: &'d str,
    /// With each changed function whole.
    pub whole: &'d str,
    /// The commit where the change begins; none where it is not known.
    pub from: Option<&'d Sha>,
}

/// Where both are one text, nothing of it can be cut.
impl<'d> From<&'d str> for Patches<'d> {
    fn from(whole: &'d str) -> Patches<'d> {
        Patches {
            plain: whole,
            whole,
            from: None,
        }
    }
}

/// A piece of a file's patch, which stands whole or by its changed lines.
struct Piece {
    plain: String,
    whole: String,
    is_whole: bool,
    /// The bytes that it takes more where it stands whole, printed with the numbers of its lines.
    grows: usize,
}

impl Piece {
    fn text(&self) -> &str {
        match self.is_whole {
            true => &self.whole,
            false => &self.plain,
        }
    }
}

/// The patch of a file in its pieces, between what git says before and behind them.
struct InPieces<'d> {
    path: &'d str,
    head: &'d str,
    pieces: Vec<Piece>,
    behind: &'d str,
}

/// A chunk of a patch with its text.
pub(crate) struct Placed<'d> {
    pub(crate) chunk: Chunk,
    pub(crate) head: &'d str,
    /// Its lines, each with its end and with what git says of it on the next one.
    pub(crate) lines: Vec<&'d str>,
}

impl<'d> Placed<'d> {
    /// Those of `patch`, and what stands behind the last one.
    pub(crate) fn all(patch: &'d str) -> (Vec<Placed<'d>>, &'d str) {
        let (chunks, behind) = Chunk::placed(patch);
        let placed = chunks.into_iter().map(|(chunk, place)| {
            let text = patch.get(place).unwrap_or_default();
            let (head, rest) =
                text.split_at(text.find('\n').map_or(text.len(), |at| at + 1));
            let mut lines = Vec::with_capacity(chunk.lines.len());
            let mut start = 0;
            for (at, _) in rest.match_indices('\n') {
                // The line `\ No newline at end of file` belongs to the one before it.
                if !rest[at + 1..].starts_with('\\') {
                    lines.push(&rest[start..=at]);
                    start = at + 1;
                }
            }
            if start < rest.len() {
                lines.push(&rest[start..]);
            }
            Placed { chunk, head, lines }
        });
        (placed.collect(), behind)
    }

    /// The first line of the function that it stands in, as git writes it behind its numbers; none outside of all.
    pub(crate) fn function(&self) -> Option<&'d str> {
        let (_, said) = self.head.strip_prefix("@@ ")?.split_once("@@ ")?;
        Some(said.trim_end()).filter(|said| !said.is_empty())
    }

    fn holds(&self, other: &Placed<'_>) -> bool {
        let holds = |outer: &Range<usize>, inner: &Range<usize>| {
            outer.start <= inner.start && inner.end <= outer.end
        };
        holds(&self.chunk.old, &other.chunk.old)
            && holds(&self.chunk.new, &other.chunk.new)
    }

    /// Which of its lines the first one of `other` is, which it holds.
    fn finds(&self, other: &Placed<'_>) -> usize {
        let (mut old, mut new) = (self.chunk.old.start, self.chunk.new.start);
        let signs = self.chunk.lines.iter().map(|(sign, _)| *sign);
        let before = signs.take_while(|sign| {
            let is_before = (old, new) != (other.chunk.old.start, other.chunk.new.start);
            old += usize::from(*sign != '+');
            new += usize::from(*sign != '-');
            is_before
        });
        before.count()
    }

    /// Where the function begins in which `next` stands, behind the lines of `one`: git takes changed functions that follow one
    /// another as one chunk. None where both stand in one function, or where `one` changes that function too.
    fn parts(&self, one: &Placed<'_>, next: &Placed<'_>) -> Option<usize> {
        let (start, end) = (self.finds(one), self.finds(next));
        let function = next.function()?;
        let is_head = |at: &usize| {
            let line = self.chunk.lines.get(*at);
            line.is_some_and(|(_, line)| line.starts_with(function))
        };
        let head = (start..end).rev().find(is_head)?;
        // A chunk that changes both functions belongs to both.
        let mut signs = one.chunk.lines.iter().map(|(sign, _)| *sign);
        let last = signs.rposition(|sign| sign != ' ');
        if last.is_some_and(|last| start + last >= head) {
            return None;
        }
        // Its comments and attributes stand right before it.
        let is_text = |at: usize| {
            let line = self.chunk.lines.get(at);
            line.is_some_and(|(_, line)| !line.trim().is_empty())
        };
        let least = start + one.lines.len();
        let mut at = head.max(least);
        while at > least && is_text(at - 1) {
            at -= 1;
        }
        Some(at)
    }

    /// The lines after the change from the first changed one to the last, as `co code` takes them; none where nothing changed.
    fn changes(&self) -> Option<String> {
        let changed = self.chunk.numbered().filter(|(sign, ..)| *sign != ' ');
        let mut changed = changed.map(|(_, _, at, _)| at);
        let first = changed.next()?;
        Some(match changed.last() {
            Some(last) if last != first => format!("{first}-{last}"),
            _ => first.to_string(),
        })
    }

    /// Its `lines`, as a chunk of its own.
    pub(crate) fn part(&self, lines: Range<usize>, function: &str) -> String {
        let count = |lines: &[(char, String)], but: char| {
            lines.iter().filter(|(sign, _)| *sign != but).count()
        };
        let before = &self.chunk.lines[..lines.start];
        let own = &self.chunk.lines[lines.clone()];
        let old = self.chunk.old.start + count(before, '+');
        let new = self.chunk.new.start + count(before, '-');
        let (gone, stand) = (count(own, '+'), count(own, '-'));
        // Of no lines git names the one before them.
        let old = old - usize::from(gone == 0);
        let new = new - usize::from(stand == 0);
        let text = self.lines[lines].concat();
        format!("@@ -{old},{gone} +{new},{stand} @@ {function}\n{text}")
    }
}

impl<'d> InPieces<'d> {
    /// By both patches of a file. None where they do not show the same change piece by piece, or are not read line by line.
    fn of(
        plain: &OfFile<'d>,
        whole: &OfFile<'d>,
        head: &Head<'_>,
    ) -> Option<InPieces<'d>> {
        plain.lines()?;
        let (short, behind) = Placed::all(plain.text);
        let (long, _) = Placed::all(whole.text);
        let mut short = short.into_iter().peekable();
        let mut pieces = Vec::new();
        for chunk in long {
            let mut own = Vec::new();
            while let Some(one) = short.next_if(|one| chunk.holds(one)) {
                own.push(one);
            }
            if own.is_empty() || chunk.lines.len() != chunk.chunk.lines.len() {
                return None;
            }
            let mut start = 0;
            let mut of_one: Vec<Placed<'_>> = Vec::new();
            let mut own = own.into_iter().peekable();
            while let Some(one) = own.next() {
                let end = match own.peek() {
                    Some(next) => chunk.parts(&one, next),
                    None => Some(chunk.lines.len()),
                };
                of_one.push(one);
                if let Some(end) = end {
                    let own = mem::take(&mut of_one);
                    pieces.push(Piece::of((plain.path, head), &chunk, start..end, &own));
                    start = end;
                }
            }
        }
        short.next().is_none().then_some(InPieces {
            path: plain.path,
            head: plain.head(),
            pieces,
            behind,
        })
    }
}

impl Piece {
    /// The `lines` of `chunk` in the file at `path`, whose changed lines stand in the chunks `plain`. `at` names what prints a
    /// place.
    fn of(
        (path, at): (&str, &Head<'_>),
        chunk: &Placed<'_>,
        lines: Range<usize>,
        plain: &[Placed<'_>],
    ) -> Piece {
        let is_same =
            plain.iter().map(|one| one.lines.len()).sum::<usize>() == lines.len();
        let function = plain.first().and_then(Placed::function).unwrap_or_default();
        let whole = chunk.part(lines, function);
        let plain = plain.iter().map(|one| {
            let head = one.head.trim_end_matches('\n');
            let lines = one.lines.concat();
            let place = one.changes().filter(|_| !is_same);
            match place.and_then(|place| at.prints(path, Some(&place))) {
                Some(command) => format!("{head} … in part: `{command}`\n{lines}"),
                None => format!("{head}\n{lines}"),
            }
        });
        let plain: String = plain.collect();
        let printed = |text: &str| Chunk::with_numbers(text).len();
        Piece {
            grows: printed(&whole).saturating_sub(printed(&plain)),
            plain,
            whole,
            // Then nothing of it is left out.
            is_whole: is_same,
        }
    }
}

/// A change in its pieces.
pub(crate) struct Mixed<'d> {
    files: Vec<Mixable<'d>>,
}

/// The patch of a file.
enum Mixable<'d> {
    /// In its pieces.
    Pieces(InPieces<'d>),
    /// By its changed lines, since it has no pieces. It is cut where it differs from the one with whole functions.
    Plain {
        path: &'d str,
        text: &'d str,
        is_cut: bool,
    },
}

impl<'d> Mixed<'d> {
    /// With no function whole that can stand by its changed lines, whose heads name the command of `head` that prints a
    /// place.
    pub(crate) fn of(patches: Patches<'d>, head: &Head<'_>) -> Mixed<'d> {
        let (plain, whole) = (OfFile::all(patches.plain), OfFile::all(patches.whole));
        let is_same = plain.len() == whole.len();
        let mut whole = whole.iter();
        let files = plain.iter().map(|file| {
            let whole = whole.next().filter(|one| is_same && one.path == file.path);
            match whole.and_then(|whole| InPieces::of(file, whole, head)) {
                Some(pieces) => Mixable::Pieces(pieces),
                None => Mixable::Plain {
                    path: file.path,
                    text: file.text,
                    is_cut: whole.is_none_or(|whole| whole.text != file.text),
                },
            }
        });
        Mixed {
            files: files.collect(),
        }
    }

    /// Takes as many pieces whole as `left` bytes hold: code before tests, and of each the one that grows least first, so that
    /// the most stand whole.
    pub(crate) fn fill(&mut self, mut left: usize) {
        let files = self.files.iter_mut().filter_map(|file| match file {
            Mixable::Pieces(file) => Some(file),
            Mixable::Plain { .. } => None,
        });
        let pieces = files.flat_map(|file| {
            let is_test = file.path.is_test();
            file.pieces.iter_mut().map(move |piece| (is_test, piece))
        });
        let mut pieces: Vec<(bool, &mut Piece)> = pieces.collect();
        pieces.sort_by_key(|(is_test, piece)| (*is_test, piece.grows));
        for (_, piece) in pieces {
            if let Some(less) = left.checked_sub(piece.grows) {
                left = less;
                piece.is_whole = true;
            }
        }
    }

    /// The files of which something stands by its changed lines alone, each with how many pieces do.
    pub(crate) fn cut(&self) -> Vec<(&'d str, usize)> {
        let cut = self.files.iter().map(|file| match file {
            Mixable::Pieces(file) => {
                let cut = file.pieces.iter().filter(|piece| !piece.is_whole);
                (file.path, cut.count())
            }
            Mixable::Plain { path, is_cut, .. } => (*path, usize::from(*is_cut)),
        });
        cut.filter(|(_, count)| *count > 0).collect()
    }

    /// Its patches.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        for file in &self.files {
            match file {
                Mixable::Pieces(file) => {
                    text.push_str(file.head);
                    file.pieces
                        .iter()
                        .for_each(|piece| text.push_str(piece.text()));
                    text.push_str(file.behind);
                }
                Mixable::Plain { text: patch, .. } => text.push_str(patch),
            }
        }
        text
    }
}
