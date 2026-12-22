//! Sets `CO_USAGE_CODE`, a digest of the crate's sources, subfolders included: a daemon reads back the log reads it
//! kept only when its build reads logs with the same code.

use std::env;
use std::fs;
use std::io;
use std::path::PathBuf;

use sha2::{Digest, Sha256};

fn main() -> io::Result<()> {
    let crate_folder = env::var_os("CARGO_MANIFEST_DIR").ok_or_else(|| io::Error::other("no CARGO_MANIFEST_DIR"))?;
    let sources = PathBuf::from(crate_folder).join("src");
    println!("cargo::rerun-if-changed={}", sources.display());
    let mut files = Vec::new();
    let mut folders = vec![sources.clone()];
    while let Some(folder) = folders.pop() {
        for found in fs::read_dir(&folder)? {
            let path = found?.path();
            if path.is_dir() {
                folders.push(path);
            } else {
                files.push(path);
            }
        }
    }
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
    println!("cargo::rustc-env=CO_USAGE_CODE={}", hex::encode(code.finalize()));
    Ok(())
}
