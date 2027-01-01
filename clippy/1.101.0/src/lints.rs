//! The lint that needs to see one crate alone: free functions that belong on a type.

use std::path::PathBuf;

use co_facts::{
    ENDING,
    Free,
    Held,
};
use rustc_hir::{
    PatKind,
    def::DefKind,
    def_id::{
        CrateNum,
        LOCAL_CRATE,
        LocalDefId,
    },
};
use rustc_middle::ty::{
    self,
    Ty,
    TyCtxt,
};
use rustc_span::{
    Span,
    sym,
};

use crate::{
    facts::Reads as _,
    written::Written,
};

/// What holds one value of another type, which is what the function takes.
const AROUND: [&str; 8] = [
    "Arc",
    "Box",
    "MutexGuard",
    "Option",
    "Pin",
    "Rc",
    "RwLockReadGuard",
    "RwLockWriteGuard",
];

/// What the lints find in one crate.
pub(crate) trait Lints<'tcx> {
    /// The free functions that may belong on the type of their first parameter, but for those that `written` tells a macro
    /// or a framework wants free.
    fn free_functions(self, written: &Written<'tcx>) -> Vec<(Span, Free)>;
}

impl<'tcx> Lints<'tcx> for TyCtxt<'tcx> {
    fn free_functions(self, written: &Written<'tcx>) -> Vec<(Span, Free)> {
        let functions = self.hir_crate_items(()).definitions();
        let functions = functions.filter(|id| {
            self.def_kind(*id) == DefKind::Fn && !self.def_span(*id).from_expansion()
        });
        let free = functions.filter_map(|id| {
            let name = self.item_name(id);
            let span = self.item_ident(id).span;
            let (file, line, _) = self.lines(span);
            let place = (file, line);
            if written.handed.contains_key(&place)
                || written.named.contains(name.as_str())
            {
                return None;
            }
            let ((file, line), signature) = (place, self.signature(id)?);
            let (takes, lent) = self.taken(*signature.inputs().first()?)?;
            let output = match self.asyncness(id).is_async() {
                true => self.get_impl_future_output_ty(signature.output())?,
                false => signature.output(),
            };
            let free = Free {
                file,
                line,
                name: name.to_string(),
                takes,
                lent,
                gives: self.given(output),
            };
            Some((span, free))
        });
        free.collect()
    }
}

/// What a function takes and gives.
trait Takes<'tcx> {
    /// The parameters and the answer of the function `id`; none where its first parameter has no name.
    fn signature(self, id: LocalDefId) -> Option<ty::FnSig<'tcx>>;

    /// The type that a parameter of type `of` holds, and whether it is borrowed; none of a part of the language, and of
    /// what a trait stands for.
    fn taken(self, of: Ty<'tcx>) -> Option<(Held, bool)>;

    /// The types that a value of type `of` holds; none where one of them has no name.
    fn given(self, of: Ty<'tcx>) -> Option<Vec<Held>>;

    /// Whether the crate `of` is one of the workspace, which left its facts beside what was made of it.
    fn is_ours(self, of: CrateNum) -> bool;

    /// Whether `of` holds a value alone: two of them compare, or a list of others makes one. A type of the workspace is none,
    /// and no record, whose fields everybody reads.
    fn is_value(self, of: ty::AdtDef<'tcx>) -> bool;
}

impl<'tcx> Takes<'tcx> for TyCtxt<'tcx> {
    fn signature(self, id: LocalDefId) -> Option<ty::FnSig<'tcx>> {
        // An extractor taken apart is a web framework's handler, and an unnamed parameter answers a signature that another
        // function asks for.
        let first = self.hir_maybe_body_owned_by(id)?.params.first()?;
        let signature = self.fn_sig(id).instantiate_identity().skip_norm_wip();
        matches!(first.pat.kind, PatKind::Binding(..)).then(|| signature.skip_binder())
    }

    fn taken(self, of: Ty<'tcx>) -> Option<(Held, bool)> {
        match of.kind() {
            ty::Ref(_, inner, _) => self.taken(*inner).map(|(held, _)| (held, true)),
            ty::Adt(adt, args) => {
                let name = self.item_name(adt.did());
                match AROUND.contains(&name.as_str()) && !adt.did().is_local() {
                    true => self.taken(args.types().next()?),
                    false => {
                        let held = Held {
                            path: self.path_of(adt.did()),
                            is_value: self.is_value(*adt),
                        };
                        Some((held, false))
                    }
                }
            }
            _ => None,
        }
    }

    fn given(self, of: Ty<'tcx>) -> Option<Vec<Held>> {
        match of.kind() {
            ty::Tuple(parts) => {
                let parts: Option<Vec<_>> =
                    parts.iter().map(|part| self.given(part)).collect();
                parts.map(|parts| parts.concat())
            }
            ty::Array(part, _) => self.given(*part),
            ty::Dynamic(..) | ty::Alias(..) => None,
            ty::Adt(_, args) => {
                let within = args.types().next().map(|part| self.given(part));
                let mut held = within.unwrap_or_else(|| Some(Vec::new()))?;
                held.extend(self.taken(of).map(|(held, _)| held));
                Some(held)
            }
            _ => Some(Vec::new()),
        }
    }

    fn is_ours(self, of: CrateNum) -> bool {
        let has_facts = |made: &PathBuf| {
            let name = made.file_name().and_then(|name| name.to_str());
            name.and_then(|name| name.strip_prefix("lib"))
                .is_some_and(|name| {
                    made.with_file_name(name).with_extension(ENDING).is_file()
                })
        };
        of == LOCAL_CRATE || self.used_crate_source(of).paths().any(has_facts)
    }

    fn is_value(self, of: ty::AdtDef<'tcx>) -> bool {
        let is_record = of.is_struct()
            && !self.is_standard(of.did())
            && of.non_enum_variant().ctor.is_none()
            && of.all_fields().any(|field| field.vis.is_public());
        let whole = self
            .type_of(of.did())
            .instantiate_identity()
            .skip_norm_wip();
        let tells = [
            self.lang_items().eq_trait(),
            self.get_diagnostic_item(sym::FromIterator),
        ];
        !self.is_ours(of.did().krate)
            && !is_record
            && tells
                .into_iter()
                .flatten()
                .any(|of| self.non_blanket_impls_for_ty(of, whole).next().is_some())
    }
}
