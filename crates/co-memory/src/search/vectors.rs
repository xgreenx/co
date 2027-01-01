//! The passages' vectors kept on disk, keyed by each passage's SHA-256, so a changed graph encodes only its new
//! passages: one record per passage, its 32-byte digest then its vector as little-endian f32.

use std::{
    collections::{
        HashMap,
        HashSet,
    },
    fs,
    path::PathBuf,
};

use co_core::{
    IfThere as _,
    Replace as _,
};
use sha2::{
    Digest,
    Sha256,
};

use crate::rank::SearchError;

/// A passage's SHA-256.
type Sum = [u8; 32];

/// The file and the vectors it holds.
pub(crate) struct Vectors {
    path: PathBuf,
    /// Each vector's length.
    width: usize,
    known: HashMap<Sum, Vec<f32>>,
}

impl Vectors {
    /// The vectors at `path`, each `width` long; none when the file is missing.
    pub(crate) fn read(path: PathBuf, width: usize) -> Result<Vectors, SearchError> {
        let bytes = fs::read(&path)
            .if_there()
            .map_err(|source| SearchError::file(&path, source))?
            .unwrap_or_default();
        let record = 32 + 4 * width;
        if bytes.len() % record != 0 {
            return Err(SearchError::Vectors { path, width });
        }
        let known = bytes
            .chunks_exact(record)
            .map(|record| {
                let (sum, vector) = record.split_at(32);
                let mut key = [0_u8; 32];
                key.copy_from_slice(sum);
                let vector = vector
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|&bytes| f32::from_le_bytes(bytes))
                    .collect();
                (key, vector)
            })
            .collect();
        Ok(Vectors { path, width, known })
    }

    /// The passage's vector, when kept.
    pub(crate) fn get(&self, passage: &str) -> Option<&[f32]> {
        self.known.get(&Self::sum(passage)).map(Vec::as_slice)
    }

    /// Those of `passages` without a kept vector, each once.
    pub(crate) fn missing<'p>(
        &self,
        passages: impl Iterator<Item = &'p str>,
    ) -> Vec<&'p str> {
        let mut seen = HashSet::new();
        passages
            .filter(|passage| {
                let sum = Self::sum(passage);
                !self.known.contains_key(&sum) && seen.insert(sum)
            })
            .collect()
    }

    /// Adds the passages' vectors, laid end to end.
    pub(crate) fn add(&mut self, passages: &[&str], vectors: &[f32]) {
        for (passage, vector) in passages.iter().zip(vectors.chunks_exact(self.width)) {
            self.known.insert(Self::sum(passage), vector.to_vec());
        }
    }

    /// Throws away the vector of each passage that is none of `passages`.
    pub(crate) fn forget_all_but<'p>(
        &mut self,
        passages: impl Iterator<Item = &'p str>,
    ) -> Result<(), SearchError> {
        let stand: HashSet<Sum> = passages.map(Self::sum).collect();
        let before = self.known.len();
        self.known.retain(|sum, _| stand.contains(sum));
        match self.known.len() == before {
            true => Ok(()),
            false => self.write(),
        }
    }

    /// Writes the file again whole: a reader sees the old file or the new one, never part of one.
    pub(crate) fn write(&self) -> Result<(), SearchError> {
        let mut bytes = Vec::with_capacity(self.known.len() * (32 + 4 * self.width));
        for (sum, vector) in &self.known {
            bytes.extend_from_slice(sum);
            vector
                .iter()
                .for_each(|x| bytes.extend_from_slice(&x.to_le_bytes()));
        }
        if let Some(folder) = self.path.parent() {
            fs::create_dir_all(folder)
                .map_err(|source| SearchError::file(folder, source))?;
        }
        self.path
            .replace_with(&bytes)
            .map_err(|source| SearchError::file(&self.path, source))
    }

    fn sum(passage: &str) -> Sum {
        Sha256::digest(passage.as_bytes()).into()
    }
}
