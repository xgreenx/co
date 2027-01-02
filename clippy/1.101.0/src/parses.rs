//! The compiler's parser alone, for files whose crate does not compile.

use std::{
    io::{
        self,
        Write as _,
    },
    mem,
    path::Path,
};

use co_facts::{
    ParseAsk,
    Parsed,
};
use rustc_ast::Crate;
use rustc_driver::{
    Callbacks,
    Compilation,
};
use rustc_interface::interface::Compiler;

use crate::written::Written;

/// Reads files one by one and writes what they hold to the standard output, as a [`Parsed`].
pub(crate) struct Parses(ParseAsk);

impl Parses {
    /// What the standard input asks for.
    pub(crate) fn asked() -> io::Result<Parses> {
        Ok(Parses(ParseAsk::read(io::stdin().lock())?))
    }

    /// The compiler's words. Its own crate is the standard input, which has nothing left.
    pub(crate) fn words(&self) -> [String; 4] {
        [
            "rustc".to_owned(),
            format!("--edition={}", self.0.edition),
            "--crate-type=lib".to_owned(),
            "-".to_owned(),
        ]
    }
}

impl Callbacks for Parses {
    fn after_crate_root_parsing(
        &mut self,
        compiler: &Compiler,
        _: &mut Crate,
    ) -> Compilation {
        let errors = compiler.sess.dcx();
        // The parser goes on behind many an error, and tells it.
        errors.make_silent();
        let mut written = Written::of(&compiler.sess);
        let mut unread = Vec::new();
        for path in mem::take(&mut self.0.files) {
            let file = compiler.sess.source_map().load_file(Path::new(&path));
            match file.is_ok_and(|file| written.read(&file)) {
                true => written.files.push(path),
                false => unread.push(path),
            }
        }
        errors.reset_err_count();
        let parsed = Parsed {
            files: written.files,
            finds: written.finds,
            runs: written.runs,
            values: written.values,
            unread,
        };
        let told = parsed.written().map_err(io::Error::from);
        if let Err(error) = told.and_then(|told| io::stdout().lock().write_all(&told)) {
            errors.err(format!("what the files hold was not written: {error}"));
        }
        Compilation::Stop
    }
}
