//! Finds places in a repository's Rust source where a type would keep a caller from a mistake or hold a function. It
//! reads the source and builds nothing. What it knows of a repository's types it learns from that repository.

pub mod names;
pub mod numbers;
pub mod objects;
pub mod place;
pub mod rust_file;

pub use names::Names;
pub use objects::Objects;
pub use place::{Finding, Place};
pub use rust_file::RustFile;

/// What the source of a whole repository says about its types.
#[derive(Debug)]
pub struct Repository<'s> {
    names: Names<'s>,
    objects: Objects<'s>,
}

impl<'s> Repository<'s> {
    /// What `sources` say.
    pub fn of(sources: &'s [RustFile]) -> Repository<'s> {
        Repository {
            names: Names::of(sources),
            objects: Objects::of(sources),
        }
    }

    /// Every place in `source`, by line.
    pub fn places(&self, source: &RustFile) -> Vec<Place> {
        let mut places = self.names.swaps(source);
        places.extend(source.numbers());
        places.extend(self.objects.methods(source));
        places.sort_by_key(|place| place.line);
        places
    }
}
