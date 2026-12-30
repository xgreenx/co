//! `co code`: code by its name, its place or its text, from the daemon's index of the repository in this folder.

mod tree;

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    env,
    fmt::Write as _,
    fs,
    ops::Range,
    path::{
        Path,
        PathBuf,
    },
    process::ExitCode,
};

use clap::Args;
use co_callers::{
    Around,
    Index,
    Listed,
    MOST_TEXT,
    Meant,
    OnLines,
    Shelf,
};
use co_core::{
    GitDir,
    IfThere as _,
    Refusal,
    Repo,
    Sha,
    ShortSha as _,
    SteadyGit,
    WholeSteps,
};
use co_messages::queue::QueueCheck;
use co_review::{
    kept::{
        CodeAbove,
        CodeLook,
        Kept,
        List,
        Look,
    },
    reading::{
        ByName,
        Printed,
        Wanted,
    },
};
use co_run::{
    LentError,
    LentRepo,
};
use co_store::roster::Session;

use self::tree::{
    Hit,
    Source,
    Tree,
};
use crate::{
    Checked,
    Command,
    Company,
    Context,
    cmd::{
        callers::{
            GIT,
            Here,
        },
        daemon::copies::StateCopies,
        hook::{
            long::Whole,
            post::Conversation,
            seen::{
                LOOKS,
                Seen,
            },
        },
        msg::Print as _,
    },
};

/// The most items that a list names.
const LISTED: usize = 60;
/// The most items that the outline of a file names: a script that a program wrote holds thousands.
const OUTLINE: usize = 400;
/// The most others of a name that stand beside the one that is printed.
const OTHERS: usize = 8;
/// The most bytes of code in no item that stand whole around a line of it: about 150 lines.
const NEW: usize = 6_000;

/// What stands before code of which some is left out.
const SPARED: &str = "\nCode that stands in this conversation above is only named here, as `still the same as above`, and of a list \
                      only what came and went is told. Of code that reads otherwise than above, `+` stands here and `-` stood there, by its \
                      number there, and a line without a sign you had not read. Did you not read it yourself, as a subagent, or does this go into a pipe? \
                      `--whole` prints all.\n";

/// `co code <name>…`
#[derive(Debug, Args)]
pub struct CodeArgs {
    /// A name by its last parts, such as `start` or `Duties::start`; a file, whose outline is printed; a line of one, as
    /// `src/duty.rs:40`; lines of one, as `src/duty.rs:40-90`; or any other text, as it is written. Several at once share the
    /// room of one output. A name and a single line bring what stands around their code, lines and a text the whole functions
    /// that hold them alone.
    #[arg(required = true, value_name = "NAME")]
    names: Vec<String>,
    /// Up to which step up the call stack callers stand whole: 0 for none, 1 for the direct ones, and so on, or `all`. A line
    /// tells where each one above calls. Default: what the settings say of a review.
    #[arg(long, value_name = "steps")]
    callers: Option<WholeSteps>,
    /// Read the code of this commit, branch or tag of the clone, and not the folder.
    #[arg(long, value_name = "commit")]
    at: Option<String>,
    /// Print too what stands in this conversation already, from a review or an earlier `co code`: for a subagent, which has
    /// not read it, and for an output that goes into a pipe or a file.
    #[arg(long)]
    whole: bool,
}

/// What stands in the conversation that asks.
struct Reader {
    /// The folder of its looks.
    looks: PathBuf,
    seen: Seen,
}

/// A look that a conversation had.
enum Had {
    Code(CodeLook),
    Request(Look),
}

impl Reader {
    /// None outside of a conversation.
    fn of(company: &Company<'_>) -> Result<Option<Reader>, Refusal> {
        let session = Session::from_env(company.env(), None).ok();
        let conversation = session.and_then(|session| session.claude);
        let conversation: Option<Conversation> =
            conversation.and_then(|id| id.parse().ok());
        let Some(conversation) = conversation else {
            return Ok(None);
        };
        let home = company.home()?;
        Ok(Some(Reader {
            looks: home.cache(LOOKS).join(conversation.as_str()),
            seen: Seen::of(home, &conversation),
        }))
    }

    /// What it has of `files` of `repo`: the repository `lent` holds the commits of the reviews.
    fn above<'g>(
        &self,
        (repo, files): (&Repo, &BTreeSet<&str>),
        lent: impl FnOnce() -> Result<LentRepo<'g>, LentError>,
    ) -> Result<CodeAbove, Refusal> {
        let mut looks = Vec::new();
        let listed = fs::read_dir(&self.looks).if_there().map_err(Refusal::of)?;
        for entry in listed.into_iter().flatten() {
            let path = entry.map_err(Refusal::of)?.path();
            let since = path.metadata().and_then(|of| of.modified());
            // A call beside this one writes its look under another name first.
            let Some(since) = since.if_there().map_err(Refusal::of)? else {
                continue;
            };
            if path.extension().is_some_and(|end| end == CodeLook::FILE) {
                match CodeLook::read(&path) {
                    Ok(look) if look.repo != *repo => {}
                    Ok(look) => {
                        let parts = vec![BTreeSet::from([look.mark.clone()])];
                        looks.push((parts, (since, Had::Code(look))));
                    }
                    Err(error) => {
                        tracing::warn!(path = %path.display(), %error, "an earlier look at code does not read");
                    }
                }
            } else if let Some(Kept { before, last }) = Kept::read(&path) {
                for look in [Some(last), before].into_iter().flatten() {
                    looks.push((look.parts.clone(), (since, Had::Request(look))));
                }
            }
        }
        let mut looks = self.seen.still(looks).map_err(Refusal::of)?;
        looks.sort_by_key(|(since, _)| Reverse(*since));
        let commits: Vec<(&Sha, &str)> = looks
            .iter()
            .filter_map(|(_, look)| match look {
                Had::Request(look) => Some(look),
                Had::Code(_) => None,
            })
            .flat_map(|look| look.files().map(|file| (&look.head, file)))
            .filter(|(_, file)| files.contains(file))
            .collect();
        let texts = match commits.is_empty() {
            true => Vec::new(),
            false => lent()
                .and_then(|lent| lent.texts(&commits))
                .map_err(Refusal::of)?,
        };
        let mut texts = commits
            .into_iter()
            .zip(texts)
            .collect::<Vec<_>>()
            .into_iter();
        let mut read: Vec<(usize, String, String)> = Vec::new();
        for (nth, (_, look)) in looks.iter().enumerate() {
            let Had::Request(look) = look else { continue };
            let count = look.files().filter(|file| files.contains(file)).count();
            for ((_, file), text) in texts.by_ref().take(count) {
                read.extend(text.map(|text| (nth, file.to_owned(), text)));
            }
        }
        let mut read = read.into_iter().peekable();
        let mut above = CodeAbove::default();
        for (nth, (_, look)) in looks.into_iter().enumerate() {
            match look {
                Had::Code(look) => above.add_code(look),
                Had::Request(look) => {
                    while let Some((_, file, text)) = read.next_if(|(of, ..)| *of == nth)
                    {
                        above.add_file(&look, &file, text);
                    }
                }
            }
        }
        Ok(above)
    }
}

/// The code of a clone with the index that tells who calls whom in it.
pub(crate) struct Indexed {
    folder: PathBuf,
    repo: Repo,
    /// The daemon's copy of its repository, which holds the commits of reviews; none where it keeps none.
    copy: Option<PathBuf>,
    index: Index,
    /// What is read.
    tree: Tree,
    /// The files that differ from the index's commit.
    differ: Vec<String>,
}

impl Indexed {
    /// That of the clone that holds `folder`, or of the commit `at` there; none where no commit at or before that, or the last
    /// one of the folder, has an index.
    pub(crate) fn at(
        folder: &Path,
        at: Option<&str>,
        company: &Company<'_>,
        own: impl FnOnce(&Here) -> Option<Shelf>,
    ) -> Result<Option<Indexed>, Refusal> {
        if GitDir::of(folder).is_none() {
            return Err(Refusal::new(format!(
                "co code: {} is in no clone of a repository: run it in one",
                folder.display()
            )));
        }
        let here = Here::of(folder, &company.records_home()?)?;
        let words = ["rev-parse", "--verify", "--quiet", "--end-of-options"];
        let named = format!("{}^{{commit}}", at.unwrap_or("HEAD"));
        let head = here.commit(&[&words[..], &[&named]].concat())?;
        if let (Some(at), None) = (at, &head) {
            return Err(Refusal::new(format!(
                "co code: {} has no commit `{at}`: `git fetch origin` brings what was pushed",
                here.clone.display()
            )));
        }
        let Some(head) = head else {
            return Ok(None);
        };
        let daemon = Shelf::of(&company.state_dir()?, &here.repo);
        // Whatever folder it is asked in, git follows none of the settings there.
        let runner = SteadyGit::default();
        // Its own last commit is told best: by the daemon, or by a build that somebody asked for.
        let mut shelves = vec![daemon.clone(), daemon.pointed()];
        shelves.extend(own(&here));
        let nearest = |head: &Sha| -> Result<Option<Index>, Refusal> {
            let mut found = None;
            for shelf in &shelves {
                if found.is_none() && shelf.holds(head)? {
                    found = shelf.nearest_index(&here.clone, head, &runner)?;
                }
            }
            if found.as_ref().is_none_or(|index| index.commit() != head) {
                let nearest = daemon.nearest_index(&here.clone, head, &runner)?;
                found = nearest.or(found);
            }
            Ok(found)
        };
        let mut found = nearest(&head)?;
        // Few are kept: that of the folder's commit is laid on an older one as well.
        if at.is_some()
            && found.is_none()
            && let Some(own) =
                here.commit(&["rev-parse", "--verify", "--quiet", "HEAD"])?
        {
            found = nearest(&own)?;
        }
        let Some(index) = found else {
            return Ok(None);
        };
        let lent = LentRepo::empty(&runner, GIT).map_err(Refusal::of)?;
        let (lent, _) = lent.borrows_of(&here.clone).map_err(Refusal::of)?;
        let lent = lent
            .over(&here.clone)
            .at_most("the lines that changed in this folder", MOST_TEXT);
        let tree = match at {
            Some(_) => Tree::Commit(head),
            None => Tree::Folder,
        };
        let to = match &tree {
            Tree::Commit(at) => Some(at),
            Tree::Folder => None,
        };
        let (index, differ) = index
            .laid_on(to, |words| lent.git(words))
            .map_err(Refusal::of)?;
        let copy = StateCopies::of(company.state_dir()?).read_by(&here.repo);
        Ok(Some(Indexed {
            folder: here.clone,
            repo: here.repo,
            copy,
            index,
            tree,
            differ,
        }))
    }

    /// What `word` means there; its path may begin with that of the clone.
    pub(crate) fn meant(&self, word: &str) -> Meant {
        let below = Path::new(word).strip_prefix(&self.folder).ok();
        let word = below.and_then(Path::to_str).unwrap_or(word);
        let meant = self.index.meant(word);
        // Of lines the index knows one alone: of several files with that name none is meant.
        if meant == Meant::Nothing
            && let Some((file, lines)) = word.rsplit_once(':')
            && Asked::of(lines).is_some()
            && let files @ Meant::Files(_) = self.index.meant(file)
        {
            return files;
        }
        meant
    }

    /// The first line: which commit tells the callers, and of which files it does not know the newest code.
    fn begins(&self) -> String {
        let commit = self.index.commit().short_sha();
        let read = match &self.tree {
            Tree::Folder => "as it stands in this folder".to_owned(),
            Tree::Commit(at) => format!("of {}", at.short_sha()),
        };
        let mut told = match self.differ.len() {
            0 => format!("The code of {commit}, by its index.\n"),
            differ => format!(
                "The code {read}. Who calls whom is read at {commit}: calls that came or went since are not known. \
                 Files that differ from that commit: {differ}.\n"
            ),
        };
        for gap in self.index.gaps() {
            writeln!(told, "- {gap}").ok();
        }
        told
    }

    /// That it holds no `word`, which stands as text on so many `lines`.
    fn lacks(&self, word: &str, lines: usize) -> String {
        let index = self.index.commit().short_sha();
        match lines {
            0 => format!(
                "\nThe index of {index} holds no `{word}`, and no line holds that text sign for sign: `a|b` is no choice of two \
                 here. A file that git does not track is searched only where it is code.\n"
            ),
            1 => format!(
                "\nThe index of {index} holds no `{word}`. One line holds that text:\n"
            ),
            lines => {
                format!(
                    "\nThe index of {index} holds no `{word}`. {lines} lines hold that text:\n"
                )
            }
        }
    }

    /// The command that prints what `place` names there by itself.
    fn again(&self, place: &str) -> String {
        // Whoever wrote the code chose the path, and a reader types this line.
        let place = shlex::try_quote(place).unwrap_or_else(|_| "<file>:<line>".into());
        match &self.tree {
            Tree::Folder => format!("co code {place}"),
            Tree::Commit(at) => format!("co code --at {} {place}", at.short_sha()),
        }
    }

    /// `item` with what stands `around` it.
    fn wanted(&self, item: &Listed, around: Around) -> Wanted {
        Wanted {
            head: format!("\n## `{}`, {}\n", item.name, item.what),
            around,
            again: self.again(&format!("{}:{}", item.at.file, item.at.line)),
        }
    }

    /// Whole what stands on the `lines` of `file`, with nothing around it, by its first line. An item of more than `room` bytes
    /// leaves its place to the lines asked for. Of lines in no item only these stand, or where `widens` all between the item
    /// before and the one behind, so that a function newer than the index is whole.
    fn on(
        &self,
        source: &mut Source<'_>,
        (file, lines): (&str, &BTreeSet<u32>),
        (room, widens): (usize, bool),
    ) -> Result<Vec<Wanted>, Refusal> {
        let Some(text) = source.text(file)? else {
            return Ok(Vec::new());
        };
        let text: Vec<&str> = text.lines().collect();
        let text = Text(&text);
        let there = lines.iter().copied().filter(|line| text.has(*line));
        let OnLines { items, bare } = self.index.on(file, there);
        let mut found: Vec<(u32, Wanted)> = Vec::new();
        let mut plain: BTreeSet<(u32, u32)> = BTreeSet::new();
        for item in &items {
            let around = self.index.alone(item);
            let body = around
                .reaches
                .changed
                .first()
                .map_or(0..0, |own| own.body.clone());
            if text.size(&body) <= room {
                found.push((body.start, self.wanted(item, around)));
            } else {
                let mut asked = lines.range(body).copied();
                let first = asked.next();
                let last = asked.next_back().or(first);
                plain.extend(first.zip(last).map(|(first, last)| (first, last + 1)));
            }
        }
        for lines in bare {
            if !widens {
                plain.extend(text.trimmed(lines));
                continue;
            }
            for line in lines {
                let around = self.index.between(file, line);
                let around = around.and_then(|around| text.trimmed(around));
                let around = around.filter(|(from, to)| text.size(&(*from..*to)) <= NEW);
                plain.insert(around.unwrap_or((line, line + 1)));
            }
        }
        found.extend(plain.into_iter().map(|(from, to)| {
            let place = match to - from {
                1 => format!("{file}:{from}"),
                _ => format!("{file}:{from}-{}", to - 1),
            };
            let wanted = Wanted {
                head: format!("\n## {}\n", place.escape_debug()),
                around: self.index.lines_alone(file, from..to),
                again: self.again(&place),
            };
            (from, wanted)
        }));
        found.sort_by_key(|(from, _)| *from);
        Ok(found.into_iter().map(|(_, wanted)| wanted).collect())
    }

    /// What the place `word` names, a file or lines of one that the index does not tell by itself; none where it is no such.
    fn at_place(
        &self,
        source: &mut Source<'_>,
        word: &str,
        room: usize,
    ) -> Result<Option<Vec<Wanted>>, Refusal> {
        let (path, asked) = match word.rsplit_once(':') {
            Some((path, lines)) => match Asked::of(lines) {
                Some(asked) => (path, asked),
                None => (word, Asked::File),
            },
            None => (word, Asked::File),
        };
        let file = match self.meant(path) {
            Meant::File(file, _) => Some(file),
            _ => {
                let from = env::current_dir()
                    .map_err(|error| Refusal::new(format!("co code: {error}")))?;
                let below = Path::new(path).strip_prefix(&self.folder);
                let (path, from) = match below.ok().and_then(Path::to_str) {
                    Some(below) => (below, &self.folder),
                    None => (path, &from),
                };
                source.file(path, from)?
            }
        };
        let Some(file) = file else {
            return Ok(None);
        };
        let (lines, widens) = match asked {
            Asked::File => (1..u32::MAX, false),
            Asked::Line(line) => (line..line + 1, true),
            Asked::Lines(lines) => (lines, false),
        };
        let count = source.text(&file)?.map_or(0, |text| text.lines().count());
        let end = u32::try_from(count).unwrap_or(u32::MAX - 1) + 1;
        let lines: BTreeSet<u32> = (lines.start..lines.end.min(end)).collect();
        self.on(source, (&file, &lines), (room, widens)).map(Some)
    }

    /// Whole what holds the text `word` on one of its `hits`.
    fn holding(
        &self,
        source: &mut Source<'_>,
        (word, hits): (&str, &[Hit]),
        room: usize,
    ) -> Result<(String, Vec<Wanted>), Refusal> {
        let mut files: BTreeMap<&str, BTreeSet<u32>> = BTreeMap::new();
        for hit in hits.iter().filter(|hit| hit.text.contains(word)) {
            files.entry(&hit.file).or_default().insert(hit.line);
        }
        let mut told = self.lacks(word, files.values().map(BTreeSet::len).sum());
        let mut found = Vec::new();
        let files: Vec<(&str, BTreeSet<u32>)> = files.into_iter().collect();
        let mut left = files.len();
        // One question to git reads the files of many places.
        for some in files.chunks(LISTED) {
            source.texts(some.iter().map(|(file, _)| *file).collect())?;
            for (file, lines) in some {
                if found.len() < LISTED {
                    found.extend(self.on(source, (file, lines), (room, true))?);
                    left -= 1;
                }
            }
            if found.len() >= LISTED {
                break;
            }
        }
        let files = left;
        let others = found.split_off(found.len().min(OTHERS));
        if !others.is_empty() {
            writeln!(told, "The first {OTHERS} places stand whole. The others:").ok();
        }
        for other in others.iter().take(LISTED) {
            writeln!(told, "- `{}`", other.again).ok();
        }
        let left = others.len().saturating_sub(LISTED);
        if left + files > 0 {
            writeln!(
                told,
                "- {left} more in these files, and {files} files more. A longer text finds fewer."
            )
            .ok();
        }
        Ok((told, found))
    }

    /// What `names` mean, each with its code and callers whole up to the step `callers`, as far as `reader` lacks it.
    fn told(
        &self,
        names: &[String],
        (callers, printed): (WholeSteps, Printed),
        reader: Option<&Reader>,
    ) -> Result<Told, Refusal> {
        let mut told = self.begins();
        let mut items: Vec<Wanted> = Vec::new();
        let mut named: Vec<Listed> = Vec::new();
        let mut lists: Vec<List> = Vec::new();
        let mut is_found = false;
        let room = printed.part();
        let runner = SteadyGit::default();
        let lent = || LentRepo::empty(&runner, GIT)?.borrows_of(&self.folder);
        let (borrowed, _) = lent().map_err(Refusal::of)?;
        let of = (&self.tree, &*self.folder);
        let mut source = Source::of(of, borrowed, self.index.languages());
        let mut texts: Vec<&str> = Vec::new();
        for word in names {
            let meant = self.meant(word);
            is_found |= meant != Meant::Nothing;
            match meant {
                Meant::One(item, others) => {
                    if !others.is_empty() {
                        let head = format!("\nOthers whose names end with `{word}`:\n");
                        lists.push(List {
                            title: format!("Others whose names end with `{word}`"),
                            head,
                            count: others.len(),
                            lines: others.listed(OTHERS),
                        });
                    }
                    if !named.contains(&item) {
                        items.push(self.wanted(&item, self.index.around(&item)));
                        named.push(item);
                    }
                }
                Meant::Several(all) => {
                    if let Some(whole) = self.few(&mut source, &all, room)? {
                        writeln!(
                            told,
                            "\n{} have a name that ends with `{word}`. Each stands here without what is around it.",
                            all.len()
                        )
                        .ok();
                        items.extend(whole);
                        continue;
                    }
                    let head = format!(
                        "\n{} have a name that ends with `{word}`: ask for one by more of its name, or by its file and line.\n",
                        all.len()
                    );
                    lists.push(List {
                        title: format!("What has a name that ends with `{word}`"),
                        head,
                        count: all.len(),
                        lines: all.listed(LISTED),
                    });
                }
                Meant::File(file, holds) => {
                    let lines = holds.iter().take(OUTLINE).map(|item| {
                        format!("{:>6}  `{}`, {}\n", item.at.line, item.name, item.what)
                    });
                    lists.push(List {
                        title: format!("What {file} holds"),
                        head: format!("\n{file} holds {}:\n", holds.len()),
                        count: holds.len(),
                        lines: lines.collect(),
                    });
                }
                Meant::Files(files) => {
                    let lines = files.iter().take(LISTED);
                    lists.push(List {
                        title: format!("Files that end with `{word}`"),
                        head: format!("\n{} files end with `{word}`:\n", files.len()),
                        count: files.len(),
                        lines: lines.map(|file| format!("- {file}\n")).collect(),
                    });
                }
                Meant::Nothing => match self.at_place(&mut source, word, room)? {
                    Some(found) if found.is_empty() => {
                        writeln!(told, "\n`{word}`: no code stands there.").ok();
                    }
                    Some(found) => {
                        is_found = true;
                        items.extend(found);
                    }
                    None => texts.push(word),
                },
            }
        }
        if !texts.is_empty() {
            let hits = source.search(&texts)?;
            for word in texts {
                let (head, found) = self.holding(&mut source, (word, &hits), room)?;
                told += &head;
                is_found |= !found.is_empty();
                items.extend(found);
            }
        }
        let left = items.split_off(items.len().min(LISTED)).len();
        if left > 0 {
            writeln!(
                told,
                "\n{left} more places are left out: ask for fewer at once."
            )
            .ok();
        }
        let taken =
            told.len() + lists.iter().map(|list| list.text().len()).sum::<usize>();
        let code = ByName::of(&items, callers, (printed, taken), |files| {
            source.texts(files)
        })?;
        let above = match reader {
            Some(reader) => reader
                .above((&self.repo, &code.files().collect()), || {
                    let (lent, _) = lent()?;
                    match &self.copy {
                        Some(copy) => lent.borrows_too(copy),
                        None => Ok(lent),
                    }
                })
                .unwrap_or_else(|error| {
                    tracing::warn!(%error, "not known what was read, so all is printed");
                    CodeAbove::default()
                }),
            None => CodeAbove::default(),
        };
        let has_look = !items.is_empty() || !lists.is_empty();
        let mut of_items = code.told(&above);
        let lists = of_items.lists(&above, lists);
        if of_items.spares() {
            told += SPARED;
        }
        told += &lists;
        told += &of_items.text;
        let look = has_look.then(|| of_items.look((&self.repo, &told), &code));
        Ok(Told {
            text: told,
            is_found,
            look,
        })
    }
}

impl Indexed {
    /// The code of each of `all` with nothing around it; none where they are many or longer than `room` bytes together.
    fn few(
        &self,
        source: &mut Source<'_>,
        all: &[Listed],
        room: usize,
    ) -> Result<Option<Vec<Wanted>>, Refusal> {
        if all.len() > OTHERS {
            return Ok(None);
        }
        let texts = source.texts(all.iter().map(|item| &*item.at.file).collect())?;
        let mut size = 0;
        let mut few = Vec::new();
        for item in all {
            let around = self.index.alone(item);
            let text = texts.get(&item.at.file).map_or("", String::as_str);
            let text: Vec<&str> = text.lines().collect();
            let bodies = around.reaches.changed.iter().map(|own| &own.body);
            size += bodies.map(|body| Text(&text).size(body)).sum::<usize>();
            few.push(self.wanted(item, around));
        }
        Ok((size <= room).then_some(few))
    }
}

/// Which lines of a file somebody asks for.
enum Asked {
    /// All.
    File,
    /// One, for what stands there.
    Line(u32),
    /// These.
    Lines(Range<u32>),
}

impl Asked {
    /// The lines that `word` names, as `40` or `40-90`; none where it names none.
    fn of(word: &str) -> Option<Asked> {
        let Some((first, last)) = word.split_once('-') else {
            return word
                .parse()
                .ok()
                .filter(|line| *line < u32::MAX)
                .map(Asked::Line);
        };
        let lines = first.parse().ok()?..last.parse::<u32>().ok()?.checked_add(1)?;
        (!lines.is_empty()).then_some(Asked::Lines(lines))
    }
}

/// The lines of a file, counted from 1.
#[derive(Clone, Copy)]
struct Text<'t>(&'t [&'t str]);

impl Text<'_> {
    fn line(&self, line: u32) -> Option<&str> {
        let before = usize::try_from(line).ok()?.checked_sub(1)?;
        self.0.get(before).copied()
    }

    fn has(&self, line: u32) -> bool {
        self.line(line).is_some()
    }

    /// The bytes that `lines` take in an answer, each with its number and its end.
    fn size(&self, lines: &Range<u32>) -> usize {
        let lines = lines.clone().map_while(|line| self.line(line));
        lines.map(|line| line.len() + 9).sum()
    }

    /// The first of `lines` and the one behind the last, without blank ones at both ends; none where all are blank.
    fn trimmed(&self, lines: Range<u32>) -> Option<(u32, u32)> {
        let there = lines.take_while(|line| self.has(*line));
        let mut full = there
            .filter(|line| self.line(*line).is_some_and(|text| !text.trim().is_empty()));
        let first = full.next()?;
        Some((first, full.last().unwrap_or(first) + 1))
    }
}

/// What the command prints.
struct Told {
    text: String,
    /// Whether one of the names means anything.
    is_found: bool,
    /// What its reader has with it; none where it holds neither code nor a list.
    look: Option<CodeLook>,
}

/// Items that are named by a line each.
trait InLines {
    /// The first `most` of them.
    fn listed(&self, most: usize) -> Vec<String>;
}

impl InLines for Vec<Listed> {
    fn listed(&self, most: usize) -> Vec<String> {
        let first = self.iter().take(most);
        first.map(|item| format!("- {item}\n")).collect()
    }
}

impl Command for CodeArgs {
    fn queue(&self) -> QueueCheck {
        QueueCheck::Read
    }

    fn run(
        self,
        ctx: &mut Context<'_>,
        _checked: Checked<Self>,
    ) -> Result<ExitCode, Refusal> {
        let folder = env::current_dir()
            .map_err(|error| Refusal::new(format!("co code: {error}")))?;
        let own = |here: &Here| here.own(ctx).ok();
        let Some(indexed) = Indexed::at(&folder, self.at.as_deref(), &ctx.company, own)?
        else {
            return Err(Refusal::new(
                "co code: no commit at or before the last one here has an index: the daemon makes them of main and of the open \
                 requests of the repositories that it follows"
                    .to_owned(),
            ));
        };
        let printed = Printed::of(ctx.company.env());
        let callers = match self.callers {
            Some(callers) => callers,
            None => ctx.company.build().review_length()?.callers_whole(),
        };
        let reader = Reader::of(&ctx.company)?;
        let spared = reader.as_ref().filter(|_| !self.whole);
        let Told {
            text,
            is_found,
            look,
        } = indexed.told(&self.names, (callers, printed), spared)?;
        match reader {
            Some(Reader { looks, .. }) => {
                if let Some(Err(error)) = look.map(|look| look.write(&looks)) {
                    // Its reader has it all the same: it is printed once more.
                    tracing::warn!(%error, "what co code printed is not noted");
                }
                ctx.out.print(Whole(text))?;
            }
            None => ctx.out.print(text)?,
        }
        Ok(match is_found {
            true => ExitCode::SUCCESS,
            false => ExitCode::FAILURE,
        })
    }
}
