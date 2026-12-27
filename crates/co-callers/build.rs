//! Names what makes an index, by a digest of the code of this crate, of the facts' form and of each clippy: an index that
//! other code made is made anew.

use std::{
    env,
    fs,
    hash::{
        DefaultHasher,
        Hasher as _,
    },
    io,
    path::{
        Path,
        PathBuf,
    },
};

/// What takes part, from this crate's folder on.
const PARTS: [&str; 3] = ["src", "../co-facts/src", "../../clippy"];
/// What lies in a clippy's folder and is no code of ours: its build, and the source of clippy, which the file `commit` pins.
const LEFT_OUT: [&str; 2] = ["target", "source"];

fn main() -> Result<(), Box<dyn std::error::Error>> {
    println!("cargo::rerun-if-changed=build.rs");
    let own = PathBuf::from(env::var("CARGO_MANIFEST_DIR")?);
    let mut files = Vec::new();
    for part in PARTS {
        files.extend(files_below(&own.join(part))?);
    }
    files.sort_unstable();
    let mut digest = DefaultHasher::new();
    for file in files {
        println!("cargo::rerun-if-changed={}", file.display());
        // Cargo looks through a whole folder for a new file: never through one with a build in it.
        if let Some(folder) = file.parent().filter(|folder| folder.ends_with("src")) {
            println!("cargo::rerun-if-changed={}", folder.display());
        }
        let name = file.strip_prefix(&own)?.to_string_lossy().into_owned();
        for part in [name.as_bytes(), &fs::read(&file)?] {
            digest.write_usize(part.len());
            digest.write(part);
        }
    }
    // Not by the name that the facts' maker has: this crate is read by a clippy of ours too.
    println!("cargo::rustc-env=CO_CALLERS_CODE={:016x}", digest.finish());
    Ok(())
}

/// The files below `folder`.
fn files_below(folder: &Path) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let path = entry.path();
        if !entry.file_type()?.is_dir() {
            files.push(path);
        } else if !LEFT_OUT.iter().any(|name| path.ends_with(name)) {
            files.extend(files_below(&path)?);
        }
    }
    Ok(files)
}
