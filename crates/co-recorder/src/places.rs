//! Where the functions of a counted program stand in the code, by the map that the compiler left in it.

use crate::counts::Numbers as _;
use co_callers::RanFunction;
use flate2::read::ZlibDecoder;
use md5::{
    Digest as _,
    Md5,
};
use object::{
    Object as _,
    ObjectSection as _,
};
use std::{
    collections::HashMap,
    io::Read as _,
};

/// The section with the names of the files.
const FILES: &str = "__llvm_covmap";
/// The section with the regions of each function.
const FUNCTIONS: &str = "__llvm_covfun";
/// The bytes before the names of a crate's files.
const FILES_HEAD: usize = 16;
/// The bytes before the regions of a function.
const FUNCTION_HEAD: usize = 28;
/// The low bits of a region's first number say that it has a counter.
const COUNTED: u64 = 0b11;
/// Or that a macro's regions stand there.
const EXPANDED: u64 = 0b100;

/// Why the map of a program does not read.
#[derive(Debug, thiserror::Error)]
pub enum PlacesError {
    /// It is no program.
    #[error(transparent)]
    Program(#[from] object::Error),
    /// Its map has another form.
    #[error("the map of the program's functions reads otherwise at {0}")]
    Form(&'static str),
}

/// The bytes of a map, from the first on.
struct Bytes<'b>(&'b [u8]);

impl<'b> Bytes<'b> {
    /// The next number, seven bits a byte.
    fn number(&mut self) -> Option<u64> {
        let mut number = 0u64;
        for shift in (0..u64::BITS).step_by(7) {
            let (byte, rest) = self.0.split_first()?;
            self.0 = rest;
            number |= u64::from(byte & 0x7f).checked_shl(shift)?;
            if byte & 0x80 == 0 {
                return Some(number);
            }
        }
        None
    }

    fn size(&mut self) -> Option<usize> {
        self.number()?.try_into().ok()
    }

    fn take(&mut self, many: usize) -> Option<&'b [u8]> {
        let (taken, rest) = self.0.split_at_checked(many)?;
        self.0 = rest;
        Some(taken)
    }

    /// The names of a crate's files: the first is the folder that it was compiled in.
    fn files(mut self) -> Option<Vec<String>> {
        let (many, whole, packed) = (self.size()?, self.size()?, self.size()?);
        let mut text = Vec::new();
        match packed {
            0 => text.extend(self.take(whole)?),
            _ => {
                let packed = self.take(packed)?;
                ZlibDecoder::new(packed).read_to_end(&mut text).ok()?;
            }
        }
        let mut text = Bytes(&text);
        let names = (0..many).map(|_| {
            let size = text.size()?;
            String::from_utf8(text.take(size)?.to_vec()).ok()
        });
        names.collect()
    }

    /// The number of the first file that a function stands in, with its first and its last line there.
    fn lines(mut self) -> Option<Option<(usize, u32, u32)>> {
        let files: Vec<usize> = self.sizes()?;
        let expressions = self.size()?;
        for _ in 0..expressions.checked_mul(2)? {
            self.number()?;
        }
        for file in files {
            let regions = self.size()?;
            let (mut line, mut first, mut last) = (0, u64::MAX, 0);
            for _ in 0..regions {
                let kind = self.number()?;
                if kind & (COUNTED | EXPANDED) == 0 {
                    // Two counters of a branch, two or five numbers of a condition.
                    let more = match kind >> 3 {
                        0 | 2 => 0,
                        4 | 5 => 2,
                        6 => 5,
                        _ => return None,
                    };
                    for _ in 0..more {
                        self.number()?;
                    }
                }
                line += self.number()?;
                self.number()?;
                let more = self.number()?;
                self.number()?;
                first = first.min(line);
                last = last.max(line + more);
            }
            if regions > 0 {
                return Some(Some((file, first.try_into().ok()?, last.try_into().ok()?)));
            }
        }
        Some(None)
    }

    fn sizes(&mut self) -> Option<Vec<usize>> {
        let many = self.size()?;
        (0..many).map(|_| self.size()).collect()
    }
}

/// The functions of counted programs, each by the digest of its symbol; none where it stands outside of the repository.
#[derive(Debug, Default)]
pub struct Places(HashMap<u64, Option<RanFunction>>);

impl Places {
    /// Takes in those of `program`, which was compiled in the folder `root`.
    pub fn take(&mut self, program: &[u8], root: &str) -> Result<(), PlacesError> {
        let program = object::File::parse(program)?;
        let section = |name: &str| {
            let section = program.section_by_name(name);
            section.map_or(Ok(&[][..]), |section| section.data())
        };
        let mut files = HashMap::new();
        let mut rest = section(FILES)?;
        while let Some(size) = rest.half(4) {
            let form = || PlacesError::Form("the names of files");
            let end = FILES_HEAD + size as usize;
            let names = rest.get(FILES_HEAD..end).ok_or_else(form)?;
            let digest = Md5::digest(names).as_slice().word(0).ok_or_else(form)?;
            files.insert(digest, Bytes(names).files().ok_or_else(form)?);
            rest = rest.get(end.next_multiple_of(8)..).unwrap_or_default();
        }
        let mut rest = section(FUNCTIONS)?;
        while let Some(size) = rest.half(8) {
            let form = || PlacesError::Form("a function");
            let name = rest.word(0).ok_or_else(form)?;
            let of = rest.word(20).ok_or_else(form)?;
            let end = FUNCTION_HEAD + size as usize;
            let regions = rest.get(FUNCTION_HEAD..end).ok_or_else(form)?;
            if let Some((file, first, last)) = Bytes(regions).lines().ok_or_else(form)? {
                let names = files.get(&of).ok_or_else(form)?;
                let file = names.get(file).ok_or_else(form)?;
                let function = file.below(root).map(|file| RanFunction {
                    file: file.to_owned(),
                    first,
                    last,
                });
                self.0.entry(name).or_insert(function);
            }
            rest = rest.get(end.next_multiple_of(8)..).unwrap_or_default();
        }
        Ok(())
    }

    /// The function whose symbol has the digest `name`: none where no program holds it, and none within where it is not of the
    /// repository.
    pub fn of(&self, name: u64) -> Option<Option<&RanFunction>> {
        self.0.get(&name).map(Option::as_ref)
    }
}

/// The name of a file, as the compiler was told it.
trait Below {
    /// The same as seen from the repository in the folder `root`; none where it lies elsewhere.
    fn below(&self, root: &str) -> Option<&str>;
}

impl Below for str {
    fn below(&self, root: &str) -> Option<&str> {
        match self.strip_prefix(root) {
            Some(below) => below.strip_prefix('/'),
            None if self.starts_with('/') => None,
            None => Some(self),
        }
    }
}
