//! Sets `CO_SESSION_CODE`, a digest of the crate's sources: a daemon reads back the transcript reads it saved only
//! when its build reads transcripts with the same code.

use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;

use sha2::{Digest, Sha256};

fn main() -> io::Result<()> {
    let crate_folder = env::var_os("CARGO_MANIFEST_DIR").ok_or_else(|| io::Error::other("no CARGO_MANIFEST_DIR"))?;
    let sources = PathBuf::from(crate_folder).join("src");
    println!("cargo::rerun-if-changed={}", sources.display());
    let mut files = fs::read_dir(&sources)?
        .map(|found| found.map(|found| found.path()))
        .collect::<io::Result<Vec<PathBuf>>>()?;
    files.sort();
    let mut code = Sha256::new();
    for file in files {
        code.update(
            file.strip_prefix(&sources)
                .unwrap_or(&file)
                .as_os_str()
                .as_encoded_bytes(),
        );
        code.update(fs::read(&file)?);
    }
    println!("cargo::rustc-env=CO_SESSION_CODE={}", hex::encode(code.finalize()));
    Ok(())
}
