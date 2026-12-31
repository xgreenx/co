//! Names a program by its code.

use std::{
    env,
    error::Error,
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

/// What lies in a clippy's folder and is no code of ours: its build, and the source of clippy, which the file `commit` pins.
const LEFT_OUT: [&str; 2] = ["target", "source"];

/// The code of a program: folders and files, from the folder of the package that its build script stands in on.
pub struct Code<'c> {
    /// What it is made of.
    pub parts: &'c [&'c str],
    /// What of these has no part in what the program makes, each by its whole path.
    pub without: &'c [&'c str],
}

impl Code<'_> {
    /// What makes an index of callers, for the package `co-callers`: its code but for `apart`, the facts' form, what tells
    /// deployed contracts from others, and each clippy.
    pub const OF_INDEX: Code<'static> = Code {
        parts: &[
            "src",
            "../co-facts/src",
            "../co-core/src/solidity.rs",
            "../../clippy",
        ],
        without: &["src/apart.rs", "src/apart"],
    };

    /// A digest of it, by which the build script goes again once it changes.
    pub fn digest(&self) -> Result<String, Box<dyn Error>> {
        println!("cargo::rerun-if-changed=build.rs");
        self.digest_from(Path::new(&env::var("CARGO_MANIFEST_DIR")?))
    }

    /// A digest of it for the package in the folder `own`.
    pub fn digest_from(&self, own: &Path) -> Result<String, Box<dyn Error>> {
        let mut files = Vec::new();
        for part in self.parts {
            let part = own.join(part);
            match part.is_dir() {
                true => files.extend(part.files_below()?),
                false => files.push(part),
            }
        }
        for left_out in self.without {
            let left_out = own.join(left_out);
            let before = files.len();
            files.retain(|file| !file.starts_with(&left_out));
            if files.len() == before {
                return Err(
                    format!("{} holds no code to leave out", left_out.display()).into()
                );
            }
        }
        files.sort_unstable();
        let mut digest = DefaultHasher::new();
        for file in files {
            println!("cargo::rerun-if-changed={}", file.display());
            // Cargo looks through a whole folder for a new file: never through one with a build in it.
            if let Some(folder) = file.parent().filter(|folder| folder.ends_with("src")) {
                println!("cargo::rerun-if-changed={}", folder.display());
            }
            let name = file.strip_prefix(own)?.to_string_lossy().into_owned();
            for part in [name.as_bytes(), &fs::read(&file)?] {
                digest.write_usize(part.len());
                digest.write(part);
            }
        }
        Ok(format!("{:016x}", digest.finish()))
    }
}

/// A folder of code.
trait Folder {
    /// The files below it.
    fn files_below(&self) -> io::Result<Vec<PathBuf>>;
}

impl Folder for Path {
    fn files_below(&self) -> io::Result<Vec<PathBuf>> {
        let mut files = Vec::new();
        for entry in fs::read_dir(self)? {
            let entry = entry?;
            let path = entry.path();
            if !entry.file_type()?.is_dir() {
                files.push(path);
            } else if !LEFT_OUT.iter().any(|name| path.ends_with(name)) {
                files.extend(path.files_below()?);
            }
        }
        Ok(files)
    }
}
