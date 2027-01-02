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

use co_core::{
    Sha,
    TestPath as _,
};

use super::{
    Git,
    Head,
    OfFile,
    items::{
        Cut,
        Item,
    },
    mixed::Placed,
};
use crate::kept::{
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
/// The bytes at most of the numbers of a place in a command, with the signs around them.
const PLACE: usize = 15;
/// The bytes that the line of a file takes beside its path and the commands.
const TOLD: usize = 80;
/// The part of the size of what left of a file that the names of its pieces take at most, one of so many: the largest are named,
/// the others counted.
const NAMES: usize = 8;
/// The bytes that these names may take in any file, though no more than half of what left.
const FEW: usize = 2_000;

/// The most bytes of a file that leaves whole by a line of its own without a command: with one that line is as long as the file.
const BRIEF: usize = 2_000;

/// What the commands that print what left are made of.
#[derive(Clone, Copy)]
pub(crate) struct Prints<'a> {
    pub(crate) head: &'a Head<'a>,
    pub(crate) git: Git<'a>,
    /// The commit where the change begins; none where it is not known.
    pub(crate) from: Option<&'a Sha>,
}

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
    const ALL: [Kind; 6] = [
        Kind::TestData,
        Kind::NewTest,
        Kind::Test,
        Kind::Data,
        Kind::NewCode,
        Kind::Code,
    ];

    /// Of a piece of the file at `path`, which `is_new` as a whole or stood there before in part.
    fn of(path: &str, is_new: bool) -> Kind {
        match (path.is_test(), Kind::is_data(path), is_new) {
            (true, true, _) => Kind::TestData,
            (true, false, true) => Kind::NewTest,
            (true, false, false) => Kind::Test,
            (false, true, _) => Kind::Data,
            (false, false, true) => Kind::NewCode,
            (false, false, false) => Kind::Code,
        }
    }

    /// Whether the file at `path` holds data or prose, by its name.
    fn is_data(path: &str) -> bool {
        // A name that git writes in quotes ends with one.
        let name = path.strip_suffix('"').unwrap_or(path);
        let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
        DATA.iter().any(|one| one.eq_ignore_ascii_case(ending))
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
    /// Whether its reader has it, so that nothing of it is printed.
    is_known: bool,
    /// Whether it stands by its name alone.
    has_left: bool,
}

impl Piece {
    fn of(path: &str, (number, chunk): (usize, &Placed<'_>), cut: Cut<'_>) -> Piece {
        let lines = cut.lines;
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
        let texts = own.iter().map(|(sign, text)| (*sign, text.as_str()));
        let loose = Item::named(texts.clone()).unwrap_or("blank lines");
        // Where no function is read, what stands at the margin begins one of its own.
        let inside = texts.clone().find(|(sign, _)| *sign != ' ');
        let inside = inside.filter(|(_, text)| text.starts_with([' ', '\t']));
        let inside = inside.filter(|_| !Kind::is_data(path) && !Item::is_read(path));
        let holder = inside.and_then(|_| chunk.function());
        let (holds, name) = match (cut.item, holder) {
            (Some(item), _) if cut.is_whole => ("", item.head.as_str()),
            (Some(item), _) => ("in ", item.head.as_str()),
            (None, Some(function)) => ("in ", function),
            (None, None) => ("", loose),
        };
        let name = &name[..name.floor_char_boundary(NAME)];
        let name = name.trim_end_matches([' ', '{']).replace('`', "'");
        Piece {
            chunk: number,
            place: start..start + stand,
            name: format!("{holds}{name}"),
            kind: Kind::of(path, cut.is_new),
            size: size.sum(),
            gone: first..last + usize::from(stand < own.len()),
            is_known: cut.is_known,
            has_left: false,
            lines,
        }
    }

    /// The bytes that are saved where its name alone stands below the line of its file at `path`, whose command gets its place.
    fn saves(&self, path: &str) -> usize {
        let told = self.name.len() + NAMED + path.len() + PLACE;
        self.size.saturating_sub(told)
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
        let items = text.map_or_else(Vec::new, |text| Item::all(file.path, text));
        let is_new = file.says("new file mode");
        let mut pieces: Vec<Piece> = Vec::new();
        for (number, chunk) in chunks.iter().enumerate() {
            let knows = |sign: char, number: usize| match sign {
                '-' => held.is_some_and(|held| held.has_gone(file.path, number)),
                _ => held.is_some_and(|held| held.has(file.path, number)),
            };
            let cut = Cut::all(chunk, &items, is_new, knows);
            pieces.extend(cut.map(|cut| Piece::of(file.path, (number, chunk), cut)));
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

    /// Has the pieces leave that left at the reader's look which is `held`.
    fn by(&mut self, held: &Held) {
        let path = self.file.path;
        for piece in &mut self.pieces {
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

    /// The bytes of what its reader has to read of it where it stands.
    fn size_standing(&self, git: Git<'_>) -> usize {
        if self.has_left {
            return 0;
        }
        let mut text = String::new();
        self.text(&mut text);
        let own = OfFile {
            path: self.file.path,
            text: &text,
        };
        own.laid(git).len().saturating_sub(self.known())
    }

    /// The bytes that its first piece costs which leaves: the line with the commands.
    fn opens(&self, Prints { head, git, .. }: Prints<'_>) -> usize {
        if self.pieces.iter().any(|piece| piece.has_left) {
            return 0;
        }
        let went = self.pieces.iter().any(|piece| !piece.gone.is_empty());
        let blobs = self.blobs().filter(|_| went);
        let went = blobs.map_or(0, |(old, new)| {
            old.len() + new.len() + git.to_string().len()
        });
        TOLD + self.file.path.len() + head.code().len() + went
    }

    /// The bytes that are saved where all of it leaves.
    fn saves(&mut self, prints: Prints<'_>) -> usize {
        let mut size = |has_left| {
            self.has_left = has_left;
            let told = self.told(prints, true).unwrap_or_default();
            self.size_standing(prints.git) + told.iter().map(String::len).sum::<usize>()
        };
        let leaves = size(true);
        size(false).saturating_sub(leaves)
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
    fn commands(&self, Prints { head, git, .. }: Prints<'_>) -> String {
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
        // Of a patch that is not read line by line nobody knows what went.
        let went = went || (self.pieces.is_empty() && !self.file.says("new file mode"));
        let old = self.blobs().filter(|_| went || is_gone);
        let old = old.map(|(old, new)| match is_gone {
            true => format!("`{git} show {old}`"),
            false => format!("with what went `{git} diff {old} {new}`"),
        });
        let commands: Vec<String> = code.into_iter().chain(old).collect();
        commands.join(", ")
    }

    /// Whether it leaves by a line without a command.
    fn is_brief(&self, prints: Prints<'_>) -> bool {
        self.has_left && self.size <= BRIEF && prints.from.is_some()
    }

    /// What its reader is told of what left: a line for the file with the commands, and below it one for each piece where
    /// `names` are wanted; none where nothing left.
    fn told(&self, prints: Prints<'_>, names: bool) -> Option<Vec<String>> {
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
        let path = self.file.path;
        let apart = match Kind::is_data(path) || Item::is_read(path) {
            true => "",
            false => ", its functions not told apart",
        };
        if self.is_brief(prints) {
            let largest = pieces.iter().max_by_key(|piece| piece.size);
            let largest = largest.filter(|_| names);
            let name = largest.map(|piece| format!(", `{}`", piece.name));
            return Some(vec![format!(
                "- {path}: {is_new}{what}, {} bytes{}\n",
                self.size,
                name.unwrap_or_default()
            )]);
        }
        let mut told = vec![format!(
            "\n{}: {is_new}{what}{apart}, {} bytes: {}\n",
            path,
            self.size_left(),
            self.commands(prints)
        )];
        if names {
            let size = self.size_left();
            // Of a small file the line above may be most of what it saves.
            let few =
                FEW.min(size.saturating_sub(told.iter().map(String::len).sum()) / 2);
            let mut left = (size / NAMES).max(few);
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
    /// What is told of each of them.
    told: Vec<Vec<String>>,
    /// What is told of those whose names have no room.
    more: String,
}

impl<'d> Left<'d> {
    /// The paths of the files of `diff` whose functions and types are looked for.
    pub(crate) fn reads<'a>(files: &'a [OfFile<'d>]) -> BTreeSet<&'d str> {
        let files = files.iter().filter(|file| !file.says("deleted file mode"));
        let paths = files.map(|file| file.path);
        paths.filter(|path| Item::is_read(path)).collect()
    }

    /// The `files` of a change, whose code is in `texts`, with as much of it as `most` bytes take together with the names of
    /// what left. Nothing leaves that the reader has by what is `held`.
    pub(crate) fn of(
        files: Vec<OfFile<'d>>,
        texts: &BTreeMap<String, String>,
        prints: Prints<'_>,
        held: Option<&Held>,
        most: usize,
    ) -> Left<'d> {
        let files = files.into_iter().map(|file| {
            let text = texts.get(file.path).map(String::as_str);
            InPieces::of(file, text, prints.git, held)
        });
        let mut left = Left {
            files: files.collect(),
            told: Vec::new(),
            more: String::new(),
        };
        loop {
            let told = left.files.iter().map(|file| file.told(prints, true));
            left.told = told.map(Option::unwrap_or_default).collect();
            let over = left.size(prints).saturating_sub(most);
            let mut kinds = Kind::ALL.into_iter();
            let mut leaves = |kind| {
                left.pieces_leave(kind, prints, over)
                    || left.files_leave(kind, prints, over)
            };
            if over == 0 || !kinds.any(&mut leaves) {
                left.shortens(over, prints);
                return left;
            }
        }
    }

    /// The bytes of what its reader has to read: what stands, and the names.
    fn size(&self, prints: Prints<'_>) -> usize {
        let stands = self.files.iter().map(|file| file.size_standing(prints.git));
        let told = self.told.iter().flatten().map(String::len);
        stands.chain(told).sum::<usize>() + self.above_briefs(prints).len()
    }

    /// Has pieces of `kind` leave, the largest first, until they save `over` bytes; whether one left. The next kind waits until
    /// the size is known again, since a file that leaves whole saves more than its pieces.
    fn pieces_leave(&mut self, kind: Kind, prints: Prints<'_>, mut over: usize) -> bool {
        let files = self.files.iter_mut().filter(|file| !file.has_left);
        let pieces = files.flat_map(|file| {
            let (path, opens) = (file.file.path, file.opens(prints));
            let pieces = file.pieces.iter_mut();
            let pieces = pieces
                .filter(move |piece| piece.kind == kind)
                .filter(|piece| !piece.has_left && !piece.is_known);
            pieces.map(move |piece| (piece.saves(path).saturating_sub(opens), piece))
        });
        let mut pieces: Vec<(usize, &mut Piece)> =
            pieces.filter(|(saves, _)| *saves > 0).collect();
        pieces.sort_by_key(|(saves, _)| Reverse(*saves));
        let leaves = !pieces.is_empty();
        for (saves, piece) in pieces {
            if over == 0 {
                break;
            }
            piece.has_left = true;
            over = over.saturating_sub(saves);
        }
        for file in &mut self.files {
            file.leaves_by_its_pieces();
        }
        leaves
    }

    /// Has whole files of `kind` leave that save something so, in the same order; whether one left.
    fn files_leave(&mut self, kind: Kind, prints: Prints<'_>, mut over: usize) -> bool {
        let files = self
            .files
            .iter_mut()
            .filter(|file| !file.has_left && !file.is_known() && file.kind() == kind);
        let mut files: Vec<(usize, &mut InPieces<'d>)> = files
            .map(|file| (file.saves(prints), file))
            .filter(|(saves, _)| *saves > 0)
            .collect();
        files.sort_by_key(|(saves, _)| Reverse(*saves));
        let leaves = !files.is_empty();
        for (saves, file) in files {
            if over == 0 {
                break;
            }
            file.has_left = true;
            over = over.saturating_sub(saves);
        }
        leaves
    }

    /// Takes `over` bytes off the list, one kind after the other in the order in which they leave, the smallest files first: of each
    /// kind the names of the pieces, then whole files, which are counted with the command that lists them.
    fn shortens(&mut self, mut over: usize, prints: Prints<'_>) {
        let mut order: Vec<usize> = (0..self.files.len()).collect();
        order.sort_by_key(|at| {
            let file = &self.files[*at];
            (file.kind(), file.size_left())
        });
        for kind in order
            .chunk_by(|one, next| self.files[*one].kind() == self.files[*next].kind())
        {
            for (keeps, at) in [1, 0]
                .into_iter()
                .flat_map(|keeps| kind.iter().map(move |at| (keeps, at)))
            {
                let told = &mut self.told[*at];
                if over > 0 && told.len() > keeps {
                    let goes = told.drain(keeps..).map(|line| line.len());
                    over = over.saturating_sub(goes.sum());
                }
            }
        }
        let files = self.files.iter().zip(&self.told);
        let more = files.filter(|(file, told)| told.is_empty() && file.size_left() > 0);
        let more = more.count();
        if more > 0 {
            let Prints { git, head, from } = prints;
            let lists = from.map(|from| {
                format!(
                    ": `{git} diff --stat {from} {}` lists them, and with `-- <path>` in place of `--stat` it prints one",
                    head.commit
                )
            });
            self.more = format!(
                "\n{more} files more, which have no room here by name{}\n",
                lists.unwrap_or_default()
            );
        }
    }

    /// What stands above the files that have a line alone: the command that prints each; empty where there are none.
    fn above_briefs(&self, prints: Prints<'_>) -> String {
        let Prints { head, git, from } = prints;
        let from = from.filter(|_| self.files.iter().any(|file| file.is_brief(prints)));
        from.map_or_else(String::new, |from| {
            format!(
                "\nSmall files, each printed by `{git} diff {from} {} -- <path>`:\n",
                head.commit
            )
        })
    }

    /// The list of what left.
    pub(crate) fn told(&self, prints: Prints<'_>) -> Vec<String> {
        let files = self.files.iter().zip(&self.told);
        let (briefs, others): (Vec<_>, Vec<_>) =
            files.partition(|(file, _)| file.is_brief(prints));
        let lines = |files: Vec<(&InPieces<'d>, &Vec<String>)>| {
            let lines = files.into_iter().flat_map(|(_, told)| told.clone());
            lines.collect::<Vec<String>>()
        };
        let mut told = lines(others);
        let briefs = lines(briefs);
        if !briefs.is_empty() {
            told.push(self.above_briefs(prints));
            told.extend(briefs);
        }
        told.extend((!self.more.is_empty()).then(|| self.more.clone()));
        told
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
        let mut pieces = self
            .pieces
            .iter()
            .filter(|piece| piece.saves(self.file.path) > 0);
        if is_new
            && self.kind() <= Kind::Data
            && self.pieces.iter().any(|one| one.has_left)
        {
            self.has_left |= pieces.all(|piece| piece.has_left);
        }
    }
}
