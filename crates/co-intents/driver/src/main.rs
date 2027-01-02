//! The compiler, which cargo starts in the compiler's place for each crate of a workspace by `RUSTC_WORKSPACE_WRAPPER`.
//! Where `CO_INTENTS_FACTS` names a folder, it leaves a file there with the facts of the crate.

#![feature(rustc_private)]

extern crate rustc_abi;
extern crate rustc_ast;
extern crate rustc_attr_ir;
extern crate rustc_attr_parsing;
extern crate rustc_driver;
extern crate rustc_hir;
extern crate rustc_interface;
extern crate rustc_middle;
extern crate rustc_parse;
extern crate rustc_session;
extern crate rustc_span;
extern crate rustc_structures;

mod bodies;
mod files;
mod left_out;

use std::{
    env,
    error::Error,
    fs,
    num::NonZero,
    path::{
        Path,
        PathBuf,
    },
    process::{
        self,
        ExitCode,
    },
};

use co_intents::facts::Draft;
use rustc_driver::{
    Callbacks,
    Compilation,
};
use rustc_hir::def_id::LOCAL_CRATE;
use rustc_interface::interface::{
    Compiler,
    Config,
};
use rustc_middle::ty::TyCtxt;
use rustc_session::{
    EarlyDiagCtxt,
    Session,
    config::{
        ErrorOutputType,
        JobsMode,
    },
};
use rustc_span::Symbol;
use rustc_structures::CrateType;

use crate::bodies::Reader;

rustc_driver::override_c_allocator_in_binary!();

/// How many threads read a crate; of all crates together no more run than cargo allows.
const THREADS: NonZero<usize> = NonZero::new(4).unwrap();

/// The variable that names the folder for the facts.
const FOLDER: &str = "CO_INTENTS_FACTS";

trait Tracks {
    /// Tells cargo what the facts depend on beside the crate's code. Without it cargo makes none of a crate that stands built.
    fn track(&self);
}

impl Tracks for Session {
    fn track(&self) {
        let folder = env::var(FOLDER).ok();
        let folder = folder.map(|folder| Symbol::intern(&folder));
        let variable = (Symbol::intern(FOLDER), folder);
        self.env_depinfo.borrow_mut().insert(variable);
        // Another version of this program reads every crate anew.
        if let Some(own) = env::current_exe().ok().as_deref().and_then(Path::to_str) {
            self.file_depinfo.borrow_mut().insert(Symbol::intern(own));
        }
    }
}

/// The compiler as it is.
struct Plain;

impl Callbacks for Plain {
    fn config(&mut self, config: &mut Config) {
        config.track_state = Some(Box::new(|session| session.track()));
    }
}

/// The compiler that leaves facts in this folder.
struct Facts(PathBuf);

impl Callbacks for Facts {
    fn config(&mut self, config: &mut Config) {
        // The code is told as it was written, before it is optimised.
        config.opts.unstable_opts.mir_opt_level = Some(0);
        config.opts.jobs.frontend = JobsMode::Parallel(THREADS);
        config.track_state = Some(Box::new(|session| session.track()));
    }

    fn after_analysis(&mut self, _: &Compiler, tcx: TyCtxt<'_>) -> Compilation {
        if let Err(error) = self.leave(tcx) {
            tcx.dcx()
                .err(format!("the facts of this crate were not written: {error}"));
        }
        Compilation::Continue
    }
}

impl Facts {
    fn leave(&self, tcx: TyCtxt<'_>) -> Result<(), Box<dyn Error>> {
        let krate = tcx.crate_name(LOCAL_CRATE).to_string();
        let root = tcx.sess.local_crate_source_file();
        let root = root.and_then(|root| root.local_path().map(Path::to_owned));
        let root = root.unwrap_or_default();
        let tests = tcx.sess.is_test_crate();
        let mut draft = Draft::new(krate.clone());
        draft.root = root.display().to_string();
        draft.tests = tests;
        // A library, its program, an example and a file of tests may have one name, and the build scripts of all packages
        // have: each says what it is and which file it begins with.
        let program = !tests && tcx.crate_types().contains(&CrateType::Executable);
        let first = root.with_extension("").display().to_string();
        let first = first.replace('/', "-");
        let kind = match (tests, program) {
            (true, _) => format!("{first}.test"),
            (false, true) => format!("{first}.program"),
            (false, false) => "library".to_owned(),
        };
        // Cargo sets these for the tests of a program and for a file of tests. Others name what a library has, with its
        // tests or without.
        let apart = ["CARGO_BIN_NAME", "CARGO_TARGET_TMPDIR"];
        let apart = program || apart.iter().any(|name| env::var_os(name).is_some());
        let mut reader = Reader::new(tcx, draft, apart.then(|| kind.clone()));
        reader.bodies();
        reader.types();
        reader.files()?;
        // Two packages may have a test of one name.
        let package = env::var("CARGO_PKG_NAME").unwrap_or_default();
        let name = format!("{package}.{krate}.{kind}");
        fs::create_dir_all(&self.0)?;
        // Whoever reads meanwhile finds the file before or this one, and no half.
        let half = self.0.join(format!("{name}.{}", process::id()));
        fs::write(&half, reader.draft.written()?)?;
        fs::rename(half, self.0.join(format!("{name}.facts")))?;
        Ok(())
    }
}

fn main() -> ExitCode {
    let early = EarlyDiagCtxt::new(ErrorOutputType::default());
    rustc_driver::init_rustc_env_logger(&early);
    rustc_driver::catch_with_exit_code(move || {
        let mut words = rustc_driver::args::raw_args(&early);
        // Cargo names the compiler that this program stands before.
        if words
            .get(1)
            .is_some_and(|word| Path::new(word).file_stem() == Some("rustc".as_ref()))
        {
            words.remove(1);
        }
        let given = |option: &str| {
            words
                .iter()
                .any(|word| word == option || word.starts_with(&format!("{option}=")))
        };
        let asks = given("-vV") || given("--print");
        if !given("--sysroot") {
            words.extend(["--sysroot", env!("DRIVER_SYSROOT")].map(str::to_owned));
        }
        match env::var_os(FOLDER) {
            Some(folder) if !asks => {
                let mut facts = Facts(folder.into());
                rustc_driver::compiler_entrypoint(&words, &mut facts);
            }
            _ => rustc_driver::compiler_entrypoint(&words, &mut Plain),
        }
        ExitCode::SUCCESS
    })
}
