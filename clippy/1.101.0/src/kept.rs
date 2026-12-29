//! What a program keeps by serde: which types it gives to serde, what lies in them, the constants that a file may be named
//! by, and the tests that read an older text.

use std::collections::BTreeSet;

use clippy_utils::is_test_function;
use co_facts::{
    Carrier,
    Constant,
    Passed,
    Reader,
};
use rustc_attr_ir::find_attr;
use rustc_hir::{
    Expr,
    ExprKind,
    def::DefKind,
    def_id::{
        DefId,
        LocalDefId,
    },
    intravisit::{
        self,
        Visitor,
    },
};
use rustc_middle::ty::{
    self,
    GenericArgs,
    Interner as _,
    Ty,
    TyCtxt,
    TypeckResults,
    TypingEnv,
};
use rustc_span::{
    ExpnKind,
    MacroKind,
};

use crate::{
    facts::{
        Heads as _,
        Reads as _,
    },
    opens::Opening as _,
    says::Saying as _,
};

/// The traits by which serde writes and reads.
const SERDE: [&str; 3] = ["Deserialize", "DeserializeOwned", "Serialize"];

/// What a crate keeps by serde.
pub(crate) trait Kept: Sized {
    /// What `gives` tells of the program; nothing in a crate that is compiled with its tests.
    fn of_program<T>(self, gives: fn(Self) -> Vec<T>) -> Vec<T>;

    /// What the types that derive one of serde's traits hold.
    fn carriers(self) -> Vec<Carrier>;

    /// The types that a call gives to serde, or that an `impl` names where its trait asks for one that serde takes. What a
    /// derive writes gives the parts of a type alone, which [`Kept::carriers`] tells.
    fn passed(self) -> Vec<Passed>;

    /// The constants that are a number or a text.
    fn constants(self) -> Vec<Constant>;

    /// The tests that run by themselves and name a file of [`Reader::FOLDER`].
    fn readers(self) -> Vec<Reader>;

    /// Whether `of` is one of serde's traits, or asks for one.
    fn is_serde(self, of: DefId) -> bool;
}

impl<'tcx> Kept for TyCtxt<'tcx> {
    fn of_program<T>(self, gives: fn(Self) -> Vec<T>) -> Vec<T> {
        match self.sess.is_test_crate() {
            true => Vec::new(),
            false => gives(self),
        }
    }

    fn carriers(self) -> Vec<Carrier> {
        let types = self.hir_crate_items(()).definitions();
        let types = types.filter(|id| {
            matches!(self.def_kind(*id), DefKind::Struct | DefKind::Enum)
                && self.derived_by(*id).into_iter().any(|of| self.is_serde(of))
        });
        let carriers = types.map(|id| {
            let fields = self.adt_def(id).all_fields();
            let held = fields.flat_map(|field| {
                let of = self.type_of(field.did).instantiate_identity();
                self.named_in(of.skip_norm_wip())
            });
            Carrier {
                path: self.path_of(id.to_def_id()),
                holds: held.map(|of| self.path_of(of)).collect(),
            }
        });
        carriers.collect()
    }

    fn passed(self) -> Vec<Passed> {
        let mut passed = BTreeSet::new();
        for owner in self.hir_body_owners() {
            let is_derived = self
                .hir_parent_owner_iter(self.local_def_id_to_hir_id(owner))
                .any(|(above, _)| {
                    self.is_automatically_derived(above.def_id.to_def_id())
                });
            if is_derived {
                continue;
            }
            let mut calls = Calls {
                tcx: self,
                typeck: self.typeck(owner),
                env: TypingEnv::post_analysis(self, owner),
                passed: &mut passed,
            };
            calls.visit_body(self.hir_body_owned_by(owner));
        }
        for id in self.hir_crate_items(()).definitions() {
            if self.def_kind(id) != DefKind::AssocTy {
                continue;
            }
            let Some(asked) = self.trait_item_of(id) else {
                continue;
            };
            let bounds = self
                .item_bounds(asked)
                .instantiate_identity()
                .skip_norm_wip();
            let mut traits = bounds.iter().filter_map(|bound| bound.as_trait_clause());
            if !traits.any(|bound| self.is_serde(bound.def_id())) {
                continue;
            }
            let by = self.trait_of_assoc(asked).map(|of| self.path_of(of));
            let of = self.type_of(id).instantiate_identity().skip_norm_wip();
            passed.extend(self.named_in(of).into_iter().map(|of| Passed {
                path: self.path_of(of),
                by: by.clone(),
            }));
        }
        passed.into_iter().collect()
    }

    fn constants(self) -> Vec<Constant> {
        let constants = self.hir_crate_items(()).definitions().filter_map(|id| {
            let is_constant = matches!(
                self.def_kind(id),
                DefKind::Const { .. } | DefKind::AssocConst { .. }
            );
            if !is_constant || self.generics_of(id).requires_monomorphization(self) {
                return None;
            }
            let body = self.hir_maybe_body_owned_by(id)?;
            let number = || {
                let of = self.type_of(id).instantiate_identity().skip_norm_wip();
                let value = self.const_eval_poly(id.to_def_id()).ok()?;
                let value = value.try_to_scalar_int().filter(|_| of.is_integral())?;
                Some(value.to_bits_unchecked().to_string())
            };
            Some(Constant {
                file: self.lines(self.def_span(id)).0,
                path: self.path_of(id.to_def_id()),
                value: self.text_in(id.to_def_id()).or_else(number)?,
                built: matches!(
                    body.value.span.ctxt().outer_expn_data().kind,
                    ExpnKind::Macro(MacroKind::Bang, name) if name.as_str() == "env"
                ),
            })
        });
        constants.collect()
    }

    fn readers(self) -> Vec<Reader> {
        if !self.sess.is_test_crate() {
            return Vec::new();
        }
        let tests = self.hir_crate_items(()).definitions().filter(|id| {
            self.def_kind(*id) == DefKind::Fn
                && is_test_function(self, *id)
                && !find_attr!(self, *id, Ignore { .. })
        });
        let readers = tests.flat_map(|id| {
            let texts = self.says(id).into_iter().flat_map(|said| said.texts);
            let named = texts.filter(|text| text.contains(Reader::FOLDER));
            named.map(move |names| Reader {
                test: self.path_of(id.to_def_id()),
                names,
            })
        });
        readers.collect()
    }

    fn is_serde(self, of: DefId) -> bool {
        self.supertrait_def_ids(of).any(|of| {
            self.crate_name(of.krate).as_str().starts_with("serde")
                && SERDE.contains(&self.item_name(of).as_str())
        })
    }
}

/// The calls of a body.
struct Calls<'a, 'tcx> {
    tcx: TyCtxt<'tcx>,
    typeck: &'tcx TypeckResults<'tcx>,
    env: TypingEnv<'tcx>,
    passed: &'a mut BTreeSet<Passed>,
}

impl<'tcx> Calls<'_, 'tcx> {
    /// Takes in the types that a use of `of`, generic over `args`, gives to serde.
    fn take_in(&mut self, of: DefId, args: GenericArgs<'tcx>) {
        let asked = self.tcx.clauses_of(of).instantiate(self.tcx, args);
        for clause in asked.clauses {
            let Some(asked) = clause.skip_norm_wip().as_trait_clause() else {
                continue;
            };
            if !self.tcx.is_serde(asked.def_id()) {
                continue;
            }
            let asked = self
                .tcx
                .erase_and_anonymize_regions(asked.skip_binder().self_ty());
            let of: Ty<'tcx> = self
                .tcx
                .try_normalize_erasing_regions(self.env, ty::Unnormalized::new_wip(asked))
                .unwrap_or(asked);
            let types = self.tcx.named_in(of).into_iter();
            self.passed.extend(types.map(|of| Passed {
                path: self.tcx.path_of(of),
                by: None,
            }));
        }
    }
}

impl<'tcx> Visitor<'tcx> for Calls<'_, 'tcx> {
    fn visit_expr(&mut self, expr: &'tcx Expr<'tcx>) {
        match &expr.kind {
            // Its type has the arguments, which the path itself lacks where a loop or a wait stands for it.
            ExprKind::Path(_) => {
                if let ty::FnDef(of, args) = self.typeck.expr_ty(expr).kind() {
                    let args = self.tcx.instantiate_bound_regions_with_erased(*args);
                    self.take_in(*of, args);
                }
            }
            ExprKind::MethodCall(..) => {
                if let Some(of) = self.typeck.type_dependent_def_id(expr.hir_id) {
                    self.take_in(of, self.typeck.node_args(expr.hir_id));
                }
            }
            _ => {}
        }
        intravisit::walk_expr(self, expr);
    }
}

/// An associated item of an `impl`.
trait Implements {
    /// The trait's item that `id` stands for.
    fn trait_item_of(self, id: LocalDefId) -> Option<DefId>;
}

impl Implements for TyCtxt<'_> {
    fn trait_item_of(self, id: LocalDefId) -> Option<DefId> {
        self.opt_associated_item(id.to_def_id())?
            .trait_item_def_id()
    }
}
