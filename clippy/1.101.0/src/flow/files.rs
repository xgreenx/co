//! Which files the compiler read for a crate, and which lie around it.

use std::{
    collections::BTreeSet,
    env,
    fs,
    io,
    path::{
        Path,
        PathBuf,
    },
};

use co_facts::flow::{
    Beside,
    stands_apart,
};
use rustc_span::{
    SourceFile,
    def_id::LOCAL_CRATE,
};

use super::bodies::Reader;

impl Reader<'_> {
    /// Takes in the crate's files, what it leaves out of them, and the other files of its package.
    pub(crate) fn files(&mut self) -> io::Result<()> {
        let here = env::current_dir()?;
        // Cargo names a crate's files below the folder that it starts the compiler in, or by their whole path: the package's
        // folder is named as they are.
        let package = env::var_os("CARGO_MANIFEST_DIR").map(PathBuf::from);
        let package = match package {
            Some(all) if Path::new(&self.draft.root).is_relative() => {
                Some(all.below(&here)?.map(Path::to_owned).unwrap_or(all))
            }
            package => package,
        };
        let map = self.tcx.sess.source_map();
        let files: Vec<_> = map
            .files()
            .iter()
            .filter(|file| file.cnum == LOCAL_CRATE && file.is_code())
            .cloned()
            .collect();
        for file in files {
            let name = file.name.prefer_local_unconditionally().to_string();
            let name = self.draft.name(name);
            self.draft.files.push(name);
            self.leave_out(&file);
        }
        let Some(package) = package else {
            return Ok(());
        };
        let mut around = Vec::new();
        let folder = here.join(&package);
        folder.code_below(&mut around)?;
        around.sort();
        // Each crate of a package finds the same files, so the library alone keeps their words, where there is one.
        let library = package.join("src/lib.rs");
        let keeps =
            Path::new(&self.draft.root) == library || !here.join(&library).exists();
        for file in around {
            let below = file.strip_prefix(&folder).unwrap_or(&file);
            let name = self.draft.name(package.join(below).display().to_string());
            let words = match keeps
                && !self.draft.files.contains(&name)
                && !stands_apart(below)
            {
                true => self.words_of(&file),
                false => BTreeSet::new(),
            };
            let words = words.into_iter().map(|word| self.draft.name(word));
            let words = words.collect();
            self.draft.around.push(Beside { file: name, words });
        }
        self.draft.package = package.display().to_string();
        Ok(())
    }
}

trait IsCode {
    /// Whether it is a file of Rust, and no text that the code takes in.
    fn is_code(&self) -> bool;
}

impl IsCode for SourceFile {
    fn is_code(&self) -> bool {
        let name = self.name.prefer_local_unconditionally().to_string();
        self.is_real_file() && Path::new(&name).extension() == Some("rs".as_ref())
    }
}

trait Below {
    /// The part of a path that follows `folder`, whichever links lead there. Links in that part stay, as cargo names files
    /// by them.
    fn below(&self, folder: &Path) -> io::Result<Option<&Path>>;
}

impl Below for Path {
    fn below(&self, folder: &Path) -> io::Result<Option<&Path>> {
        let folder = folder.canonicalize()?;
        let mut below = None;
        for above in self.ancestors() {
            if above.canonicalize()? == folder {
                below = self.strip_prefix(above).ok();
            }
        }
        Ok(below)
    }
}

trait Holds {
    /// Takes in the files of Rust below a package's folder, but for those of a package inside of it and of a build.
    fn code_below(&self, files: &mut Vec<PathBuf>) -> io::Result<()>;
}

impl Holds for Path {
    fn code_below(&self, files: &mut Vec<PathBuf>) -> io::Result<()> {
        for one in fs::read_dir(self)? {
            let one = one?;
            let path = one.path();
            if one.file_type()?.is_dir() {
                let is_apart = path.join("Cargo.toml").exists()
                    || path.join("CACHEDIR.TAG").exists()
                    || one.file_name().as_encoded_bytes().starts_with(b".");
                if !is_apart {
                    path.code_below(files)?;
                }
            } else if path.extension() == Some("rs".as_ref()) {
                files.push(path);
            }
        }
        Ok(())
    }
}
