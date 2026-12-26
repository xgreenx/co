//! What `git cat-file --batch` prints: for each name it is given, a line and the object, or a line alone.

use thiserror::Error;

/// Bytes of a SHA-1 object id inside a tree object; the company's repositories use git's default SHA-1 format.
const OID_BYTES: usize = 20;

/// One object of a repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitObject {
    /// Its id.
    pub id: String,
    /// `blob`, `tree`, `commit` or `tag`.
    pub kind: String,
    /// Its bytes.
    pub data: Vec<u8>,
}

/// One entry of a tree object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TreeEntry {
    /// The file name.
    pub name: String,
    /// Its blob or tree id.
    pub id: String,
}

/// Why an answer holds no object where one was asked for.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum GitObjectError {
    /// It ended before the object's line did.
    #[error("no header")]
    NoHeader,
    /// The object's line is of no form git writes.
    #[error("{0}")]
    Header(String),
    /// It ended before the object did.
    #[error("cut short")]
    Short,
}

/// The objects of one answer, read in the order of the names git was given.
pub struct GitObjects<'a>(&'a [u8]);

impl<'a> GitObjects<'a> {
    /// Those of `answer`, all that `git cat-file --batch` printed.
    pub fn of(answer: &'a [u8]) -> GitObjects<'a> {
        GitObjects(answer)
    }

    /// The next name's object; none for a name git has no object for.
    pub fn read(&mut self) -> Result<Option<GitObject>, GitObjectError> {
        let end = self
            .0
            .iter()
            .position(|b| *b == b'\n')
            .ok_or(GitObjectError::NoHeader)?;
        let (header, rest) = self.0.split_at(end);
        let header = String::from_utf8_lossy(header).into_owned();
        let rest = rest.get(1..).unwrap_or_default();
        let bad = || GitObjectError::Header(header.clone());
        // Before the words are told apart: the name stands here as it was asked for, spaces included.
        if [" missing", " ambiguous"]
            .iter()
            .any(|end| header.ends_with(end))
        {
            self.0 = rest;
            return Ok(None);
        }
        match header.split(' ').collect::<Vec<_>>().as_slice() {
            [id, kind, size] => {
                let size: usize = size.parse().map_err(|_| bad())?;
                let data = rest.get(..size).ok_or(GitObjectError::Short)?.to_vec();
                self.0 = rest.get(size + 1..).unwrap_or_default();
                Ok(Some(GitObject {
                    id: (*id).to_owned(),
                    kind: (*kind).to_owned(),
                    data,
                }))
            }
            _ => Err(bad()),
        }
    }
}

impl GitObject {
    /// The entries of a tree object, in git's order; none when its bytes are not a whole tree.
    pub fn entries(&self) -> Option<Vec<TreeEntry>> {
        if self.kind != "tree" {
            return None;
        }
        let mut rest = self.data.as_slice();
        let mut entries = Vec::new();
        while !rest.is_empty() {
            let space = rest.iter().position(|b| *b == b' ')?;
            let nul = rest.iter().position(|b| *b == 0)?;
            let name = rest.get(space + 1..nul)?;
            let id = rest.get(nul + 1..nul + 1 + OID_BYTES)?;
            entries.push(TreeEntry {
                name: String::from_utf8_lossy(name).into_owned(),
                id: hex::encode(id),
            });
            rest = &rest[nul + 1 + OID_BYTES..];
        }
        Some(entries)
    }
}
