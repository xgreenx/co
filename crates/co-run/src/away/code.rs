//! The files that a reading laid beside its answer, each named by a digest of its bytes, and how those that are asked for come
//! over: packed by gzip, each as `<name> <size>`, a line's end and its bytes.

use std::{
    collections::BTreeMap,
    fs::File,
    io::{
        self,
        BufRead as _,
        BufReader,
        ErrorKind,
        Read as _,
        Write,
    },
    str::FromStr,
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

/// The ending of the folder in which a reading lays such files, beside its answer.
pub const CODE: &str = "flows";
/// The signs of a digest.
const DIGEST: usize = 64;
/// The most bytes of a file's first line.
const LINE: u64 = 200;

/// The name of such a file: the digest of its bytes, a dot and an ending.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub(crate) struct CodeName(String);

/// A text that is no such name.
#[derive(Debug, thiserror::Error)]
#[error("`{0}` names no file by its bytes")]
pub(crate) struct NoCodeName(String);

impl CodeName {
    pub(crate) fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for CodeName {
    type Error = NoCodeName;

    fn try_from(text: String) -> Result<CodeName, NoCodeName> {
        let is_one = text.split_once('.').is_some_and(|(digest, ending)| {
            let is_plain = |one: u8| one.is_ascii_alphanumeric() || one == b'-';
            digest.len() == DIGEST
                && digest.bytes().all(|one| one.is_ascii_hexdigit())
                && !ending.is_empty()
                && ending.bytes().all(is_plain)
        });
        match is_one {
            true => Ok(CodeName(text)),
            false => Err(NoCodeName(text)),
        }
    }
}

impl FromStr for CodeName {
    type Err = NoCodeName;

    fn from_str(text: &str) -> Result<CodeName, NoCodeName> {
        text.to_owned().try_into()
    }
}

impl From<CodeName> for String {
    fn from(name: CodeName) -> String {
        name.0
    }
}

/// Files on their way.
pub(crate) struct Packing<W: Write>(GzEncoder<W>);

impl<W: Write> Packing<W> {
    pub(crate) fn to(to: W) -> Packing<W> {
        Packing(GzEncoder::new(to, Compression::fast()))
    }

    /// Adds `file`, which is of any size: a build of the project's wrote it.
    pub(crate) fn add(&mut self, name: &CodeName, file: &File) -> io::Result<()> {
        let size = file.metadata()?.len();
        writeln!(self.0, "{} {size}", name.as_str())?;
        match io::copy(&mut file.take(size), &mut self.0)? == size {
            true => Ok(()),
            false => Err(ErrorKind::UnexpectedEof.into()),
        }
    }

    pub(crate) fn ends(self) -> io::Result<()> {
        self.0.finish()?.flush()
    }
}

/// The files that `packed` holds, in no more than `most` bytes together. Nobody has looked at them yet.
pub(crate) fn unpacked(
    packed: &[u8],
    most: u64,
) -> io::Result<BTreeMap<String, Vec<u8>>> {
    let mut left = most;
    let mut from = BufReader::new(GzDecoder::new(packed));
    let mut files = BTreeMap::new();
    loop {
        let mut line = String::new();
        if from.by_ref().take(LINE).read_line(&mut line)? == 0 {
            return Ok(files);
        }
        let garbled = || io::Error::other("the files that came do not read");
        let (name, size) = line
            .strip_suffix('\n')
            .and_then(|line| line.split_once(' '))
            .and_then(|(name, size)| Some((name, size.parse::<u64>().ok()?)))
            .ok_or_else(garbled)?;
        left = left.checked_sub(size).ok_or_else(|| {
            io::Error::other("the files that came are larger than they may be")
        })?;
        let mut bytes = Vec::new();
        from.by_ref().take(size).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != size {
            return Err(garbled());
        }
        files.insert(name.to_owned(), bytes);
    }
}
