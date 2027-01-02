//! What a change longer than a review leaves out of its patches: each piece is named with its place and its size.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt::Write as _,
    ops::Range,
};

use co_callers::RustItems;
use co_core::TestPath as _;
use co_lints::Script;

use super::{
    Git,
    Head,
    OfFile,
    Outside,
    mixed::Placed,
};
use crate::kept::{
    Chunk,
    Held,
    Said,
};

/// What the names of files end with that hold data or prose. Any other file counts as code, which leaves later.
const DATA: [&str; 10] = [
    "b64", "csv", "hex", "html", "json", "lock", "md", "snap", "svg", "txt",
];
/// The most bytes of the line of code that names a piece: the whole head of most functions, and of each test its full name.
const NAME: usize = 200;
/// The bytes at most that the name of a piece takes beside the line of code in it: its place, its size and the marks.
const NAMED: usize = 50;
/// The part of the size of what left of a file that the names of its pieces take at most, one of so many: the largest are named,
/// the others counted.
const NAMES: usize = 8;
/// The bytes that these names may take in any file, though no more than half of what left.
const FEW: usize = 2_000;

/// What a piece is, in the order in which they leave: readers of earlier reviews asked least for the first.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    TestData,
    NewTest,
    Test,
    Data,
    NewCode,
    Code,
}

impl Kind {
    /// Of a piece of the file at `path`, which `is_new` as a whole or stood there before in part.
    fn of(path: &str, is_new: bool) -> Kind {
        // A name that git writes in quotes ends with one.
        let name = path.strip_suffix('"').unwrap_or(path);
        let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
        let is_data = DATA.iter().any(|one| one.eq_ignore_ascii_case(ending));
        match (path.is_test(), is_data, is_new) {
            (true, true, _) => Kind::TestData,
            (true, false, true) => Kind::NewTest,
            (true, false, false) => Kind::Test,
            (false, true, _) => Kind::Data,
            (false, false, true) => Kind::NewCode,
            (false, false, false) => Kind::Code,
        }
    }
}

/// A function, a type, or the lines between two of them.
struct Piece {
    /// Which chunk of the file holds it.
    chunk: usize,
    /// Which lines of the chunk it takes.
    lines: Range<usize>,
    /// Their numbers after the change; empty where nothing of it stands then.
    place: Range<usize>,
    name: String,
    kind: Kind,
    /// Its bytes as they are printed.
    size: usize,
    /// The numbers before the change of the lines that went, from the first to the last; empty where none did.
    gone: Range<usize>,
    /// Whether its reader has something of it, so that only what is new of it is told.
    is_known: bool,
    /// Whether it stands by its name alone.
    has_left: bool,
}

impl Piece {
    fn of(
        path: &str,
        (number, chunk): (usize, &Placed<'_>),
        (lines, is_new): (Range<usize>, bool),
    ) -> Piece {
        let own = &chunk.chunk.lines[lines.clone()];
        let numbered = chunk.chunk.numbered().skip(lines.start);
        let numbered: Vec<(char, usize, usize)> = numbered
            .take(lines.len())
            .map(|(sign, number, at, _)| (sign, number, at))
            .collect();
        let mut gone = numbered.iter().filter(|(sign, ..)| *sign == '-');
        let first = gone.next().map_or(0, |(_, number, _)| *number);
        let last = gone.next_back().map_or(first, |(_, number, _)| *number);
        let start = numbered.first().map_or(0, |(.., at)| *at);
        let stand = own.iter().filter(|(sign, _)| *sign != '-').count();
        let texts = chunk.lines[lines.clone()].iter().zip(&numbered);
        let size = texts.map(|(text, (sign, _, at))| match sign {
            '-' => text.len(),
            _ => text.len() + at.to_string().len(),
        });
        Piece {
            chunk: number,
            place: start..start + stand,
            name: Chunk::name_of(own, NAME)
                .trim_end_matches([' ', '{'])
                .replace('`', "'"),
            kind: Kind::of(path, is_new),
            size: size.sum(),
            gone: first..last + usize::from(stand < own.len()),
            is_known: false,
            has_left: false,
            lines,
        }
    }

    /// The bytes that are saved where its name alone stands.
    fn saves(&self) -> usize {
        self.size.saturating_sub(self.name.len() + NAMED)
    }

    /// What its reader is told of it, without its place, which moves.
    fn said<'a>(&self, path: &'a str) -> Said<'a> {
        Said {
            path,
            line: self.place.start,
            said: format!("left out: {}", self.name),
        }
    }

    fn line(&self) -> String {
        let places = match self.place.len() {
            0 => format!("gone from before line {}", self.place.start),
            1 => format!("line {}", self.place.start),
            _ => format!("lines {}-{}", self.place.start, self.place.end - 1),
        };
        format!("- `{}` {places}, {} bytes\n", self.name, self.size)
    }
}

/// The patch of a file by its pieces.
struct InPieces<'d> {
    file: OfFile<'d>,
    chunks: Vec<Placed<'d>>,
    /// What git says behind the last chunk.
    behind: &'d str,
    /// Empty where the patch is not read line by line: then the file leaves as a whole or not at all.
    pieces: Vec<Piece>,
    size: usize,
    /// Whether all of it stands by its name alone.
    has_left: bool,
}

impl<'d> InPieces<'d> {
    /// That of `file`, whose code is `text` after the change, for a reader with what is `held`.
    fn of(
        file: OfFile<'d>,
        text: Option<&str>,
        git: Git<'_>,
        held: Option<&Held>,
    ) -> InPieces<'d> {
        let placed = file.lines().map(|_| Placed::all(file.text));
        // A chunk whose lines are not all told apart is not cut.
        let placed = placed.filter(|(chunks, _)| {
            let mut chunks = chunks.iter();
            chunks.all(|chunk| chunk.lines.len() == chunk.chunk.lines.len())
        });
        let (chunks, behind) = placed.unwrap_or_default();
        let items = text.map_or_else(Vec::new, |text| InPieces::items(file.path, text));
        let is_new = file.says("new file mode");
        let mut pieces: Vec<Piece> = Vec::new();
        for (number, chunk) in chunks.iter().enumerate() {
            let cut = InPieces::cut(chunk, &items, is_new);
            pieces.extend(cut.map(|part| Piece::of(file.path, (number, chunk), part)));
        }
        let size = file.laid(git).len();
        let mut of = InPieces {
            file,
            chunks,
            behind,
            pieces,
            size,
            has_left: false,
        };
        if let Some(held) = held {
            of.by(held);
        }
        of
    }

    /// The lines of each function and type in `text`, the file at `path`; none for a language that is not read here.
    fn items(path: &str, text: &str) -> Vec<Range<usize>> {
        let number = |line: u32| usize::try_from(line).unwrap_or(usize::MAX);
        if path.ends_with(".rs") {
            let RustItems(items) = RustItems::of(text);
            let items = items.into_iter();
            return items
                .map(|lines| number(*lines.start())..number(*lines.end()) + 1)
                .collect();
        }
        let outside = Outside::of(path, text);
        let mut items = Vec::new();
        let mut line = 1;
        let last = u32::try_from(text.lines().count()).unwrap_or(u32::MAX);
        while Script::is_at(path) && line <= last {
            line = match outside.statement(line) {
                Some(lines) if lines.end > line => {
                    items.push(number(lines.start)..number(lines.end));
                    lines.end
                }
                _ => line + 1,
            };
        }
        items
    }

    /// The lines of `chunk` by the `items` that they stand in, each with whether all of it is new. What stands in no item of a
    /// new file, such as its first comment and its imports, tells what the file is for and is none of the new ones.
    fn cut(
        chunk: &Placed<'_>,
        items: &[Range<usize>],
        is_new: bool,
    ) -> impl Iterator<Item = (Range<usize>, bool)> {
        let numbered: Vec<(char, usize, bool)> = chunk
            .chunk
            .numbered()
            .map(|(sign, _, at, text)| (sign, at, text.trim().is_empty()))
            .collect();
        let of = |at: usize| {
            let after = items.partition_point(|item| item.end <= at);
            items
                .get(after)
                .filter(|item| item.contains(&at))
                .map(|_| after)
        };
        let mut cut: Vec<(Range<usize>, Option<usize>)> = Vec::new();
        for (line, (_, at, is_blank)) in numbered.iter().enumerate() {
            let item = of(*at);
            match cut.last_mut() {
                // Blank lines behind a function go with it.
                Some((lines, last)) if *last == item || (item.is_none() && *is_blank) => {
                    lines.end = line + 1;
                }
                _ => cut.push((line..line + 1, item)),
            }
        }
        cut.into_iter().map(move |(lines, item)| {
            let own = &numbered[lines.clone()];
            let begins = item.and_then(|item| items.get(item)).is_some_and(|item| {
                own.first().is_some_and(|(_, at, _)| *at == item.start)
                    && own.last().is_some_and(|(_, at, _)| *at + 1 >= item.end)
            });
            // Git may take the last bracket of the function before for that of this one.
            let code = own.iter().rposition(|(.., is_blank)| !is_blank);
            let code = own.get(..code.unwrap_or_default()).unwrap_or_default();
            let is_added = code.iter().all(|(sign, ..)| *sign == '+');
            let is_item = item.is_some() || items.is_empty();
            (lines, (is_new && is_item) || (begins && is_added))
        })
    }

    /// Has the pieces leave that left at the reader's look which is `held`, and those stay of which they have something.
    fn by(&mut self, held: &Held) {
        let path = self.file.path;
        for piece in &mut self.pieces {
            piece.is_known =
                held.has_of(path, &piece.place) || held.has_gone(path, &piece.gone);
            piece.has_left = !piece.is_known
                && held.knows_of(&piece.said(path))
                && !held.changed(path, &piece.place);
        }
        let all = 1..usize::MAX;
        self.has_left = held.knows_of(&self.said()) && !held.changed(path, &all);
    }

    /// What its reader is told of a file of which nothing stands.
    fn said(&self) -> Said<'d> {
        Said {
            path: self.file.path,
            line: 1,
            said: "left out whole".to_owned(),
        }
    }

    fn is_known(&self) -> bool {
        self.pieces.iter().any(|piece| piece.is_known)
    }

    /// What it is as a whole: what would leave last of it.
    fn kind(&self) -> Kind {
        let kinds = self.pieces.iter().map(|piece| piece.kind);
        kinds.max().unwrap_or(Kind::of(self.file.path, false))
    }

    /// The bytes of it that its reader has, as far as its pieces tell.
    fn known(&self) -> usize {
        let known = self.pieces.iter().filter(|piece| piece.is_known);
        known.map(|piece| piece.size).sum()
    }

    /// The patch without what left.
    fn text(&self, text: &mut String) {
        if self.has_left {
            return;
        }
        let left = self.pieces.iter().filter(|piece| piece.has_left).count();
        if left == 0 {
            text.push_str(self.file.text);
            return;
        }
        text.push_str(self.file.head());
        let _ = writeln!(text, "{left} places of it stand above by their names alone");
        for (number, chunk) in self.chunks.iter().enumerate() {
            let own = self.pieces.iter().filter(|piece| piece.chunk == number);
            let stand: Vec<&Piece> = own.filter(|piece| !piece.has_left).collect();
            let runs = stand.chunk_by(|one, next| one.lines.end == next.lines.start);
            for run in runs {
                if let [first, .., last] | [first @ last] = run {
                    let lines = first.lines.start..last.lines.end;
                    let function = chunk.function().unwrap_or_default();
                    text.push_str(&chunk.part(lines, function));
                }
            }
        }
        text.push_str(self.behind);
    }

    /// Its pieces that stand by their names alone.
    fn left(&self) -> impl Iterator<Item = &Piece> {
        let pieces = self.pieces.iter();
        pieces.filter(|piece| self.has_left || piece.has_left)
    }

    /// The bytes of it that do.
    fn size_left(&self) -> usize {
        match self.has_left {
            true => self.size,
            false => self.left().map(|piece| piece.size).sum(),
        }
    }

    /// The blobs of the file before and after the change, as git names them.
    fn blobs(&self) -> Option<(&'d str, &'d str)> {
        let mut lines = self.file.head().lines();
        let blobs = lines.find_map(|line| line.strip_prefix("index "))?;
        blobs.split(' ').next()?.split_once("..")
    }

    /// The commands that print what left: that of `head` for what stands after the change, and git's for what went.
    fn commands(&self, head: &Head<'_>, git: Git<'_>) -> String {
        let mut places: Vec<Range<usize>> = Vec::new();
        for piece in self.left() {
            match places.last_mut() {
                Some(last) if last.end == piece.place.start => {
                    last.end = piece.place.end;
                }
                _ => places.push(piece.place.clone()),
            }
        }
        places.retain(|place| !place.is_empty());
        let path = self.file.path;
        let places = places.iter().map(|place| match place.len() {
            1 => format!("{path}:{}", place.start),
            _ => format!("{path}:{}-{}", place.start, place.end - 1),
        });
        let mut words: Vec<String> = places.collect();
        let is_gone = self.file.says("deleted file mode");
        if self.pieces.is_empty() && !is_gone {
            words.push(path.to_owned());
        }
        let words: Option<Vec<_>> = words
            .iter()
            .map(|word| shlex::try_quote(word).ok())
            .collect();
        let words = words.filter(|words| !words.is_empty());
        let code = words.map(|words| format!("`{} {}`", head.code(), words.join(" ")));
        let went = self.left().any(|piece| !piece.gone.is_empty());
        let old = self.blobs().filter(|_| went || is_gone);
        let old = old.map(|(old, new)| match is_gone {
            true => format!("`{git} show {old}`"),
            false => format!("with what went `{git} diff {old} {new}`"),
        });
        let commands: Vec<String> = code.into_iter().chain(old).collect();
        commands.join(", ")
    }

    /// What its reader is told of what left: a line for the file with the commands, and below it one for each piece where
    /// `names` are wanted; none where nothing left.
    fn told(&self, head: &Head<'_>, git: Git<'_>, names: bool) -> Option<Vec<String>> {
        let pieces: Vec<&Piece> = self.left().collect();
        if pieces.is_empty() && !self.has_left {
            return None;
        }
        let what = match self.has_left {
            true => "all of it".to_owned(),
            false => format!("{} of its places", pieces.len()),
        };
        let is_new = match self.file.says("new file mode") {
            true => "new, ",
            false => "",
        };
        let mut told = vec![format!(
            "\n{}: {is_new}{what}, {} bytes: {}\n",
            self.file.path,
            self.size_left(),
            self.commands(head, git)
        )];
        if names {
            let mut left = (self.size_left() / NAMES).max(FEW.min(self.size_left() / 2));
            let mut largest: Vec<(usize, String)> = pieces
                .iter()
                .map(|piece| piece.line())
                .enumerate()
                .collect();
            largest.sort_by_key(|(at, _)| Reverse(pieces[*at].size));
            largest.retain(|(_, line)| match left.checked_sub(line.len()) {
                Some(less) => {
                    left = less;
                    true
                }
                None => false,
            });
            largest.sort_by_key(|(at, _)| *at);
            let more = pieces.len() - largest.len();
            told.extend(largest.into_iter().map(|(_, line)| line));
            if more > 0 {
                told.push(format!("- {more} smaller ones more\n"));
            }
        }
        Some(told)
    }
}

/// A change that leaves something out.
pub(crate) struct Left<'d> {
    files: Vec<InPieces<'d>>,
    /// The list of what left, and its bytes.
    pub(crate) told: Vec<String>,
}

impl<'d> Left<'d> {
    /// The paths of the files of `diff` whose functions and types are looked for.
    pub(crate) fn reads<'a>(files: &'a [OfFile<'d>]) -> BTreeSet<&'d str> {
        let files = files.iter().filter(|file| !file.says("deleted file mode"));
        let paths = files.map(|file| file.path);
        paths
            .filter(|path| path.ends_with(".rs") || Script::is_at(path))
            .collect()
    }

    /// The `files` of a change, whose code is in `texts`, with as much of it as `most` bytes take together with the names of
    /// what left. Nothing leaves of which the reader has something by what is `held`.
    pub(crate) fn of(
        files: Vec<OfFile<'d>>,
        texts: &BTreeMap<String, String>,
        (head, git): (&Head<'_>, Git<'_>),
        held: Option<&Held>,
        most: usize,
    ) -> Left<'d> {
        let files = files.into_iter().map(|file| {
            let text = texts.get(file.path).map(String::as_str);
            InPieces::of(file, text, git, held)
        });
        let mut left = Left {
            files: files.collect(),
            told: Vec::new(),
        };
        loop {
            left.told = left.names(head, git, true);
            let over = left.size(git).saturating_sub(most);
            if over == 0 || !(left.pieces_leave(over) || left.file_leaves(over)) {
                break;
            }
        }
        if left.size(git) > most {
            left.told = left.names(head, git, false);
            left.shortens(git, most);
        }
        left
    }

    /// The bytes of what its reader has to read: what stands, and the names.
    fn size(&self, git: Git<'_>) -> usize {
        let stands = self.files.iter().filter(|file| !file.has_left);
        let stands = stands.map(|file| {
            let mut text = String::new();
            file.text(&mut text);
            let own = OfFile {
                path: file.file.path,
                text: &text,
            };
            own.laid(git).len().saturating_sub(file.known())
        });
        let told = self.told.iter().map(String::len);
        stands.chain(told).sum()
    }

    /// Has pieces of the first kind that has any leave, the largest first, until they save `over` bytes; whether one left. The
    /// next kind waits until the size is known again, since a file that leaves whole saves more than its pieces.
    fn pieces_leave(&mut self, mut over: usize) -> bool {
        let files = self.files.iter_mut().filter(|file| !file.has_left);
        let pieces = files.flat_map(|file| &mut file.pieces);
        let mut pieces: Vec<(usize, &mut Piece)> = pieces
            .filter(|piece| !piece.has_left && !piece.is_known)
            .map(|piece| (piece.saves(), piece))
            .filter(|(saves, _)| *saves > 0)
            .collect();
        pieces.sort_by_key(|(saves, piece)| (piece.kind, Reverse(*saves)));
        let first = pieces.first().map(|(_, piece)| piece.kind);
        let mut leaves = false;
        for (saves, piece) in pieces {
            if over == 0 || Some(piece.kind) != first {
                break;
            }
            piece.has_left = true;
            over = over.saturating_sub(saves);
            leaves = true;
        }
        for file in &mut self.files {
            file.leaves_by_its_pieces();
        }
        leaves
    }

    /// Has whole files leave, in the same order, whose pieces are too small to leave by themselves; whether one left.
    fn file_leaves(&mut self, mut over: usize) -> bool {
        let files = self.files.iter_mut();
        let mut files: Vec<&mut InPieces<'d>> = files
            .filter(|file| !file.has_left && !file.is_known())
            .collect();
        files.sort_by_key(|file| (file.kind(), Reverse(file.size)));
        let mut leaves = false;
        for file in files {
            if over == 0 {
                break;
            }
            over = over.saturating_sub(file.size);
            file.has_left = true;
            leaves = true;
        }
        leaves
    }

    /// The names of what left.
    fn names(&self, head: &Head<'_>, git: Git<'_>, pieces: bool) -> Vec<String> {
        let files = self.files.iter();
        files
            .filter_map(|file| file.told(head, git, pieces))
            .flatten()
            .collect()
    }

    /// Cuts the list to what `most` bytes take, and counts the rest.
    fn shortens(&mut self, git: Git<'_>, most: usize) {
        let all = self.told.len();
        let mut over = self.size(git).saturating_sub(most);
        while over > 0
            && let Some(last) = self.told.pop()
        {
            over = over.saturating_sub(last.len());
        }
        let more = all - self.told.len();
        if more > 0 {
            let more = format!("\n{more} files more, which have no room here by name\n");
            self.told.push(more);
        }
    }

    /// The patches without what left.
    pub(crate) fn text(&self) -> String {
        let mut text = String::new();
        self.files.iter().for_each(|file| file.text(&mut text));
        text
    }

    /// How many files have something that left, and the bytes of it.
    pub(crate) fn count(&self) -> (usize, usize) {
        let sizes = self.files.iter().map(InPieces::size_left);
        let sizes: Vec<usize> = sizes.filter(|size| *size > 0).collect();
        (sizes.len(), sizes.iter().sum())
    }

    /// What its reader knows to be left out once they have the list.
    pub(crate) fn said(&self) -> impl Iterator<Item = Said<'d>> {
        self.files.iter().flat_map(|file| {
            let pieces = file.left().map(|piece| piece.said(file.file.path));
            pieces.chain(file.has_left.then(|| file.said()))
        })
    }
}

impl InPieces<'_> {
    /// A new file of tests or data leaves with what stands between its pieces, once each has left whose name saves something.
    fn leaves_by_its_pieces(&mut self) {
        let is_new = self.file.says("new file mode");
        let mut pieces = self.pieces.iter().filter(|piece| piece.saves() > 0);
        if is_new
            && self.kind() <= Kind::Data
            && self.pieces.iter().any(|one| one.has_left)
        {
            self.has_left |= pieces.all(|piece| piece.has_left);
        }
    }
}
