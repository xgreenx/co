//! The system's random bytes.

use std::{
    fs::File,
    io::{
        self,
        Read as _,
    },
};

/// Where they come from.
pub const RANDOM: &str = "/dev/urandom";

/// What the system draws.
pub trait Random: Sized {
    /// One that nobody can guess.
    fn random() -> io::Result<Self>;
}

impl<const N: usize> Random for [u8; N] {
    fn random() -> io::Result<Self> {
        let mut bytes = [0; N];
        File::open(RANDOM)?.read_exact(&mut bytes)?;
        Ok(bytes)
    }
}
