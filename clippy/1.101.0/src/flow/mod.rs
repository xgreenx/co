//! The code of a crate's functions, in a file beside its other facts.

mod bodies;
mod files;
mod left_out;

use std::{
    any::Any,
    collections::HashMap,
    env,
    fs,
    io,
    panic::{
        self,
        AssertUnwindSafe,
    },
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
    LOCAL_CRATE,
    LocalDefId,
};
use rustc_middle::{
    mir,
    ty::TyCtxt,
};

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
    written: HashMap<LocalDefId, (Body<Name>, Inside<Name>)>,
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
            let draft = Draft::new(tcx.crate_name(LOCAL_CRATE).to_string());
            let mut reader = Reader::new(tcx, draft);
            let written = all
                .iter()
                .map(|(id, body)| (*id, reader.body_of(*id, body)))
                .collect();
            Begun {
                draft: reader.draft,
                written,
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
        let mut reader = Reader::new(tcx, self.draft);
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
