//! Facts as they lie in files, one for each crate.
//!
//! A file holds the number of this form, the [`Head`], all texts behind one another, and the code of each body. A body's
//! code is read when it is asked for.

use super::{
    Beside,
    Body,
    ENDING,
    FORM,
    Index,
    Inside,
    LeftOut,
    Type,
    index::Found,
    purse,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    cmp::Ordering,
    collections::BTreeSet,
    fs,
    io,
    ops::Range,
    panic,
    path::{
        Path,
        PathBuf,
    },
    thread,
};
use thiserror::Error;

/// Why bytes are no facts of this form.
#[derive(Debug, Error)]
pub enum NoFacts {
    /// They hold something else.
    #[error("it holds no facts: {0}")]
    Form(#[from] postcard::Error),
    /// They hold facts of another version's form.
    #[error(
        "it holds facts of form {0}, and this program reads form {FORM}: have them made anew"
    )]
    Another(u32),
    /// They are not as they were written.
    #[error("it is damaged: have it made anew")]
    Damaged,
    /// They hold so many parts that a stranger may have written them to fill the memory.
    #[error("what it holds takes more than {0} MB of memory")]
    TooMuch(usize),
    /// A number in them leads to nothing that they hold.
    #[error("it contradicts itself")]
    Astray,
}

/// Why a folder of facts is not read.
#[derive(Debug, Error)]
pub enum Unread {
    /// A file or the folder cannot be read.
    #[error("{}: {source}", path.display())]
    File {
        /// Which.
        path: PathBuf,
        /// Why.
        source: io::Error,
    },
    /// A file holds no facts of this form.
    #[error("{}: {source}", path.display())]
    Form {
        /// Which.
        path: PathBuf,
        /// Why.
        source: NoFacts,
    },
    /// No file in it is one of facts.
    #[error("{} holds no file of facts", .0.display())]
    Empty(PathBuf),
}

/// The number of a text among those of its crate. They are numbered in the order of the texts.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct Name(pub(crate) u32);

/// What a file holds beside the texts and the bodies' code.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Head {
    pub(crate) krate: String,
    /// The folder of its package, as its files are named.
    pub(crate) package: String,
    /// The file that the crate begins with.
    pub(crate) root: String,
    /// Whether it was built with its tests.
    pub(crate) tests: bool,
    /// Whether a number that is too large for its type ends the program.
    pub(crate) overflow: bool,
    /// Where each text ends.
    #[serde(deserialize_with = "purse::list")]
    pub(crate) text_ends: Vec<usize>,
    /// Where the code of each body ends.
    #[serde(deserialize_with = "purse::list")]
    pub(crate) inside_ends: Vec<usize>,
    #[serde(deserialize_with = "purse::list")]
    pub(crate) files: Vec<Name>,
    #[serde(deserialize_with = "purse::list")]
    pub(crate) around: Vec<Beside<Name>>,
    #[serde(deserialize_with = "purse::list")]
    pub(crate) left_out: Vec<LeftOut<Name>>,
    #[serde(deserialize_with = "purse::list")]
    pub(crate) types: Vec<Type<Name>>,
    #[serde(deserialize_with = "purse::list")]
    pub(crate) bodies: Vec<Body<Name>>,
    pub(crate) index: Index,
}

impl Head {
    pub(crate) fn written(
        &self,
        texts: &str,
        insides: &[u8],
    ) -> postcard::Result<Vec<u8>> {
        let mut held = postcard::to_extend(texts, postcard::to_allocvec(self)?)?;
        held.extend_from_slice(insides);
        let mut bytes = postcard::to_allocvec(&(FORM, crc32fast::hash(&held)))?;
        bytes.append(&mut held);
        Ok(bytes)
    }
}

/// What the compiler says of one crate.
#[derive(Debug)]
pub struct CrateFacts {
    head: Head,
    /// The whole file.
    bytes: Vec<u8>,
    /// Where all texts stand in it.
    texts: Range<usize>,
    /// Where the code of the bodies begins.
    insides: usize,
}

/// Where the part of `all` begins and ends that lies between the end before `at` and that of `at`.
fn part(ends: &[usize], at: usize) -> Option<Range<usize>> {
    let start = match at.checked_sub(1) {
        Some(before) => *ends.get(before)?,
        None => 0,
    };
    Some(start..*ends.get(at)?)
}

impl CrateFacts {
    /// The facts that the files of `folder` hold, by the files' names. Of a crate that was built with its tests and
    /// without them the first alone is taken: it holds all that the other does, but for what stands behind `cfg(not(test))`.
    pub fn read(folder: &Path) -> Result<Vec<Self>, Unread> {
        let mut files = fs::read_dir(folder)
            .and_then(|all| {
                all.map(|one| Ok(one?.path()))
                    .collect::<io::Result<Vec<_>>>()
            })
            .map_err(|source| Unread::File {
                path: folder.to_owned(),
                source,
            })?;
        files.retain(|file| file.extension().is_some_and(|ending| ending == ENDING));
        files.sort();
        if files.is_empty() {
            return Err(Unread::Empty(folder.to_owned()));
        }
        let all = thread::scope(|scope| {
            let read: Vec<_> = files
                .into_iter()
                .map(|path| scope.spawn(move || Self::of_file(path)))
                .collect();
            read.into_iter()
                .map(|one| one.join().unwrap_or_else(|why| panic::resume_unwind(why)))
                .collect::<Result<Vec<_>, _>>()
        })?;
        Ok(Self::each_once(all))
    }

    /// Those of `all` without the crates that are there with their tests too, and each once that is there twice, byte for
    /// byte: cargo builds a crate anew for a build script that uses it.
    pub fn each_once(all: Vec<Self>) -> Vec<Self> {
        let mut once: Vec<Self> = Vec::with_capacity(all.len());
        for one in all {
            if once.iter().all(|other| other.bytes != one.bytes) {
                once.push(one);
            }
        }
        let mut all = once;
        let tested: BTreeSet<_> = all
            .iter()
            .filter(|one| one.head.tests)
            .map(|one| one.head.root.clone())
            .collect();
        all.retain(|one| one.head.tests || !tested.contains(&one.head.root));
        all
    }

    fn of_file(path: PathBuf) -> Result<Self, Unread> {
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(source) => return Err(Unread::File { path, source }),
        };
        Self::of(bytes).map_err(|source| Unread::Form { path, source })
    }

    /// The facts that `bytes` hold, which a program of ours wrote or [`CrateFacts::checked`] let pass.
    pub fn of(bytes: Vec<u8>) -> Result<Self, NoFacts> {
        let (found, rest) = postcard::take_from_bytes(&bytes)?;
        if found != FORM {
            return Err(NoFacts::Another(found));
        }
        let (told, rest) = postcard::take_from_bytes::<u32>(rest)?;
        if told != crc32fast::hash(rest) {
            return Err(NoFacts::Damaged);
        }
        let (head, rest) = purse::within(|| postcard::take_from_bytes(rest))?;
        let (texts, insides) = postcard::take_from_bytes::<&str>(rest)?;
        let insides = bytes.len() - insides.len();
        Ok(Self {
            head,
            texts: insides - texts.len()..insides,
            insides,
            bytes,
        })
    }

    /// The same of bytes that other people's code may have written: each text, body and number in them is looked at once, so
    /// that whoever reads the facts later finds all that they name.
    pub fn checked(bytes: &[u8]) -> Result<Self, NoFacts> {
        let facts = Self::of(bytes.to_vec())?;
        match facts.holds_all()? {
            true => Ok(facts),
            false => Err(NoFacts::Astray),
        }
    }

    fn holds_all(&self) -> Result<bool, NoFacts> {
        let Head {
            text_ends,
            inside_ends,
            bodies,
            ..
        } = &self.head;
        let all = self.bytes.get(self.texts.clone());
        let all = all.and_then(|all| str::from_utf8(all).ok());
        let all = all.ok_or(NoFacts::Astray)?;
        let insides = self.bytes.get(self.insides..).ok_or(NoFacts::Astray)?;
        let texts: Option<Vec<&str>> = (0..text_ends.len())
            .map(|at| all.get(part(text_ends, at)?))
            .collect();
        let is_whole = texts.is_some_and(|texts| texts.is_sorted_by(|a, b| a < b))
            && text_ends.last().copied().unwrap_or(0) == all.len()
            && inside_ends.len() == bodies.len()
            && inside_ends.last().copied().unwrap_or(0) == insides.len();
        if !is_whole {
            return Ok(false);
        }
        let mut is_told = true;
        let mut name = |name: &Name| {
            is_told &= (name.0 as usize) < text_ends.len();
            *name
        };
        self.head.files.iter().for_each(|one| {
            name(one);
        });
        self.head.around.iter().for_each(|one| {
            one.map(&mut name);
        });
        self.head.left_out.iter().for_each(|one| {
            one.map(&mut name);
        });
        self.head.types.iter().for_each(|one| {
            one.map(&mut name);
        });
        let mut found = Found::default();
        for (at, body) in bodies.iter().enumerate() {
            let bytes = part(inside_ends, at)
                .and_then(|ends| insides.get(ends))
                .ok_or(NoFacts::Astray)?;
            let (inside, rest) =
                purse::within(|| postcard::take_from_bytes::<Inside<Name>>(bytes))?;
            // The first local is what it gives back.
            if !rest.is_empty() || !inside.holds_all() || body.args >= inside.locals.len()
            {
                return Ok(false);
            }
            body.map(&mut name);
            inside.map(&mut |one| {
                name(one);
            });
            found.add(body, &inside);
        }
        Ok(is_told && Index::from(found) == self.head.index)
    }

    /// The crate's name, as code writes it.
    pub fn name(&self) -> &str {
        &self.head.krate
    }

    /// The file that it begins with.
    pub fn root(&self) -> &str {
        &self.head.root
    }

    /// Whether it was built with its tests.
    pub fn tests(&self) -> bool {
        self.head.tests
    }

    /// Whether it was built so that a number which is too large for its type ends the program. Where it was not, its code
    /// has [`Misfit::Overflow`](super::Misfit) only where the smallest number may be divided by -1.
    pub fn overflow(&self) -> bool {
        self.head.overflow
    }

    /// Where its code calls, makes and sets what.
    pub fn index(&self) -> &Index {
        &self.head.index
    }

    /// The text of a name; empty for one that the file has not, as a damaged one may say.
    pub fn text(&self, name: Name) -> &str {
        part(&self.head.text_ends, name.0 as usize)
            .and_then(|ends| self.bytes.get(self.texts.clone())?.get(ends))
            .and_then(|text| str::from_utf8(text).ok())
            .unwrap_or_default()
    }

    /// The name of a text, where the crate has it.
    pub fn named(&self, text: &str) -> Option<Name> {
        let (mut low, mut high) = (0, u32::try_from(self.head.text_ends.len()).ok()?);
        while low < high {
            let middle = low + (high - low) / 2;
            match self.text(Name(middle)).cmp(text) {
                Ordering::Less => low = middle + 1,
                Ordering::Equal => return Some(Name(middle)),
                Ordering::Greater => high = middle,
            }
        }
        None
    }

    /// Its structs and enums, and the enums of others that its code branches by.
    pub fn types(&self) -> impl Iterator<Item = Type<&str>> {
        let types = self.head.types.iter();
        types.map(|one| one.map(&mut |name| self.text(*name)))
    }

    /// Its functions and closures, by their numbers.
    pub fn bodies(&self) -> impl Iterator<Item = Body<&str>> {
        let bodies = self.head.bodies.iter();
        bodies.map(|one| one.map(|name| self.text(*name)))
    }

    /// The code of the body with this number.
    pub fn inside(&self, body: usize) -> Inside<&str> {
        let bytes = part(&self.head.inside_ends, body)
            .and_then(|ends| self.bytes.get(self.insides..)?.get(ends))
            .unwrap_or_default();
        // The file's digest was right, so these are the bytes that were written.
        let inside: Inside<Name> = postcard::from_bytes(bytes).unwrap_or(Inside {
            locals: Vec::new(),
            blocks: Vec::new(),
            crashes: Vec::new(),
        });
        inside.map(&mut |name| self.text(*name))
    }

    /// The folder of its package, as its files are named.
    pub fn package(&self) -> &str {
        &self.head.package
    }

    /// The files that the compiler read for it.
    pub fn files(&self) -> impl Iterator<Item = &str> {
        self.head.files.iter().map(|name| self.text(*name))
    }

    /// The files of code in its package's folder.
    pub fn around(&self) -> impl Iterator<Item = Beside<&str>> {
        let around = self.head.around.iter();
        around.map(|one| one.map(&mut |name| self.text(*name)))
    }

    /// What the files that were read hold beside the crate.
    pub fn left_out(&self) -> impl Iterator<Item = LeftOut<&str>> {
        let left_out = self.head.left_out.iter();
        left_out.map(|one| one.map(&mut |name| self.text(*name)))
    }
}
