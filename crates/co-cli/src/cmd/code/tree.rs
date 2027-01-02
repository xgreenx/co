//! The files that `co code` reads: those of a folder as they stand, or those of a commit.

use std::{
    borrow::Cow,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fs,
    io::ErrorKind,
    path::{
        Component,
        Path,
        PathBuf,
    },
    slice,
    time::Duration,
};

use co_callers::MOST_TEXT;
use co_core::{
    Done,
    Globs,
    IfThere as _,
    Refusal,
    RunError,
    Sha,
    Wording,
};
use co_run::LentRepo;

use super::here;

/// Whose files are read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Tree {
    /// The clone's folder.
    Folder,
    /// A commit of it.
    Commit(Sha),
}

/// The most files that one question to git names: a system takes a command of some length alone.
const NAMED: usize = 2_000;

/// How long git may take for one question about all commits of a clone.
const HISTORY: Duration = Duration::from_secs(60);
/// The most bytes of its answer, which is held in memory.
const MOST_HISTORY: u64 = 1 << 30;

/// What the system says of a name that no file can have: one that is too long, that goes on below a file, or that holds a zero byte.
const NO_NAME: [ErrorKind; 3] = [
    ErrorKind::InvalidFilename,
    ErrorKind::NotADirectory,
    ErrorKind::InvalidInput,
];

/// Where alone somebody looks.
pub(crate) struct Within {
    /// The files, folders and patterns, as they were typed; none where it is all but what is left out.
    pub(crate) places: Vec<String>,
    /// What is left out of them.
    pub(crate) left_out: Vec<LeftOut>,
    /// Those that hold no file, beside others that do.
    pub(crate) empty: Vec<String>,
    /// The files of the tree that these hold.
    pub(crate) files: BTreeSet<String>,
    /// The same places as git reads them, of a commit too that holds other files there.
    pub(crate) paths: Vec<String>,
    /// Those of the files that git does not track, which are code.
    untracked: BTreeSet<String>,
}

/// What a place leaves out.
pub(crate) struct LeftOut {
    /// The place, as it was typed.
    pub(crate) typed: String,
    /// Its path alone.
    pub(crate) path: String,
    /// The place as git reads it.
    of_git: String,
}

/// What a place holds.
struct Held<'l> {
    /// Files of the tree.
    files: Vec<&'l str>,
    /// The place as git reads it.
    paths: Vec<String>,
}

/// The signs by which git reads a path as a pattern.
const PATTERN: [char; 4] = ['*', '?', '[', '\\'];

/// The tree without a file, which git knows in each repository.
const EMPTY: &str = "4b825dc642cb6eb9a060e54bf8d69288fbee4904";

/// `path` from the top as git reads it, with no sign in it a pattern.
pub(crate) fn literal(path: &str) -> String {
    format!(":(top,literal){}", path.trim_start_matches("./"))
}

/// A folder of a tree.
pub(crate) struct Folder {
    /// Its path from the top, with a `/` at its end; `./` for the top itself.
    pub(crate) path: String,
    /// The files at any depth below it, by their paths from the top, each with its bytes.
    files: BTreeMap<String, u64>,
}

impl Folder {
    /// The most files that have a line each.
    const FILES: usize = 200;

    /// What stands before the list of what it holds.
    pub(crate) fn head(&self, command: &str) -> String {
        let Folder { path, files } = self;
        let bytes: u64 = files.values().sum();
        let of = match self.is_large() {
            true => format!(
                ". That is too many for a line each: here are the folders in it, with all below them, and its own files. \
                 `{command}` with one of these paths goes on"
            ),
            false => String::new(),
        };
        format!(
            "\n{} holds {} files, {bytes} bytes{of}:\n",
            path.escape_debug(),
            files.len()
        )
    }

    fn is_large(&self) -> bool {
        self.files.len() > Folder::FILES
    }

    /// A line for each file, or in a large one for each folder in it and each file of its own.
    pub(crate) fn lines(&self) -> Vec<String> {
        let top = if self.path == "./" { "" } else { &*self.path };
        let mut held: BTreeMap<&str, (usize, u64)> = BTreeMap::new();
        for (file, bytes) in &self.files {
            let below = file.get(top.len()..).and_then(|below| below.find('/'));
            let end = below.filter(|_| self.is_large());
            let name = end.map_or(&**file, |end| &file[..=top.len() + end]);
            let one = held.entry(name).or_default();
            *one = (one.0 + 1, one.1 + bytes);
        }
        let lines = held.into_iter().map(|(name, (count, bytes))| {
            let files = match name.ends_with('/') {
                true => format!("{count} files, "),
                false => String::new(),
            };
            format!("- {}  {files}{bytes} bytes\n", name.escape_debug())
        });
        lines.collect()
    }
}

/// The files of a tree.
#[derive(Default)]
struct Files {
    /// Those of a commit, or of a folder those that git tracks.
    tracked: BTreeSet<String>,
    /// Those of a folder that git does not track, where they are code: any other may hold a secret.
    untracked: BTreeSet<String>,
}

/// A line that holds a text.
pub(crate) struct Hit {
    pub(crate) file: String,
    pub(crate) line: u32,
    pub(crate) text: String,
}

impl Hit {
    /// Whether it holds `word` as a word of its own, and not only as a part of a longer one.
    pub(crate) fn is_word(&self, word: &str) -> bool {
        let goes_on = |sign: char| sign.is_alphanumeric() || sign == '_';
        self.text.match_indices(word).any(|(at, _)| {
            let (before, rest) = self.text.split_at(at);
            !before.ends_with(goes_on)
                && !rest
                    .strip_prefix(word)
                    .is_some_and(|behind| behind.starts_with(goes_on))
        })
    }

    /// One of the lines that `git grep -z -n` prints, below the commit `at`.
    fn read<'t>(told: &'t str, at: Option<&Sha>) -> Option<(Hit, &'t str)> {
        let (file, rest) = told.split_once('\0')?;
        let (line, rest) = rest.split_once([':', '\0'])?;
        let (text, rest) = rest.split_once('\n').unwrap_or((rest, ""));
        let file = match at {
            Some(at) => file.strip_prefix(at.as_str())?.strip_prefix(':')?,
            None => file,
        };
        let hit = Hit {
            file: file.to_owned(),
            line: line.parse().ok()?,
            text: text.to_owned(),
        };
        Some((hit, rest))
    }
}

/// What is looked for in the files of a tree.
#[derive(Clone, Copy)]
pub(crate) enum Sought<'w> {
    /// Any of these texts, sign for sign.
    Texts(&'w [&'w str]),
    /// The same of names whose code is told all the same: where git does not read each file, the answer says why.
    Names(&'w [&'w str]),
    /// One of those that a text names with a `|` between them.
    Choice(Choice<'w>),
    /// The same, or a text that no line holds sign for sign, whatever letters are large in it.
    Loose(Choice<'w>),
}

/// A text such as `a|b` or `a\|b`, read as `git grep` reads it.
#[derive(Clone, Copy)]
pub(crate) struct Choice<'w> {
    word: &'w str,
    /// The switch by which git reads its `|` as a choice.
    form: &'static str,
}

impl<'w> Choice<'w> {
    /// Git's word for a pattern that does not read, such as one with an open bracket.
    const UNREAD: Wording =
        Wording::new("-e option, ", "git ends with 128 for every failure");

    /// None without a `|`, and where nothing stands at a side of one, as in `a || b` and `map(|one| one)`: such a choice is on
    /// every line.
    pub(crate) fn of(word: &'w str) -> Option<Choice<'w>> {
        let (form, has_empty) = if word.contains(r"\|") {
            let is_empty = |side: &str| {
                side.trim().is_empty() || side.ends_with(r"\(") || side.starts_with(r"\)")
            };
            ("-G", word.split(r"\|").any(is_empty))
        } else if word.contains('|') {
            // By `-E` git finds no `\b` on a Mac, and says nothing of it.
            ("-P", Choice::has_empty_side(word))
        } else {
            return None;
        };
        (!has_empty).then_some(Choice { word, form })
    }

    /// `word` for a second look, where no line holds it as it is written: as the choice that it is, as a pattern where it has
    /// the signs of one, else as a text.
    pub(crate) fn loose(word: &'w str) -> Choice<'w> {
        let is_pattern = ["\\", ".*", ".+", "["]
            .iter()
            .any(|sign| word.contains(sign));
        let form = if is_pattern && !word.contains('|') {
            "-P"
        } else {
            "-F"
        };
        Choice::of(word).unwrap_or(Choice { word, form })
    }

    /// The texts between which `word` is a choice; none where it is none. One in brackets has them in its sides.
    pub(crate) fn sides(word: &'w str) -> Option<Vec<&'w str>> {
        Choice::of(word)?;
        let between = if word.contains(r"\|") { r"\|" } else { "|" };
        Some(word.split(between).collect())
    }

    /// What stands between the quotation marks around `word`, or around each side of a choice; none where it has none, or more of
    /// them within.
    pub(crate) fn between_marks(word: &str) -> Option<String> {
        let bare = |text: &str| {
            ['\'', '"', '`'].into_iter().find_map(|mark| {
                let bare = text.strip_prefix(mark)?.strip_suffix(mark)?;
                let is_one = !bare.trim().is_empty() && !bare.contains(mark);
                is_one.then(|| bare.to_owned())
            })
        };
        let between = if word.contains(r"\|") { r"\|" } else { "|" };
        bare(word).or_else(|| {
            let sides: Option<Vec<String>> = word.split(between).map(bare).collect();
            Some(sides?.join(between))
        })
    }

    /// `word` as a text, whatever signs it has.
    pub(crate) fn text(word: &'w str) -> Choice<'w> {
        Choice { word, form: "-F" }
    }

    /// Whether it is read as a pattern.
    pub(crate) fn is_pattern(self) -> bool {
        self.form != "-F"
    }

    /// Whether nothing stands at a side of one of the `|` by which `-P` reads `word` as a choice, or outside of all groups
    /// spaces alone. It goes by the signs alone: a line of code such as `if a || b {` is a pattern to git, though a stricter
    /// reader of patterns refuses its bracket.
    fn has_empty_side(word: &str) -> bool {
        let mut signs = word.chars().peekable();
        // Whether nothing stands yet at the side that is read, in the group around it, and in each group around that.
        let mut is_empty = true;
        let mut around = Vec::new();
        // Whether the side outside of all groups holds spaces at most, and whether it is one of several.
        let (mut is_blank, mut is_side) = (true, false);
        while let Some(sign) = signs.next() {
            if !matches!(sign, '|' | '(' | ')') && !sign.is_whitespace() {
                is_blank = false;
            }
            is_empty = match sign {
                '|' if is_empty || matches!(signs.peek(), None | Some('|' | ')')) => {
                    return true;
                }
                '|' if around.is_empty() && is_blank => return true,
                '|' => {
                    if around.is_empty() {
                        (is_blank, is_side) = (true, true);
                    }
                    true
                }
                '(' => {
                    // What follows a `(?` says of what kind the group is. One such as `(?i)` holds nothing, and ends there.
                    let kind = signs.next_if_eq(&'?').and_then(|_| {
                        signs.find(|sign| matches!(sign, ':' | '=' | '!' | '>' | ')'))
                    });
                    if kind == Some(')') {
                        is_empty
                    } else {
                        around.push(is_empty);
                        true
                    }
                }
                // An empty group is nothing too.
                ')' => around.pop().unwrap_or(false) && is_empty,
                '\\' => {
                    signs.next();
                    false
                }
                '[' => {
                    // A `]` that stands first is one of the signs.
                    signs.next_if_eq(&'^');
                    signs.next_if_eq(&']');
                    while let Some(sign) = signs.next() {
                        match sign {
                            '\\' => signs.next(),
                            ']' => break,
                            _ => None,
                        };
                    }
                    false
                }
                _ => false,
            };
        }
        is_side && is_blank
    }
}

/// The lines that hold what was sought.
#[derive(Default)]
pub(crate) struct Lines {
    pub(crate) hits: Vec<Hit>,
    /// Why nothing is read, where a choice or names are not: git's words, or why it did not end well.
    pub(crate) unread: Option<String>,
}

impl Lines {
    fn add(&mut self, more: Lines) {
        self.hits.extend(more.hits);
        self.unread = self.unread.take().or(more.unread);
        // Those of some files alone are no answer.
        if self.unread.is_some() {
            self.hits.clear();
        }
    }
}

/// A path as somebody types it.
pub(crate) trait Typed {
    /// What it names below the folder `top`, which has no link in its path; none where it is no full path into that. One that
    /// begins with `top` keeps each name as typed. In one that comes to the clone through a link, each folder before the last
    /// name is followed, one in the clone too. The last name, a file's or a folder's, stays as typed, but where it is itself the
    /// link that leads into the clone: then it is followed as well.
    fn below(&self, top: &Path) -> Option<String>;

    /// The whole path of one that begins at the root or climbs out of the folder `from`; none for any other. One that climbs
    /// past folders alone, such as `../styles`, has to be there: a text may look so.
    fn whole(&self, from: &Path) -> Option<PathBuf>;
}

impl Typed for Path {
    fn below(&self, top: &Path) -> Option<String> {
        let below = |path: &Path| Some(path.strip_prefix(top).ok()?.to_str()?.to_owned());
        if !self.is_absolute() {
            return None;
        }
        below(self)
            .or_else(|| {
                let folder = self.parent()?.canonicalize().ok()?;
                below(&folder.join(self.file_name()?))
            })
            .or_else(|| below(&self.canonicalize().ok()?))
    }

    fn whole(&self, from: &Path) -> Option<PathBuf> {
        match self.components().next()? {
            Component::RootDir => Some(self.to_owned()),
            Component::ParentDir => {
                let typed = from.join(self);
                // A pattern and a file that is gone lie below the last folder that is there.
                let there = typed.ancestors().find(|path| path.exists())?;
                if there != typed && there.file_name().is_none() {
                    return None;
                }
                let rest = typed.strip_prefix(there).ok()?;
                // Joined with nothing a path gets a `/` at its end.
                let there = there.canonicalize().ok()?;
                Some(there.components().chain(rest.components()).collect())
            }
            _ => None,
        }
    }
}

/// The files of a tree, each read once.
pub(crate) struct Source<'t> {
    tree: &'t Tree,
    /// The top folder of the clone.
    top: &'t Path,
    lent: LentRepo<'t>,
    /// How the names of files with code end. In a folder a file that git does not track is read only where it is one: any
    /// other may hold a secret that stands there by itself.
    languages: BTreeSet<&'t str>,
    read: BTreeMap<String, Option<String>>,
}

impl<'t> Source<'t> {
    /// Those of `tree` in the clone at `top`, by way of `lent`, which borrows from it.
    pub(crate) fn of(
        (tree, top): (&'t Tree, &'t Path),
        lent: LentRepo<'t>,
        languages: BTreeSet<&'t str>,
    ) -> Source<'t> {
        Source {
            tree,
            top,
            lent: lent
                .over(top)
                .at_most("the lines that hold these words", MOST_TEXT),
            languages,
            read: BTreeMap::new(),
        }
    }

    /// The same one for questions about all commits, which take git longer and have longer answers than those about one.
    pub(crate) fn of_history(self) -> Source<'t> {
        let lent = self.lent.ends_within(HISTORY);
        Source {
            lent: lent.at_most("the commits that changed this", MOST_HISTORY),
            ..self
        }
    }

    /// The text of each of `files` that is there.
    pub(crate) fn texts(
        &mut self,
        files: BTreeSet<&str>,
    ) -> Result<BTreeMap<String, String>, Refusal> {
        let new = files.iter().copied();
        let new: Vec<&str> = new.filter(|file| !self.read.contains_key(*file)).collect();
        let texts = match self.tree {
            _ if new.is_empty() => Vec::new(),
            Tree::Folder => self.in_folder(&new)?,
            Tree::Commit(at) => {
                let asked: Vec<(&Sha, &str)> =
                    new.iter().map(|file| (at, *file)).collect();
                self.lent.texts(&asked).map_err(Refusal::of)?
            }
        };
        let new: Vec<String> = new.into_iter().map(str::to_owned).collect();
        self.read.extend(new.into_iter().zip(texts));
        let there = files.into_iter().filter_map(|file| {
            Some((file.to_owned(), self.read.get(file)?.as_ref()?.clone()))
        });
        Ok(there.collect())
    }

    /// The text of `file`; none where it is not there.
    pub(crate) fn text(&mut self, file: &str) -> Result<Option<String>, Refusal> {
        Ok(self.texts(BTreeSet::from([file]))?.remove(file))
    }

    /// A link that leads out of the folder is no file of it, and neither is one to a file that may not be read by its own name.
    fn in_folder(&self, files: &[&str]) -> Result<Vec<Option<String>>, Refusal> {
        let failed = |path: &Path| {
            let path = path.display().to_string();
            move |error| Refusal::new(format!("{path}: {error}"))
        };
        let top = self.top.canonicalize().map_err(failed(self.top))?;
        let text = |file: &&str| {
            let path = top.join(file);
            let real = match path.canonicalize() {
                // No disk holds a file of such a name.
                Err(error) if NO_NAME.contains(&error.kind()) => None,
                real => real.if_there().map_err(failed(&path))?,
            };
            let real = real.filter(|real| real.starts_with(&top) && real.is_file());
            if let Some(real) = real.as_ref().filter(|real| **real != path) {
                let own = real.strip_prefix(&top).ok().and_then(Path::to_str);
                if !own.map_or(Ok(false), |own| self.may_read(own))? {
                    return Ok(None);
                }
            }
            let text = real.map(|real| fs::read(&real).map_err(failed(&real)));
            let text = text.transpose()?;
            Ok(text.map(|text| String::from_utf8_lossy(&text).into_owned()))
        };
        files.iter().map(text).collect()
    }

    /// The files that `path` may name, as somebody types it in the folder `from`.
    pub(crate) fn places(&self, path: &str, from: &Path) -> impl Iterator<Item = String> {
        let below = from.below(self.top).unwrap_or_default();
        let near = Source::plain(&Path::new(&below).join(path));
        // Typed at the top both are the same, and git is asked once.
        let top = Source::plain(Path::new(path)).filter(|top| near.as_ref() != Some(top));
        near.into_iter().chain(top)
    }

    /// The file that `path` names, as somebody types it in the folder `from`, else at the top; none where there is none.
    pub(crate) fn file(
        &mut self,
        path: &str,
        from: &Path,
    ) -> Result<Option<String>, Refusal> {
        let places: Vec<String> = self.places(path, from).collect();
        for file in places {
            if self.may_read(&file)? && self.text(&file)?.is_some() {
                return Ok(Some(file));
            }
        }
        Ok(None)
    }

    /// The folder that `path` names, as somebody types it in the folder `from`, else at the top; none where it names none.
    pub(crate) fn folder(
        &self,
        path: &str,
        from: &Path,
    ) -> Result<Option<Folder>, Refusal> {
        if path.is_empty() || path.contains('\n') {
            return Ok(None);
        }
        let below = from.below(self.top).unwrap_or_default();
        let whole = Path::new(path).below(self.top);
        let starts = match &whole {
            Some(whole) => vec![PathBuf::from(whole)],
            None if below.is_empty() => vec![PathBuf::from(path)],
            None => vec![Path::new(&below).join(path), PathBuf::from(path)],
        };
        for start in starts {
            let is_top = start.components().all(|part| part == Component::CurDir);
            let place = match Source::plain(&start) {
                Some(place) => place + "/",
                None if is_top => "./".to_owned(),
                None => continue,
            };
            let files = self.below(place.trim_start_matches("./"))?;
            if !files.is_empty() {
                return Ok(Some(Folder { path: place, files }));
            }
        }
        Ok(None)
    }

    /// Whether `word` names a folder where the command is typed, so that by itself it means that.
    pub(crate) fn has_folder(&self, word: &str) -> bool {
        let folder = here().and_then(|from| self.folder(word, &from));
        folder.is_ok_and(|folder| folder.is_some())
    }

    /// The files below `folder`, which is empty for the top or ends with a `/`, each with its bytes.
    fn below(&self, folder: &str) -> Result<BTreeMap<String, u64>, Refusal> {
        let Tree::Commit(at) = self.tree else {
            let place = match folder {
                "" => ":(top)".to_owned(),
                folder => format!(":(top,literal){}", folder.trim_end_matches('/')),
            };
            let mut files = self.names(&["ls-files", "-z", "--cached", "--", &place])?;
            let others = [
                "ls-files",
                "-z",
                "--others",
                "--exclude-standard",
                "--",
                &place,
            ];
            let others = self.names(&others)?;
            files.extend(others.into_iter().filter(|file| self.is_code(file)));
            let there = files.into_iter().filter(|file| file.starts_with(folder));
            // One that was deleted here has no size and is no file of the folder.
            let sized = there.filter_map(|file| {
                let size = self.top.join(&file).symlink_metadata().ok()?.len();
                Some((file, size))
            });
            return Ok(sized.collect());
        };
        let mut asked = vec!["ls-tree", "-r", "-l", "-z", "--full-tree", at.as_str()];
        if !folder.is_empty() {
            asked.extend(["--", folder]);
        }
        let done = self.lent.git(&asked).map_err(Refusal::of)?;
        let done = done.checked().map_err(Refusal::of)?;
        let told = String::from_utf8_lossy(&done.stdout);
        let files = told.split('\0').filter_map(|line| {
            let (what, file) = line.split_once('\t')?;
            // Of another repository inside it git tells no size.
            let size = what.split_whitespace().last()?.parse().unwrap_or_default();
            Some((file.to_owned(), size))
        });
        Ok(files.collect())
    }

    /// What git answers to `asked`, a question about its commits.
    pub(crate) fn asks(&self, asked: &[&str]) -> Result<Done, RunError> {
        self.lent.git(asked)
    }

    /// Whether `file` is one with code, by its name.
    pub(crate) fn is_code(&self, file: &str) -> bool {
        let end = Path::new(file).extension().and_then(|end| end.to_str());
        end.is_some_and(|end| self.languages.contains(end))
    }

    fn may_read(&self, file: &str) -> Result<bool, Refusal> {
        if *self.tree != Tree::Folder || self.is_code(file) {
            return Ok(true);
        }
        let literal = format!(":(literal){file}");
        let listed = self.lent.git(&["ls-files", "--cached", "--", &literal]);
        let listed = listed
            .map_err(Refusal::of)?
            .checked()
            .map_err(Refusal::of)?;
        Ok(!listed.stdout.is_empty())
    }

    /// The files that `places` hold, each typed in the folder `from`; none where there are no places. Refused where none of them
    /// holds a file.
    pub(crate) fn within(
        &self,
        typed: &[String],
        from: &Path,
    ) -> Result<Option<Within>, Refusal> {
        if typed.is_empty() {
            return Ok(None);
        }
        let Files { tracked, untracked } = self.listed()?;
        let listed = &tracked | &untracked;
        let below = from.below(self.top).unwrap_or_default();
        let (mut left_out, mut places) = (Vec::new(), Vec::new());
        for place in typed {
            match self.left_out(place, &below)? {
                Some(one) => left_out.push(one),
                None => places.push(place.as_str()),
            }
        }
        // As in git, by itself it leaves something out of all.
        let top = self.top.to_string_lossy();
        let is_all = places.is_empty();
        if is_all {
            places.push(&top);
        }
        let mut files = BTreeSet::new();
        let (mut full, mut empty) = (Vec::new(), Vec::new());
        let mut paths = Vec::new();
        for place in places {
            // A whole path is told from the top, wherever it is typed.
            let Held {
                files: held,
                paths: of_place,
            } = match Path::new(place).below(self.top) {
                Some(place) => Source::held(&listed, &place, Path::new(""))?,
                None => Source::held(&listed, place, Path::new(&below))?,
            };
            let of = if held.is_empty() {
                &mut empty
            } else {
                paths.extend(of_place);
                &mut full
            };
            of.push(place.to_owned());
            files.extend(held.into_iter().map(str::to_owned));
        }
        if full.is_empty() {
            return Err(Refusal::new(format!(
                "co code: `--in {}` holds no file here: it takes a file, the end of its path, a folder, or a pattern such as \
                 `crates/*/src`",
                empty.join("`, `--in ")
            )));
        }
        if is_all {
            full.clear();
        }
        if !left_out.is_empty() {
            files = &files & &self.but(&left_out)?;
            paths.extend(left_out.iter().map(|one| one.of_git.clone()));
        }
        if files.is_empty() {
            return Err(Refusal::new(format!(
                "co code: `--in {}` leaves no file here",
                typed.join("`, `--in ")
            )));
        }
        Ok(Some(Within {
            places: full,
            left_out,
            empty,
            paths,
            untracked: &files & &untracked,
            files,
        }))
    }

    /// What `place` leaves out, where it is one by which git does so, such as `:!docs`, typed in the folder `below` the top; none
    /// for any other. Refused where it leads out of the clone, as git refuses it.
    fn left_out(&self, place: &str, below: &str) -> Result<Option<LeftOut>, Refusal> {
        let short = place
            .strip_prefix(":!")
            .or_else(|| place.strip_prefix(":^"));
        let long = || place.strip_prefix(":(")?.split_once(')');
        let (words, path) = match (short, long()) {
            (Some(path), _) => (Vec::new(), path),
            (None, Some((words, path)))
                if words.split(',').any(|one| one == "exclude") =>
            {
                (words.split(',').collect(), path)
            }
            (None, _) => return Ok(None),
        };
        let is_pattern = !words.contains(&"literal") && path.contains(PATTERN);
        let from = match is_pattern {
            // The signs of a folder's own name are none of the pattern.
            true => below.chars().fold(String::new(), |mut from, sign| {
                if PATTERN.contains(&sign) {
                    from.push('\\');
                }
                from.push(sign);
                from
            }),
            false => below.to_owned(),
        };
        let whole = Path::new(path).below(self.top);
        let from_top = match (whole, path.strip_prefix('/')) {
            (Some(path), _) => PathBuf::from(path),
            (None, Some(path)) => PathBuf::from(path),
            (None, None) if words.contains(&"top") => PathBuf::from(path),
            (None, None) => Path::new(&from).join(path),
        };
        // Behind the word `top` git resolves no `.` and no `..`.
        let plain = match Source::plain(&from_top) {
            Some(plain) if path.ends_with('/') => plain + "/",
            Some(plain) => plain,
            None if Source::plain(&from_top.join("x")).as_deref() == Some("x") => {
                String::new()
            }
            None => {
                return Err(Refusal::new(format!(
                    "co code: `--in {place}` leads out of the clone"
                )));
            }
        };
        let words = words
            .into_iter()
            .filter(|word| !["top", "exclude"].contains(word));
        let words: Vec<&str> = ["top", "exclude"].into_iter().chain(words).collect();
        Ok(Some(LeftOut {
            typed: place.to_owned(),
            path: path.to_owned(),
            of_git: format!(":({}){plain}", words.join(",")),
        }))
    }

    /// The files of the tree but those that git leaves out for `left_out`.
    fn but(&self, left_out: &[LeftOut]) -> Result<BTreeSet<String>, Refusal> {
        let mut asked = match self.tree {
            // `ls-tree` reads no such path.
            Tree::Commit(at) => {
                vec![
                    "diff-tree",
                    "-r",
                    "-z",
                    "--name-only",
                    "--no-renames",
                    EMPTY,
                    at.as_str(),
                ]
            }
            Tree::Folder => vec![
                "ls-files",
                "-z",
                "--cached",
                "--others",
                "--exclude-standard",
            ],
        };
        asked.extend(["--", ":(top)"]);
        asked.extend(left_out.iter().map(|one| one.of_git.as_str()));
        self.names(&asked)
    }

    /// `word` without the quotation marks around it, where it has such and no line of the files `within` holds it with them.
    pub(crate) fn without_marks(
        &self,
        word: &str,
        within: Option<&Within>,
    ) -> Option<String> {
        let bare = Choice::between_marks(word)?;
        let is_nowhere = |choice: Choice<'_>| {
            let lines = self.search(Sought::Loose(choice), within);
            lines.is_ok_and(|lines| lines.hits.is_empty())
        };
        let loose = Choice::loose(word);
        let is_none =
            is_nowhere(loose) && (!loose.is_pattern() || is_nowhere(Choice::text(word)));
        is_none.then_some(bare)
    }

    /// Those of the files `listed` that `place` holds, as it is typed in the folder `below` the top: one by its path, all of a
    /// folder, those that a pattern matches or whose folder it matches, else each whose path has `place` as its last parts or
    /// lies in a folder with these.
    fn held<'l>(
        listed: &'l BTreeSet<String>,
        place: &str,
        below: &Path,
    ) -> Result<Held<'l>, Refusal> {
        let all = || listed.iter().map(String::as_str);
        for start in [below, Path::new("")] {
            let path = start.join(place);
            if path.components().all(|part| part == Component::CurDir) {
                return Ok(Held {
                    files: all().collect(),
                    paths: vec![literal("")],
                });
            }
            let Some(path) = Source::plain(&path) else {
                continue;
            };
            if let Some(file) = listed.get(&path) {
                return Ok(Held {
                    files: vec![file],
                    paths: vec![literal(file)],
                });
            }
            let folder = format!("{path}/");
            let held: Vec<&str> =
                all().filter(|file| file.starts_with(&folder)).collect();
            if !held.is_empty() {
                return Ok(Held {
                    files: held,
                    paths: vec![literal(&path)],
                });
            }
        }
        let place = place.trim_start_matches("./").trim_end_matches('/');
        let paths = Source::spread(&place.replace('\\', r"\\"));
        let paths = paths.iter().flat_map(|one| {
            [
                format!(":(top,glob)**/{one}"),
                format!(":(top,glob)**/{one}/**"),
            ]
        });
        let paths = paths.collect();
        if place.contains(['*', '?', '[', '{']) {
            let globs = Globs::new(vec![place.to_owned(), format!("**/{place}")]);
            let globs = globs.map_err(Refusal::of)?;
            let is_held = |file: &&str| {
                let mut paths = Path::new(file).ancestors().filter_map(Path::to_str);
                paths.any(|path| !path.is_empty() && globs.holds(path))
            };
            return Ok(Held {
                files: all().filter(is_held).collect(),
                paths,
            });
        }
        let (end, folder) = (format!("/{place}"), format!("/{place}/"));
        let is_held = |file: &&str| file.ends_with(&end) || file.contains(&folder);
        Ok(Held {
            files: all().filter(is_held).collect(),
            paths,
        })
    }

    /// The patterns that `glob` stands for, one for each choice such as `{a,b}`: git reads none.
    fn spread(glob: &str) -> Vec<String> {
        let Some((head, behind)) = glob.split_once('}') else {
            return vec![glob.to_owned()];
        };
        let Some((before, choices)) = head.rsplit_once('{') else {
            return vec![glob.to_owned()];
        };
        let all = choices.split(',');
        all.flat_map(|one| Source::spread(&format!("{before}{one}{behind}")))
            .collect()
    }

    /// The files of the tree.
    fn listed(&self) -> Result<Files, Refusal> {
        if let Tree::Commit(at) = self.tree {
            let form = ["ls-tree", "-r", "-z", "--name-only", "--full-tree"];
            return Ok(Files {
                tracked: self.names(&[&form[..], &[at.as_str()]].concat())?,
                ..Files::default()
            });
        }
        let code = self.code();
        let mut others = vec!["ls-files", "-z", "--others", "--exclude-standard", "--"];
        others.extend(code.iter().map(String::as_str));
        Ok(Files {
            tracked: self.names(&["ls-files", "-z", "--cached"])?,
            // With no pattern git would name each file.
            untracked: match code.is_empty() {
                true => BTreeSet::new(),
                false => self.names(&others)?,
            },
        })
    }

    /// The files that git names for `asked`.
    fn names(&self, asked: &[&str]) -> Result<BTreeSet<String>, Refusal> {
        let done = self.lent.git(asked).map_err(Refusal::of)?;
        let done = done.checked().map_err(Refusal::of)?;
        let files = String::from_utf8_lossy(&done.stdout);
        let files = files.split('\0').filter(|file| !file.is_empty());
        Ok(files.map(str::to_owned).collect())
    }

    /// The patterns of the files with code.
    fn code(&self) -> Vec<String> {
        let ends = self.languages.iter();
        ends.map(|end| format!("*.{end}")).collect()
    }

    /// The lines that hold what is `sought`, by file and line, of the files `within` where these are some.
    pub(crate) fn search(
        &self,
        sought: Sought<'_>,
        within: Option<&Within>,
    ) -> Result<Lines, Refusal> {
        if let Some(Within {
            files, untracked, ..
        }) = within
        {
            // Git reads a pattern or the end of a path otherwise, so it gets each file by its name.
            let named = |files: &mut dyn Iterator<Item = &String>| -> Vec<String> {
                files.map(|file| format!(":(literal){file}")).collect()
            };
            let mut lines = Lines::default();
            for files in named(&mut files.difference(untracked)).chunks(NAMED) {
                lines.add(match self.tree {
                    Tree::Commit(at) => {
                        self.grep(sought, &[at.as_str()], files, Some(at))?
                    }
                    Tree::Folder => self.grep(sought, &[], files, None)?,
                });
            }
            for files in named(&mut untracked.iter()).chunks(NAMED) {
                lines.add(self.grep(sought, &["--untracked"], files, None)?);
            }
            // A name also means all below a folder that has it now.
            lines.hits.retain(|hit| files.contains(&hit.file));
            return Ok(lines);
        }
        let code = self.code();
        let others: Vec<String> =
            code.iter().map(|end| format!(":(exclude){end}")).collect();
        let mut lines = match self.tree {
            Tree::Commit(at) => self.grep(sought, &[at.as_str()], &[], Some(at))?,
            Tree::Folder => self.grep(sought, &[], &others, None)?,
        };
        if *self.tree == Tree::Folder && !code.is_empty() {
            lines.add(self.grep(sought, &["--untracked"], &code, None)?);
        }
        let hits = &mut lines.hits;
        hits.sort_by(|one, other| (&one.file, one.line).cmp(&(&other.file, other.line)));
        Ok(lines)
    }

    fn grep(
        &self,
        sought: Sought<'_>,
        of: &[&str],
        paths: &[String],
        at: Option<&Sha>,
    ) -> Result<Lines, Refusal> {
        let (form, words) = match &sought {
            Sought::Texts(words) | Sought::Names(words) => ("-F", *words),
            Sought::Choice(Choice { word, form })
            | Sought::Loose(Choice { word, form }) => (*form, slice::from_ref(word)),
        };
        let mut asked = vec!["grep", "-z", "-n", "-I", form, "--no-color"];
        if matches!(sought, Sought::Loose(_)) {
            asked.push("-i");
        }
        asked.extend(words.iter().flat_map(|word| ["-e", word]));
        asked.extend(of);
        asked.push("--");
        asked.extend(paths.iter().map(String::as_str));
        let is_choice = matches!(sought, Sought::Choice(_) | Sought::Loose(_));
        let is_names = matches!(sought, Sought::Names(_));
        let unread = |why: String| {
            Ok(Lines {
                unread: Some(why),
                ..Lines::default()
            })
        };
        let done = match self.lent.git(&asked) {
            Err(error @ RunError::TooMuch { .. }) if is_choice => {
                return unread(error.to_string());
            }
            Err(error) if is_names => return unread(error.to_string()),
            done => done.map_err(Refusal::of)?,
        };
        let mut refused = String::from_utf8_lossy(&done.stderr);
        // It also tells of each folder that it may not open, which holds no file that it tracks where those all read.
        if of.contains(&"--untracked") && !refused.is_empty() {
            let tracked = self.grep(sought, &[], paths, at)?;
            if tracked.unread.is_some() {
                return Ok(tracked);
            }
            refused = Cow::Borrowed("");
        }
        // It exits 1 where no line holds any of them.
        if done.code == Some(1) && refused.is_empty() {
            return Ok(Lines::default());
        }
        if is_choice && Choice::UNREAD.is_in(&refused) {
            return unread(refused.trim().to_owned());
        }
        // Of a file whose text the clone lacks git says so there alone, and goes on with the others.
        if is_names && let Some(why) = refused.lines().next() {
            return unread(why.to_owned());
        }
        let done = match done.checked() {
            Err(error) if is_names => return unread(error.to_string()),
            done => done.map_err(Refusal::of)?,
        };
        let told = String::from_utf8_lossy(&done.stdout);
        let mut rest = &*told;
        let mut hits = Vec::new();
        while let Some((hit, behind)) = Hit::read(rest, at) {
            hits.push(hit);
            rest = behind;
        }
        Ok(Lines { hits, unread: None })
    }

    /// `path` without `.` and `..`; none where it leads out of the folder that it begins in, or is that.
    fn plain(path: &Path) -> Option<String> {
        let mut plain = PathBuf::new();
        for part in path.components() {
            match part {
                Component::Normal(part) => plain.push(part),
                Component::CurDir => {}
                Component::ParentDir if plain.pop() => {}
                Component::ParentDir | Component::RootDir | Component::Prefix(_) => {
                    return None;
                }
            }
        }
        let plain = plain.to_str()?;
        (!plain.is_empty()).then(|| plain.to_owned())
    }
}
