//! The compiler with clippy in it, which cargo starts in the compiler's place for each crate of a workspace. Beside what
//! the compiler makes of a crate it leaves the crate's facts.

#![feature(rustc_private)]

extern crate rustc_abi;
extern crate rustc_ast;
extern crate rustc_attr_ir;
extern crate rustc_attr_parsing;
extern crate rustc_data_structures;
extern crate rustc_driver;
extern crate rustc_errors;
extern crate rustc_hir;
extern crate rustc_interface;
extern crate rustc_lexer;
extern crate rustc_middle;
extern crate rustc_parse;
extern crate rustc_session;
extern crate rustc_span;
extern crate rustc_structures;

mod facts;
mod flow;
mod lints;
mod loops;
mod opens;
mod parses;
mod says;
mod shapes;
mod words;
mod written;

use std::{
    env,
    mem,
    path::Path,
    process::ExitCode,
};

use clippy_utils::sym;
use co_facts::flow::ASKED;
use declare_clippy_lint::LintListBuilder;
use rustc_driver::{
    Callbacks,
    Compilation,
};
use rustc_interface::interface::{
    Compiler,
    Config,
};
use rustc_middle::ty::TyCtxt;
use rustc_session::{
    EarlyDiagCtxt,
    Session,
    config::ErrorOutputType,
};
use rustc_span::Symbol;

use crate::{
    facts::Reads as _,
    flow::Code,
    parses::Parses,
};

rustc_driver::override_c_allocator_in_binary!();

/// The compiler as it is, for what cargo asks of it and for crates whose lints are off.
struct Plain;

impl Callbacks for Plain {}

/// The compiler with clippy's lints.
#[derive(Default)]
struct Clippy {
    /// What it has of the code of the crate's functions.
    code: Code,
}

/// Set where the compiler refuses a crate for what clippy warns of, and for each free function that belongs on a type.
const REFUSES: &str = "CO_REFUSES";

trait Tracks {
    /// Tells cargo what a crate's lints depend on beside its code.
    fn track(&self);
}

impl Tracks for Session {
    fn track(&self) {
        // The maker is compared by its name: the file of another version may be older than the build.
        let variables =
            ["CLIPPY_CONF_DIR", co_facts::MAKER, ASKED, REFUSES].map(|name| {
                (
                    Symbol::intern(name),
                    env::var(name).ok().map(|value| Symbol::intern(&value)),
                )
            });
        self.env_depinfo.borrow_mut().extend(variables);
        let mut files = self.file_depinfo.borrow_mut();
        if Path::new("Cargo.toml").exists() {
            files.insert(sym::Cargo_toml);
        }
        // Another version of this program reads every crate anew.
        if let Some(own) = env::current_exe().ok().as_deref().and_then(Path::to_str) {
            files.insert(Symbol::intern(own));
        }
    }
}

impl Callbacks for Clippy {
    fn config(&mut self, config: &mut Config) {
        config.track_state = Some(Box::new(|session| session.track()));
        config.register_lints = Some(Box::new(|session, store| {
            let mut lints = LintListBuilder::default();
            lints.insert(clippy_lints::declared_lints::LINTS);
            lints.register(store);
            clippy_lints::register_lint_passes(store, clippy_config::Conf::load(session));
        }));
        config.extra_symbols = sym::EXTRA_SYMBOLS.into();
        // As clippy's own driver has it: its lints read the code before it is optimised.
        config.opts.unstable_opts.mir_opt_level = Some(0);
        config.opts.unstable_opts.mir_enable_passes = vec![
            ("CheckNull".to_owned(), false),
            ("CheckAlignment".to_owned(), false),
        ];
        config.opts.unstable_opts.flatten_format_args = false;
    }

    fn after_expansion(&mut self, _: &Compiler, tcx: TyCtxt<'_>) -> Compilation {
        self.code = Code::begin(tcx);
        Compilation::Continue
    }

    fn after_analysis(&mut self, _: &Compiler, tcx: TyCtxt<'_>) -> Compilation {
        let flow = mem::take(&mut self.code).leave(tcx);
        if let Err(error) = tcx.leave_facts(flow) {
            tcx.dcx()
                .err(format!("the facts of this crate were not written: {error}"));
        }
        Compilation::Continue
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
        if words.get(1).is_some_and(|word| word == co_facts::PARSES) {
            let mut parses = match Parses::asked() {
                Ok(parses) => parses,
                Err(error) => early.early_fatal(format!("no files to parse: {error}")),
            };
            rustc_driver::compiler_entrypoint(&parses.words(), &mut parses);
            return ExitCode::SUCCESS;
        }
        let given = |option: &str| {
            words
                .iter()
                .any(|word| word == option || word.starts_with(&format!("{option}=")))
        };
        let asks = given("-vV") || given("--print");
        if let (Ok(root), false) = (env::var("SYSROOT"), given("--sysroot")) {
            words.extend(["--sysroot".to_owned(), root]);
        }
        if asks {
            rustc_driver::compiler_entrypoint(&words, &mut Plain);
        } else {
            words.extend(["--cfg", "clippy"].map(str::to_owned));
            // A crate that denies a lint is read all the same, since its own compiler may not know that lint.
            let lints = match env::var_os(REFUSES) {
                Some(_) => ["-D", "warnings"],
                None => ["--cap-lints", "warn"],
            };
            words.extend(lints.map(str::to_owned));
            rustc_driver::compiler_entrypoint(&words, &mut Clippy::default());
        }
        ExitCode::SUCCESS
    })
}
