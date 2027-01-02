//! Facts as they lie in files, one for each crate.
//!
//! A file holds the number of this form, the [`Head`], all texts behind one another, and the code of each body. A body's
//! code is read when it is asked for.

use super::{
    Body,
    Index,
    Inside,
    LeftOut,
    Type,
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

/// The number of the form: another one is not read.
const FORM: u32 = 5;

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
    /// A file holds something else than facts.
    #[error("{} holds no facts: {source}", path.display())]
    Form {
        /// Which.
        path: PathBuf,
        /// Why.
        source: postcard::Error,
    },
    /// A file holds facts of another version's form.
    #[error("{} holds facts of form {found}, and this program reads form {FORM}: have them made anew", path.display())]
    Another {
        /// Which.
        path: PathBuf,
        /// Its form.
        found: u32,
    },
    /// A file is not as it was written.
    #[error("{} is damaged: have it made anew", .0.display())]
    Damaged(PathBuf),
    /// No file in it ends with `.facts`.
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
    /// Where each text ends.
    pub(crate) text_ends: Vec<usize>,
    /// Where the code of each body ends.
    pub(crate) inside_ends: Vec<usize>,
    pub(crate) files: Vec<Name>,
    pub(crate) around: Vec<(Name, Vec<Name>)>,
    pub(crate) left_out: Vec<LeftOut<Name>>,
    pub(crate) types: Vec<Type<Name>>,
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

/// The part of `all` between the end before `at` and that of `at`.
fn part(ends: &[usize], at: usize) -> Option<(usize, usize)> {
    let start = match at.checked_sub(1) {
        Some(before) => *ends.get(before)?,
        None => 0,
    };
    Some((start, *ends.get(at)?))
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
        files.retain(|file| file.extension().is_some_and(|ending| ending == "facts"));
        files.sort();
        if files.is_empty() {
            return Err(Unread::Empty(folder.to_owned()));
        }
        let mut all = thread::scope(|scope| {
            let read: Vec<_> = files
                .into_iter()
                .map(|path| scope.spawn(move || Self::of_file(path)))
                .collect();
            read.into_iter()
                .map(|one| one.join().unwrap_or_else(|why| panic::resume_unwind(why)))
                .collect::<Result<Vec<_>, _>>()
        })?;
        let tested: BTreeSet<_> = all
            .iter()
            .filter(|one| one.head.tests)
            .map(|one| one.head.root.clone())
            .collect();
        all.retain(|one| one.head.tests || !tested.contains(&one.head.root));
        Ok(all)
    }

    fn of_file(path: PathBuf) -> Result<Self, Unread> {
        let bytes = match fs::read(&path) {
            Ok(bytes) => bytes,
            Err(source) => return Err(Unread::File { path, source }),
        };
        let form = |source| Unread::Form {
            path: path.clone(),
            source,
        };
        let (found, rest) = postcard::take_from_bytes(&bytes).map_err(form)?;
        if found != FORM {
            return Err(Unread::Another { path, found });
        }
        let (told, rest) = postcard::take_from_bytes::<u32>(rest).map_err(form)?;
        if told != crc32fast::hash(rest) {
            return Err(Unread::Damaged(path));
        }
        let (head, rest) = postcard::take_from_bytes(rest).map_err(form)?;
        let (texts, insides) = postcard::take_from_bytes::<&str>(rest).map_err(form)?;
        let insides = bytes.len() - insides.len();
        Ok(Self {
            head,
            texts: insides - texts.len()..insides,
            insides,
            bytes,
        })
    }

    /// The crate's name, as code writes it.
    pub(crate) fn name(&self) -> &str {
        &self.head.krate
    }

    /// Whether it was built with its tests.
    pub(crate) fn tests(&self) -> bool {
        self.head.tests
    }

    pub(crate) fn index(&self) -> &Index {
        &self.head.index
    }

    /// The text of a name; empty for one that the file has not, as a damaged one may say.
    pub(crate) fn text(&self, name: Name) -> &str {
        part(&self.head.text_ends, name.0 as usize)
            .and_then(|(start, end)| self.bytes.get(self.texts.clone())?.get(start..end))
            .and_then(|text| str::from_utf8(text).ok())
            .unwrap_or_default()
    }

    /// The name of a text, where the crate has it.
    pub(crate) fn named(&self, text: &str) -> Option<Name> {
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

    pub(crate) fn types(&self) -> impl Iterator<Item = Type<&str>> {
        let types = self.head.types.iter();
        types.map(|one| one.map(&mut |name| self.text(*name)))
    }

    pub(crate) fn bodies(&self) -> impl Iterator<Item = Body<&str>> {
        let bodies = self.head.bodies.iter();
        bodies.map(|one| one.map(|name| self.text(*name)))
    }

    /// The code of the body with this number.
    pub(crate) fn inside(&self, body: usize) -> Inside<&str> {
        let bytes = part(&self.head.inside_ends, body)
            .and_then(|(start, end)| self.bytes.get(self.insides..)?.get(start..end))
            .unwrap_or_default();
        // The file's digest was right, so these are the bytes that the driver wrote.
        let inside: Inside<Name> = postcard::from_bytes(bytes).unwrap_or(Inside {
            locals: Vec::new(),
            blocks: Vec::new(),
        });
        inside.map(&mut |name| self.text(*name))
    }

    pub(crate) fn package(&self) -> &str {
        &self.head.package
    }

    pub(crate) fn files(&self) -> impl Iterator<Item = &str> {
        self.head.files.iter().map(|name| self.text(*name))
    }

    /// The files of code in its package's folder, each with the words of one that it does not read and that may serve.
    pub(crate) fn around(&self) -> impl Iterator<Item = (&str, &[Name])> {
        let around = self.head.around.iter();
        around.map(|(name, words)| (self.text(*name), words.as_slice()))
    }

    pub(crate) fn left_out(&self) -> impl Iterator<Item = LeftOut<&str>> {
        let left_out = self.head.left_out.iter();
        left_out.map(|one| one.map(&mut |name| self.text(*name)))
    }
}
