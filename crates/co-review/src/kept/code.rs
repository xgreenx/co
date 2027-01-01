//! Code that a conversation has read, and what of it stands otherwise in a folder now.

use std::{
    cell::RefCell,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    io,
    ops::Range,
    path::Path,
    rc::Rc,
};

use co_core::{
    Replace as _,
    Repo,
};
use co_sys::OwnFolder as _;
use serde::{
    Deserialize,
    Serialize,
};
use similar::{
    Algorithm,
    DiffTag,
    capture_diff_slices,
};

use super::{
    Chunk,
    Known,
    KnownPiece,
    Lines,
    Look,
    Numbers,
    Told,
    mark,
};

/// What one call printed of the code in a folder.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodeLook {
    /// The mark of the whole answer: who had that has read all of it.
    pub mark: String,
    /// The repository of the code: another one may have files at the same paths.
    pub repo: Repo,
    /// The files that it printed from, each as it stood then.
    texts: BTreeMap<String, String>,
    /// The lines that it printed itself, and the functions and types that its reader had whole with them.
    known: Known,
    /// The lists that its reader had with it; a look that was written without them holds none.
    #[serde(default)]
    lists: Vec<KnownList>,
}

/// A list that an answer holds beside the code.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct List {
    /// What names it where it stands above already.
    pub title: String,
    /// What stands before its lines where it is printed whole.
    pub head: String,
    /// How many it holds.
    pub count: usize,
    /// Those that have a line, each with its end; the others are counted alone.
    pub lines: Vec<String>,
}

impl List {
    /// All of it.
    pub fn text(&self) -> String {
        let mut text = self.head.clone() + &self.lines.concat();
        if self.is_cut() {
            text += &List::more(self.count - self.lines.len());
        }
        text
    }

    /// `lists` with as many of their lines as `room` bytes take, the same share for each; what one leaves goes to the next.
    pub fn within(lists: Vec<List>, mut room: usize) -> Vec<List> {
        let mut to_come = lists.len();
        let cut = lists.into_iter().map(|mut list| {
            let share = room / to_come.max(1);
            to_come = to_come.saturating_sub(1);
            let mut left =
                share.saturating_sub(list.head.len() + List::more(list.count).len());
            let fits = list.lines.iter().take_while(|line| {
                let rest = left.checked_sub(line.len());
                left = rest.unwrap_or_default();
                rest.is_some()
            });
            let fits = fits.count();
            list.lines.truncate(fits);
            room = room.saturating_sub(list.text().len());
            list
        });
        cut.collect()
    }

    /// The line that says how many `count` have none.
    pub(crate) fn more(count: usize) -> String {
        format!("- {count} more\n")
    }

    fn is_cut(&self) -> bool {
        self.count > self.lines.len()
    }

    /// What is new in it to a reader of `before`, the same list as it was.
    fn since(&self, before: &List) -> String {
        let List {
            title,
            count,
            lines,
            ..
        } = self;
        if (count, lines) == (&before.count, &before.lines) {
            return format!("\n### {title}: still the same {count} as above\n");
        }
        // What has no line in one of them neither came nor went for that.
        if self.is_cut() || before.is_cut() {
            return self.text();
        }
        let beside = |lines: &[String], others: &[String]| -> Vec<String> {
            let others: BTreeSet<&String> = others.iter().collect();
            let lines = lines.iter().filter(|line| !others.contains(line));
            lines.cloned().collect()
        };
        let came = beside(lines, &before.lines);
        let went = beside(&before.lines, lines);
        let same = count - came.len();
        let mut told =
            format!("\n### {title}: {count}, still the same as above: {same}\n");
        told += &came.concat();
        if !went.is_empty() {
            told += "Gone since:\n";
            told += &went.concat();
        }
        let text = self.text();
        if told.len() < text.len() { told } else { text }
    }
}

/// What the answer of a plain command, such as `sed` or `grep`, showed of files.
#[derive(Clone, Debug, Default)]
pub struct PlainRead {
    lines: Lines,
    /// The files as they stood then.
    texts: BTreeMap<String, String>,
}

impl PlainRead {
    /// Adds the `lines` of `file`, which holds `text`.
    pub fn add(
        &mut self,
        (file, text): (&str, &str),
        lines: impl IntoIterator<Item = usize>,
    ) {
        for line in lines {
            self.lines.add(file, line);
        }
        self.texts.insert(file.to_owned(), text.to_owned());
    }

    /// The lines that it showed, by the file.
    pub fn lines(&self) -> impl Iterator<Item = (&str, &BTreeSet<usize>)> {
        let files = self.lines.0.iter();
        files.map(|(file, lines)| (&**file, &lines.0))
    }

    /// Whether it showed `line` of `file`.
    pub(crate) fn has(&self, file: &str, line: usize) -> bool {
        self.lines.has(file, line)
    }

    /// Whether it showed nothing of any file.
    pub fn is_empty(&self) -> bool {
        self.lines.0.is_empty()
    }
}

/// A list that a reader had.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct KnownList {
    /// The file and the line then of the item that it is about; none where it is about none.
    of: Option<(String, usize)>,
    /// The name of that item; a list that was written without it may be about any of the file.
    name: Option<String>,
    list: List,
}

impl CodeLook {
    /// How the names of their files end, beside those of the looks at requests.
    pub const FILE: &str = "code";

    /// That of the answer `printed`, which told what `printing` holds of `texts` of `repo`.
    pub(crate) fn of(
        (repo, printed): (&Repo, &str),
        texts: &BTreeMap<String, String>,
        Printing { known, lists, .. }: Printing,
    ) -> CodeLook {
        let pieces = known.pieces.iter().map(|piece| &piece.file);
        let listed = lists.iter().filter_map(|list| Some(&list.of.as_ref()?.0));
        let files: BTreeSet<&String> = pieces.chain(listed).collect();
        let texts = texts.iter().filter(|(file, _)| files.contains(file));
        CodeLook {
            mark: mark(printed),
            repo: repo.clone(),
            texts: texts
                .map(|(file, text)| (file.clone(), text.clone()))
                .collect(),
            known,
            lists,
        }
    }

    /// That of the answer of a plain command, which showed what `read` holds of `repo`: `call` names it, since two answers may
    /// read the same.
    pub fn of_read(repo: &Repo, call: &str, read: &PlainRead) -> CodeLook {
        CodeLook {
            mark: mark(&format!("{call}\n{:?}", read.lines)),
            repo: repo.clone(),
            texts: read.texts.clone(),
            known: Known {
                lines: read.lines.clone(),
                ..Known::default()
            },
            lists: Vec::new(),
        }
    }

    /// Writes it to a file of its own in `folder`: calls run side by side.
    pub fn write(&self, folder: &Path) -> io::Result<()> {
        folder.make_own()?;
        let path = folder.join(format!("{}.{}", self.mark, CodeLook::FILE));
        path.replace_with(&serde_json::to_vec(self).map_err(io::Error::other)?)
    }

    /// That in the file at `path`.
    pub fn read(path: &Path) -> io::Result<CodeLook> {
        serde_json::from_slice(&fs::read(path)?).map_err(io::Error::other)
    }
}

impl Look {
    /// The files of which its reader has lines.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.known.lines.0.keys().map(String::as_str)
    }
}

impl Known {
    /// What it says of `file`, whose text was `text`.
    fn read(&self, file: &str, text: String) -> ReadFile {
        let pieces = self.pieces.iter().filter(|piece| piece.file == file);
        ReadFile {
            mark: mark(&text),
            text,
            lines: self.lines.0.get(file).cloned().unwrap_or_default(),
            pieces: pieces.map(|piece| piece.lines.clone()).collect(),
        }
    }
}

/// A file of which a conversation read lines.
#[derive(Clone, Debug)]
struct ReadFile {
    /// Its text then, with the mark of it.
    text: String,
    mark: String,
    lines: Numbers,
    /// Where the functions and types stood that its reader had then.
    pieces: Vec<Range<usize>>,
}

/// The changes between two texts, by their marks.
type Changes = BTreeMap<(String, String), Rc<Vec<Chunk>>>;

/// The code that stands in a conversation.
#[derive(Debug, Default)]
pub struct CodeAbove {
    /// What it read of each file, the last first.
    files: BTreeMap<String, Vec<ReadFile>>,
    /// The lists that it read, the last first, each with the mark of the text then of the file that holds its item.
    lists: Vec<(KnownList, Option<String>)>,
    /// The marks of the files as they stand now: each has one text for as long as this lives.
    marks: RefCell<BTreeMap<String, String>>,
    changes: RefCell<Changes>,
}

/// What a reader is told of lines of a file.
pub(crate) enum News {
    /// They had none of them, or not enough to tell what changed.
    Unread,
    /// Those that they have not read, each with its sign, and those that went; none where they have all.
    Since(Option<String>),
}

impl CodeAbove {
    /// Adds a look at code, which is older than those before it.
    pub fn add_code(&mut self, look: CodeLook) {
        let CodeLook {
            texts,
            known,
            lists,
            ..
        } = look;
        let mut marks = BTreeMap::new();
        for (file, text) in texts {
            let read = known.read(&file, text);
            marks.insert(file.clone(), read.mark.clone());
            self.files.entry(file).or_default().push(read);
        }
        self.lists.extend(lists.into_iter().map(|list| {
            let file = list.of.as_ref().map(|(file, _)| file);
            let mark = file.and_then(|file| marks.get(file)).cloned();
            (list, mark)
        }));
    }

    /// Adds what a look at a request, older than those before it, says of `file`, whose text it had was `text`.
    pub fn add_file(&mut self, look: &Look, file: &str, text: String) {
        let read = look.known.read(file, text);
        self.files.entry(file.to_owned()).or_default().push(read);
    }

    /// Whether there is nothing.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.lists.is_empty()
    }

    /// The last list there under `title` of the item `of`, wherever that stood then. There is none where a later one may
    /// be its own: one of its name whose line went since, or can't be followed as the file did not read then or now.
    fn list(&self, title: &str, of: Option<ItemAt<'_>>) -> Option<&List> {
        let mut lists = self.lists.iter().filter(|(one, _)| one.list.title == title);
        let Some(of) = of else {
            let last = lists.find(|(one, _)| one.of.is_none());
            return last.map(|(one, _)| &one.list);
        };
        for (one, mark) in lists {
            let Some((_, line)) = one.of.as_ref().filter(|(file, _)| file == of.file)
            else {
                continue;
            };
            let mark = mark.as_deref();
            match mark.and_then(|mark| self.line_now(of, mark, *line)) {
                Some(now) if now == of.line => return Some(&one.list),
                None if one.name.as_deref().is_none_or(|name| name == of.name) => {
                    return None;
                }
                _ => {}
            }
        }
        None
    }

    /// Whether its reader has all of `lines` of the file at `path`, as it stands with `text` now.
    pub(crate) fn holds(&self, (path, text): (&str, &str), lines: &Range<usize>) -> bool {
        let news = self.tells((path, text), lines, &mut Lines::default());
        matches!(news, News::Since(None))
    }

    /// Whether `list`, which is of no item, tells its reader anything.
    pub fn lacks(&self, list: &List) -> bool {
        self.lacks_of(list, None)
    }

    /// Whether `list` of the item `of` tells its reader anything.
    pub(crate) fn lacks_of(&self, list: &List, of: Option<ItemAt<'_>>) -> bool {
        let before = self.list(&list.title, of);
        before.is_none_or(|before| {
            (before.count, &before.lines) != (list.count, &list.lines)
        })
    }

    /// Where `line` of the text with the mark `then` stands now in the file of the item `of`; none where it went, or where the
    /// file does not read.
    fn line_now(&self, of: ItemAt<'_>, then: &str, line: usize) -> Option<usize> {
        let text = of.text?;
        let mut read = self.files.get(of.file).into_iter().flatten();
        let read = read.find(|read| read.mark == then)?;
        let now = self.mark_now(of.file, text);
        let changes = self.changes((&read.mark, &read.text), (&now, text));
        changes.moved(line)
    }

    /// The mark of the file at `path`, which holds `text` now.
    fn mark_now(&self, path: &str, text: &str) -> String {
        let mut marks = self.marks.borrow_mut();
        let now = marks.entry(path.to_owned()).or_insert_with(|| mark(text));
        now.clone()
    }

    /// What is new in `lines` of the file at `path`, which holds `text` now. What it tells goes to `shown`,
    /// and nothing that stands there already is told again.
    pub(crate) fn tells(
        &self,
        (path, text): (&str, &str),
        lines: &Range<usize>,
        shown: &mut Lines,
    ) -> News {
        let Some(read) = self.files.get(path) else {
            return News::Unread;
        };
        let now = self.mark_now(path, text);
        let now = (now.as_str(), text);
        let changed = |read: &ReadFile| self.changes((&read.mark, &read.text), now);
        let stands: Vec<Rc<Vec<Chunk>>> = read.iter().map(changed).collect();
        // The last look at all of it says what went. Who read it in pieces has it only where none of them changed.
        let mut each = read.iter().zip(&stands).enumerate();
        let whole = each.find_map(|(nth, (read, changes))| {
            let holds = |one: &&Range<usize>| {
                let at = changes.place(one);
                at.is_some_and(|at| at.start <= lines.start && lines.end <= at.end)
            };
            Some((nth, read.pieces.iter().find(holds)?))
        });
        let nothing = Rc::new(Vec::new());
        let carried =
            |read: &[ReadFile], changes: &[Rc<Vec<Chunk>>]| -> BTreeSet<usize> {
                let each = read.iter().zip(changes);
                each.flat_map(|(read, changes)| read.lines.carried(changes))
                    .collect()
            };
        let (held, had, changes) = match whole {
            Some((last, piece)) => {
                let (one, older) = (&read[last], &read[last + 1..]);
                let mut had = one.lines.0.clone();
                for before in older {
                    let then = (&*one.mark, &*one.text);
                    let changes = self.changes((&before.mark, &before.text), then);
                    had.extend(before.lines.carried(&changes));
                }
                // An older look counts by what this one left of it: it told of what went, which may be back.
                let mut held = carried(&read[..last], &stands[..last]);
                held.extend(had.iter().filter_map(|line| stands[last].moved(*line)));
                // What went beside it was of another one.
                had.retain(|line| piece.contains(line));
                (held, had, &stands[last])
            }
            None => {
                let held = carried(read, &stands);
                let touches = |changes: &Rc<Vec<Chunk>>| {
                    let mut chunks = changes.iter();
                    chunks.any(|one| {
                        one.new.start <= lines.end && lines.start <= one.new.end
                    })
                };
                if lines.clone().all(|line| !held.contains(&line))
                    || stands.iter().any(touches)
                {
                    return News::Unread;
                }
                (held, BTreeSet::new(), &nothing)
            }
        };
        let mut told = Told::default();
        let goes = |told: &mut Told, at: usize, is_first: bool| {
            let here = changes
                .iter()
                .filter(|one| one.new.start == at || (is_first && one.new.contains(&at)));
            for chunk in here {
                let gone = chunk.numbered().filter(|(sign, ..)| *sign == '-');
                let gone = gone.filter(|(_, number, ..)| had.contains(number));
                told.run(
                    gone.map(|(_, number, _, line)| (number, line)).collect(),
                    at,
                );
            }
        };
        // What went is told with what came in its place, also where a look at a part of it held that.
        let replaces = |number: usize| {
            let mut chunks = changes.iter().filter(|one| one.new.contains(&number));
            chunks.any(|one| one.old.clone().any(|line| had.contains(&line)))
        };
        let numbered = (1..).zip(text.lines()).skip(lines.start.saturating_sub(1));
        for (number, line) in numbered.take(lines.len()) {
            goes(&mut told, number, number == lines.start);
            if (!held.contains(&number) || replaces(number)) && shown.add(path, number) {
                let came = changes.iter().any(|one| one.new.contains(&number));
                told.stands(number, if came { '+' } else { ' ' }, line);
            }
        }
        let mut ends = changes.iter().filter(|one| one.new.is_empty());
        if ends.any(|one| one.new.start == lines.end) {
            goes(&mut told, lines.end, false);
        }
        News::Since(told.done())
    }

    /// What changed between two texts, each with its mark.
    fn changes(&self, old: (&str, &str), new: (&str, &str)) -> Rc<Vec<Chunk>> {
        let key = (old.0.to_owned(), new.0.to_owned());
        let mut known = self.changes.borrow_mut();
        let changes = known
            .entry(key)
            .or_insert_with(|| Rc::new(Chunk::between(old.1, new.1)));
        Rc::clone(changes)
    }
}

impl Chunk {
    /// Those that make `new` of `old`.
    pub(crate) fn between(old: &str, new: &str) -> Vec<Chunk> {
        if old == new {
            return Vec::new();
        }
        let (old, new): (Vec<&str>, Vec<&str>) =
            (old.lines().collect(), new.lines().collect());
        let steps = capture_diff_slices(Algorithm::Myers, &old, &new);
        let steps = steps.iter().filter(|step| step.tag() != DiffTag::Equal);
        steps
            .map(|step| {
                let (went, came) = (step.old_range(), step.new_range());
                let signed = |sign: char, lines: &[&str]| -> Vec<(char, String)> {
                    lines
                        .iter()
                        .map(|line| (sign, (*line).to_owned()))
                        .collect()
                };
                let gone = signed('-', &old[went.clone()]);
                Chunk {
                    old: went.start + 1..went.end + 1,
                    new: came.start + 1..came.end + 1,
                    lines: [gone, signed('+', &new[came])].concat(),
                }
            })
            .collect()
    }
}

/// Where lines stand after changes.
pub(crate) trait Moves {
    /// The number that `line` has then; none where it went.
    fn moved(&self, line: usize) -> Option<usize>;

    /// Where `lines` stand then, with what came into their place; none where all went.
    fn place(&self, lines: &Range<usize>) -> Option<Range<usize>>;
}

impl Moves for [Chunk] {
    fn moved(&self, line: usize) -> Option<usize> {
        if self.iter().any(|chunk| chunk.old.contains(&line)) {
            return None;
        }
        let before = self.iter().rev().find(|chunk| chunk.old.end <= line);
        Some(before.map_or(line, |chunk| line - chunk.old.end + chunk.new.end))
    }

    fn place(&self, lines: &Range<usize>) -> Option<Range<usize>> {
        let stand = lines.clone().filter_map(|line| self.moved(line));
        let came = self
            .iter()
            .filter(|chunk| chunk.old.start < lines.end && lines.start < chunk.old.end);
        let all = stand.chain(came.flat_map(|chunk| chunk.new.clone()));
        let (first, last) = all.fold((usize::MAX, 0), |(first, last), line| {
            (first.min(line), last.max(line))
        });
        (first <= last).then(|| first..last + 1)
    }
}

impl Numbers {
    /// Those that still stand after `changes`, each by its number then.
    fn carried<'n>(&'n self, changes: &'n [Chunk]) -> impl Iterator<Item = usize> {
        self.0.iter().filter_map(|line| changes.moved(*line))
    }
}

/// Where an item stands now.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ItemAt<'a> {
    pub(crate) name: &'a str,
    pub(crate) file: &'a str,
    /// The text of the file; none where it does not read.
    pub(crate) text: Option<&'a str>,
    pub(crate) line: usize,
}

/// What a call prints of code, as it goes on.
#[derive(Debug, Default)]
pub(crate) struct Printing {
    /// What it told beside the lines.
    pub(crate) known: Known,
    /// The lists that its reader has with it.
    pub(crate) lists: Vec<KnownList>,
    /// Whether it left something out that stands above, or told what changed.
    pub(crate) spares: bool,
}

impl Printing {
    /// Its reader has all of `piece` now.
    pub(crate) fn has(&mut self, piece: KnownPiece) {
        self.known.pieces.push(piece);
    }

    /// `list`, which is about the item `of`, as far as it is new to a reader of what is `above`.
    pub(crate) fn list(
        &mut self,
        above: Option<&CodeAbove>,
        of: Option<ItemAt<'_>>,
        list: List,
    ) -> String {
        let whole = list.text();
        let before = above.and_then(|above| above.list(&list.title, of));
        let told = before.map_or_else(|| whole.clone(), |before| list.since(before));
        self.spares |= told != whole;
        self.lists.push(KnownList {
            of: of.map(|of| (of.file.to_owned(), of.line)),
            name: of.map(|of| of.name.to_owned()),
            list,
        });
        told
    }
}
