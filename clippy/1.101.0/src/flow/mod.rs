//! The code of a crate's functions, in a file beside its other facts.

mod bodies;
mod files;
mod left_out;

use std::{
    any::Any,
    collections::{
        HashMap,
        HashSet,
    },
    env,
    fs,
    io,
    panic::{
        self,
        AssertUnwindSafe,
    },
    path::Path,
};

use co_facts::flow::{
    ASKED,
    Body,
    Draft,
    ENDING,
    Flow,
    Inside,
    MOST,
    Name,
    digest,
};
use rustc_hir::def_id::{
    DefId,
    LOCAL_CRATE,
    LocalDefId,
};
use rustc_middle::{
    mir,
    ty::TyCtxt,
};
use rustc_structures::CrateType;

use bodies::Reader;

/// What a build that asks for the code of functions gets of a crate.
#[derive(Default)]
pub(crate) enum Code {
    /// Nobody asked.
    #[default]
    Unasked,
    /// Its async functions as they are written, with the texts that they name.
    Begun(Begun),
    /// None, and why.
    Not(String),
}

/// A crate of which the async functions are read.
pub(crate) struct Begun {
    draft: Draft,
    /// What stands behind its own paths.
    apart: Option<String>,
    written: HashMap<LocalDefId, (Body<Name>, Inside<Name>)>,
    /// The enums of others that they branch by.
    foreign: HashSet<DefId>,
}

impl Code {
    /// Reads the async functions of a crate that is not analysed yet: what the compiler makes of one afterwards is a state
    /// machine, which tells no order of its steps.
    pub(crate) fn begin(tcx: TyCtxt<'_>) -> Code {
        if env::var_os(ASKED).is_none() {
            return Code::Unasked;
        }
        let read = panic::catch_unwind(AssertUnwindSafe(|| {
            let ids = tcx.hir_body_owners();
            // All are copied before one is read: to read one may have the compiler go on with another.
            let all: Vec<(LocalDefId, mir::Body<'_>)> = ids
                .filter(|id| tcx.is_coroutine(id.to_def_id()))
                .map(|id| (id, tcx.mir_promoted(id).0.borrow().clone()))
                .collect();
            let (draft, apart) = tcx.draft();
            let mut reader = Reader::new(tcx, draft, apart.clone());
            let written = all
                .iter()
                .map(|(id, body)| (*id, reader.awaited(*id, body)))
                .collect();
            Begun {
                draft: reader.draft,
                apart,
                written,
                foreign: reader.foreign,
            }
        }));
        match read {
            Ok(begun) => Code::Begun(begun),
            Err(why) => Code::Not(why.said()),
        }
    }

    /// Leaves the file of the crate, which is analysed by now, and tells what became of it. Whatever goes wrong here leaves the
    /// build and the other facts as they are.
    pub(crate) fn leave(self, tcx: TyCtxt<'_>) -> Option<Flow> {
        let begun = match self {
            Code::Unasked => return None,
            Code::Begun(begun) => begun,
            Code::Not(why) => return Some(Flow::Not(why)),
        };
        let written = panic::catch_unwind(AssertUnwindSafe(|| begun.leave(tcx)));
        Some(match written {
            Ok(Ok(flow)) => flow,
            Ok(Err(error)) => Flow::Not(format!("its file was not written: {error}")),
            Err(why) => Flow::Not(why.said()),
        })
    }
}

impl Begun {
    fn leave(self, tcx: TyCtxt<'_>) -> io::Result<Flow> {
        let mut reader = Reader::new(tcx, self.draft, self.apart);
        reader.foreign = self.foreign;
        reader.bodies(self.written);
        reader.types();
        reader.files()?;
        let bytes = reader.draft.written().map_err(io::Error::other)?;
        let size = bytes.len() as u64;
        if size > MOST {
            return Ok(Flow::Not(format!(
                "its file would take {} MB, and one may take {}",
                size >> 20,
                MOST >> 20
            )));
        }
        fs::write(tcx.output_filenames(()).with_extension(ENDING), &bytes)?;
        Ok(Flow::Written(digest(&bytes)))
    }
}

trait Begins {
    /// The facts of the crate before its code is read, and what stands behind its own paths where no other crate can name it:
    /// a library, its program, an example and a file of tests may have one name, and the build scripts of all packages have.
    fn draft(self) -> (Draft, Option<String>);
}

impl Begins for TyCtxt<'_> {
    fn draft(self) -> (Draft, Option<String>) {
        let root = self.sess.local_crate_source_file();
        let root = root.and_then(|root| root.local_path().map(Path::to_owned));
        let root = root.unwrap_or_default();
        let mut draft = Draft::new(self.crate_name(LOCAL_CRATE).to_string());
        draft.root = root.display().to_string();
        draft.tests = self.sess.is_test_crate();
        draft.overflow = self.sess.overflow_checks();
        let program = !draft.tests && self.crate_types().contains(&CrateType::Executable);
        // Cargo sets these for the tests of a program and for a file of tests. Others name what a library has, with its tests
        // or without.
        let apart = ["CARGO_BIN_NAME", "CARGO_TARGET_TMPDIR"];
        let apart = program || apart.iter().any(|name| env::var_os(name).is_some());
        let apart = apart.then(|| {
            let first = root.with_extension("").display().to_string();
            let kind = match program {
                true => "program",
                false => "test",
            };
            format!("{}.{kind}", first.replace('/', "-"))
        });
        (draft, apart)
    }
}

trait Said {
    /// What a panic said, in one line.
    fn said(&self) -> String;
}

impl Said for Box<dyn Any + Send> {
    fn said(&self) -> String {
        let text = self
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| self.downcast_ref::<&str>().copied());
        let first = text.and_then(|text| text.lines().next());
        let first = first.unwrap_or("the compiler gave no answer");
        format!("its code was not read: {first}")
    }
}
