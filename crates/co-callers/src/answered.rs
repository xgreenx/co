//! What another machine is asked of a commit, and the one place where its answer is read. Whatever code was compiled there may
//! have written that answer, so nothing in it is taken on trust.

use crate::{
    Build,
    Feature,
    Files,
    Index,
    counted::Counted,
    index::{
        Cut as _,
        EachText as _,
        Whole,
    },
    missing::Missing,
    remarks::Remarks,
    texts::Tree,
};
use co_core::{
    AsSeen as _,
    Refuses,
    Repo,
    RunError,
    Sha,
};
use flate2::{
    Compression,
    read::GzDecoder,
    write::GzEncoder,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::BTreeSet,
    io::{
        self,
        BufReader,
        BufWriter,
        Read,
        Write,
    },
    mem,
};

/// The most bytes of an answer as it comes. That of a workspace with 25 crates has 4 MB.
pub const MOST_PACKED: u64 = 32 << 20;
/// The most that they may unpack to. That one has 48 MB.
const MOST: u64 = 256 << 20;

/// What another machine is asked for, which it says again in its answer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Question {
    /// The repository.
    pub repo: Repo,
    /// The commit, as this machine knows it.
    pub commit: Sha,
    /// The tree of its files, [`Files::root`]. The machine that answers names the one that it read, whatever commit held it
    /// there.
    pub tree: Sha,
    /// The code that makes the index: [`MAKER`](crate::MAKER).
    pub maker: String,
    /// The features that are on beside those that cargo has on by itself.
    pub features: BTreeSet<Feature>,
    /// Whether the index keeps the code of its functions.
    pub functions: bool,
    /// What the build gets beside the toolchain: the variable of each folder that it reads, and the place in the home folder
    /// of each whose programs it starts.
    pub lent: BTreeSet<String>,
    /// The system that the code is compiled for, as the compiler names it: another one leaves out other code.
    pub target: String,
}

/// What came of a commit there.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Answered<I = Index> {
    /// Its index, with its tests and what clippy says of it.
    Index(I),
    /// The commit gives none, and why.
    Never(String),
    /// Something else stood in the way, which may pass.
    NotNow(String),
}

/// The form of the file.
#[derive(Serialize, Deserialize)]
struct Written<Q, I> {
    question: Q,
    answered: Answered<I>,
}

/// Why an answer was not read: nothing of it is kept, and nobody may take that for a commit without a find.
#[derive(Debug, thiserror::Error)]
pub enum NotRead {
    /// It ended early, is too large, has a list that is too long, or has another form.
    #[error("the answer does not read: {0}")]
    Text(#[from] serde_json::Error),
    /// It is of something else.
    #[error("the answer is not of what was asked: {0}")]
    Other(&'static str),
    /// It lacks a part that each index of such a commit has.
    #[error("the answer lacks {0}")]
    Lacks(&'static str),
    /// It names a file that is none of the commit.
    #[error("the answer names `{0}`, which is no regular file of the commit")]
    NoFile(String),
    /// It names a lint that is not known here.
    #[error("the answer names the lint `{0}`, which is not known here")]
    NoLint(String),
    /// One of its numbers leads nowhere.
    #[error("the answer names a piece of code that it does not hold")]
    NoItem,
    /// One of its pieces of code ends where no line can follow.
    #[error("the answer names a line that no file has")]
    NoLine,
    /// Git gave no answer about the commit.
    #[error(transparent)]
    Git(#[from] RunError),
}

impl Refuses for NotRead {}

/// Bytes of which only so many are read.
struct Bounded<R> {
    from: R,
    left: u64,
}

impl<R: Read> Read for Bounded<R> {
    fn read(&mut self, into: &mut [u8]) -> io::Result<usize> {
        let read = self.from.read(into)?;
        self.left = u64::try_from(read)
            .ok()
            .and_then(|read| self.left.checked_sub(read))
            .ok_or_else(|| io::Error::other("it is larger than an answer may be"))?;
        Ok(read)
    }
}

impl Answered {
    /// What `index`, made of the files of the commit that `question` names, answers to it. The machine that made it may know
    /// those files by another commit, so it names that one from here on. One that another try may make whole is no answer yet.
    pub fn of(mut index: Index, question: &Question) -> Answered {
        if index.is_part() {
            return Answered::NotNow(index.lacks_now().join(" "));
        }
        index.commit = question.commit.clone();
        if let Some(tests) = &mut index.tests {
            tests.commit = question.commit.clone();
        }
        Answered::Index(index)
    }
}

impl Question {
    /// Writes what was `answered` to it, packed by gzip.
    pub fn answer(&self, answered: &Answered, to: impl Write) -> io::Result<()> {
        let answered = match answered {
            Answered::Index(index) => Answered::Index(Whole::of(index)),
            Answered::Never(why) => Answered::Never(why.clone()),
            Answered::NotNow(why) => Answered::NotNow(why.clone()),
        };
        let question = self;
        let mut packed = BufWriter::new(GzEncoder::new(to, Compression::default()));
        serde_json::to_writer(&mut packed, &Written { question, answered })?;
        let packed = packed
            .into_inner()
            .map_err(io::IntoInnerError::into_error)?;
        packed.finish()?.flush()
    }

    /// What `packed` answers to it, where `files` are those of its commit here and `lints` are the names of all lints. A gap or
    /// a part that the commit keeps from the compiler stays told in the index.
    pub fn read(
        &self,
        packed: &[u8],
        files: &Files<'_>,
        lints: &BTreeSet<&str>,
    ) -> Result<Answered, NotRead> {
        let text = || {
            let packed = Bounded {
                from: packed,
                left: MOST_PACKED,
            };
            BufReader::new(Bounded {
                from: GzDecoder::new(packed),
                left: MOST,
            })
        };
        let Counted = serde_json::from_reader(text())?;
        let Written { question, answered }: Written<Question, Index> =
            serde_json::from_reader(text())?;
        self.is_asked_by(&question)?;
        Ok(match answered {
            Answered::Index(index) => {
                Answered::Index(self.checked(index, &files.tree()?, lints)?)
            }
            Answered::Never(mut why) => {
                why.cut_says();
                Answered::Never(why)
            }
            Answered::NotNow(mut why) => {
                why.cut_says();
                Answered::NotNow(why)
            }
        })
    }

    /// Refuses the answer to another `question`.
    fn is_asked_by(&self, question: &Question) -> Result<(), NotRead> {
        let same = [
            (self.repo == question.repo, "another repository"),
            (self.commit == question.commit, "another commit"),
            (self.tree == question.tree, "other files were read"),
            (self.maker == question.maker, "another version made it"),
            (self.features == question.features, "other features were on"),
            (
                self.functions == question.functions,
                "the code of functions was asked for otherwise",
            ),
            (self.lent == question.lent, "the build got other folders"),
            (
                self.target == question.target,
                "it was compiled for another system",
            ),
        ];
        match same.into_iter().find(|(is_same, _)| !is_same) {
            Some((_, other)) => Err(NotRead::Other(other)),
            None => Ok(()),
        }
    }

    /// `index`, once all that it names is of the commit with the files `tree`; its texts are cut.
    fn checked(
        &self,
        index: Index,
        tree: &Tree,
        lints: &BTreeSet<&str>,
    ) -> Result<Index, NotRead> {
        let tests = index.tests.as_ref();
        if index.commit != self.commit
            || tests.is_some_and(|tests| tests.commit != self.commit)
        {
            return Err(NotRead::Other("its index is of another commit"));
        }
        let is_rust = Build::is_among(&tree.paths());
        let parts = [
            (index.files.is_some(), "the files that were read"),
            (index.lints.is_some(), "what the lints find"),
            (
                index.remarks.is_some() || !is_rust,
                "what clippy says of its Rust",
            ),
            (
                index.flows.is_some() || !is_rust || !self.functions,
                "the code of its functions",
            ),
            // What that machine had not may be here, and a later try may give it: it is no fault of the commit.
            (
                !index.later && index.absent.is_empty(),
                "a part that another try may give",
            ),
        ];
        if let Some((_, part)) = parts.into_iter().find(|(is_there, _)| !is_there) {
            return Err(NotRead::Lacks(part));
        }
        let is_clean = index.remarks.as_ref().is_some_and(Remarks::is_clean);
        if is_clean && index.unread.keys().any(|part| Missing::is_of_root(part)) {
            return Err(NotRead::Lacks("why clippy did not look at a part"));
        }
        index.stands_in(tree)?;
        let found = index.lints.iter().flat_map(|found| found.names());
        for name in found {
            if !lints.contains(name) {
                let mut name = name.to_owned();
                name.cut();
                return Err(NotRead::NoLint(name));
            }
        }
        if !index.is_closed() {
            return Err(NotRead::NoItem);
        }
        let mut parts = index
            .items
            .iter()
            .flat_map(|item| item.parts.iter().flatten());
        if index.items.iter().any(|item| item.last == u32::MAX)
            || parts.any(|part| part.line == u32::MAX)
        {
            return Err(NotRead::NoLine);
        }
        Ok(index.shown())
    }
}

impl Tree {
    /// Refuses `path` where it is none of its regular files.
    fn holds(&self, path: &str) -> Result<(), NotRead> {
        Tree::is_shown_whole(path)?;
        self.has(path)
            .then_some(())
            .ok_or_else(|| NotRead::of(path))
    }

    /// Refuses `path` where its text as a reader sees it is another one: that may lead elsewhere.
    fn is_shown_whole(path: &str) -> Result<(), NotRead> {
        let mut shown = path.to_owned();
        shown.cut();
        (shown == path)
            .then_some(())
            .ok_or_else(|| NotRead::of(path))
    }
}

impl NotRead {
    /// That `path` is no file or folder of the commit.
    fn of(path: &str) -> NotRead {
        NotRead::NoFile(path.escape_debug().take(80).collect())
    }
}

impl Index {
    /// Refuses it where a file that it names is none of `tree`. The code of a submodule is called, and nothing opens a file of
    /// that by its name.
    fn stands_in(&self, tree: &Tree) -> Result<(), NotRead> {
        for item in &self.items {
            match tree.is_below_submodule(&item.at.file) {
                true => Tree::is_shown_whole(&item.at.file)?,
                false => tree.holds(&item.at.file)?,
            }
        }
        for one in self.flows.iter().flatten() {
            match tree.is_below_submodule(&one.root) {
                true => Tree::is_shown_whole(&one.root)?,
                false => tree.holds(&one.root)?,
            }
        }
        let files = self.files.iter().flatten().map(String::as_str);
        let shapes = self.shapes.iter().flatten().map(|one| one.file.as_str());
        let lints = self.lints.iter().flat_map(|lints| lints.files());
        let tests = self.tests.iter().flat_map(|tests| tests.code_files());
        for file in files.chain(shapes).chain(lints).chain(tests) {
            tree.holds(file)?;
        }
        let outside = self.outside.iter().flat_map(|outside| outside.keys());
        let folders = outside.map(String::as_str);
        let lints = self.lints.iter().flat_map(|lints| lints.folders());
        let tests = self.tests.iter().flat_map(|tests| tests.places());
        let remarks = self.remarks.iter().flat_map(|said| said.offers.keys());
        let remarks = remarks.map(|folder| folder.to_str().unwrap_or("/"));
        for place in folders.chain(lints).chain(tests).chain(remarks) {
            Tree::is_shown_whole(place)?;
            if !Tree::is_inside(place) {
                return Err(NotRead::of(place));
            }
        }
        Ok(())
    }

    /// Whether each number in it is that of a piece of code which it holds.
    fn is_closed(&self) -> bool {
        let count = self.items.len();
        let calls = self.items.iter().flat_map(|item| &item.callers);
        let parts = self
            .items
            .iter()
            .flat_map(|item| item.parts.iter().flatten());
        let users = parts.flat_map(|part| &part.users).map(|(by, _)| *by);
        let tests = self.tests.as_ref();
        calls
            .map(|call| call.by)
            .chain(users)
            .all(|by| usize::try_from(by).is_ok_and(|by| by < count))
            && tests.is_none_or(|tests| tests.links.is_closed())
    }

    /// It with its texts as a reader sees them, without a sign that a terminal obeys and none longer than such a text is.
    fn shown(mut self) -> Index {
        if let Some(lints) = &mut self.lints {
            lints.each_text(&mut |text| text.cut_says());
        }
        for shape in self.shapes.iter_mut().flatten() {
            shape.each_text(&mut |text| text.cut_says());
        }
        self.remarks = self.remarks.take().map(Remarks::shown);
        self.cut()
    }
}

impl Remarks {
    /// They as a reader sees them, in no more bytes than those of one commit may take.
    fn shown(mut self) -> Remarks {
        let mut shown = Remarks {
            more: self.more,
            ..Remarks::default()
        };
        for text in &self.said {
            shown.hear(&text.shown());
        }
        for (folder, remarks) in mem::take(&mut self.offers) {
            for remark in &remarks {
                shown.offer(&folder, remark);
            }
        }
        let cut = |mut text: String| {
            text.cut_says();
            text
        };
        shown.unread = self.unread.into_iter().map(cut).collect();
        shown.beside = self.beside.into_iter().map(|text| text.shown()).collect();
        shown
    }
}
