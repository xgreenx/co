//! The loops over items, by whom they call for each.

use std::collections::BTreeSet;

use clippy_utils::higher::ForLoop;
use co_facts::How;
use rustc_hir::{
    ClosureKind,
    CoroutineDesugaring,
    CoroutineKind,
    CoroutineSource,
    Expr,
    ExprKind,
    PatKind,
    def::{
        DefKind,
        Res,
    },
    def_id::LocalDefId,
    intravisit::{
        self,
        Visitor,
    },
};
use rustc_middle::ty::{
    self,
    TyCtxt,
    TypeckResults,
};
use rustc_span::{
    Symbol,
    sym,
};

use crate::facts::{
    Body,
    Runs,
    Used,
};

/// The calls of an iterator that run a closure for each item.
const EACH: [&str; 6] = [
    "filter",
    "filter_map",
    "flat_map",
    "for_each",
    "map",
    "try_for_each",
];
/// The calls that give several items at once: whoever loops over those asks for many already.
const TOGETHER: [&str; 4] = ["array_chunks", "chunks", "chunks_exact", "windows"];

/// Code as its loops are told.
pub(crate) trait Repeats<'tcx> {
    /// What it goes over and what it runs for each item, where it is a loop whose items the code does not count.
    fn each_item(
        self,
        typeck: &TypeckResults<'tcx>,
        tcx: TyCtxt<'tcx>,
    ) -> Option<[&'tcx Expr<'tcx>; 2]>;

    /// Whether the code itself says how many items it gives, or gives many at once.
    fn gives_few(self, typeck: &TypeckResults<'tcx>, tcx: TyCtxt<'tcx>) -> bool;

    /// Whether what it calls runs what it is given beside the caller; then the receiver alone runs here.
    fn starts_beside(
        self,
        typeck: &TypeckResults<'tcx>,
        tcx: TyCtxt<'tcx>,
    ) -> Option<Option<&'tcx Expr<'tcx>>>;

    /// Whether it is a block that runs once somebody waits for it.
    fn waits(self) -> bool;
}

impl<'tcx> Repeats<'tcx> for &'tcx Expr<'tcx> {
    fn each_item(
        self,
        typeck: &TypeckResults<'tcx>,
        tcx: TyCtxt<'tcx>,
    ) -> Option<[&'tcx Expr<'tcx>; 2]> {
        let (over, runs) = match ForLoop::hir(self) {
            Some(each) if matches!(each.pat.kind, PatKind::Wild) => return None,
            Some(each) => (each.arg, each.body),
            None => {
                let ExprKind::MethodCall(name, over, [first, ..], _) = &self.kind else {
                    return None;
                };
                let of = typeck.type_dependent_def_id(self.hir_id)?;
                let is_iterator = tcx
                    .trait_of_assoc(of)
                    .is_some_and(|of| tcx.is_diagnostic_item(sym::Iterator, of));
                if !is_iterator || !EACH.contains(&name.ident.as_str()) {
                    return None;
                }
                match &first.kind {
                    ExprKind::Closure(closure) => {
                        (*over, tcx.hir_body(closure.body).value)
                    }
                    // A function by its name.
                    _ => (*over, first),
                }
            }
        };
        (!over.gives_few(typeck, tcx)).then_some([over, runs])
    }

    fn gives_few(self, typeck: &TypeckResults<'tcx>, tcx: TyCtxt<'tcx>) -> bool {
        let by_type = match typeck.expr_ty(self).peel_refs().kind() {
            ty::Array(..) => true,
            ty::Adt(of, _) => tcx.item_name(of.did()).as_str().starts_with("Range"),
            _ => false,
        };
        by_type
            || match &self.kind {
                ExprKind::AddrOf(_, _, inner) => inner.gives_few(typeck, tcx),
                ExprKind::Path(path) => matches!(
                    typeck.qpath_res(path, self.hir_id),
                    Res::Def(
                        DefKind::Const { .. }
                            | DefKind::AssocConst { .. }
                            | DefKind::Static { .. },
                        _
                    )
                ),
                ExprKind::MethodCall(name, over, ..) => {
                    TOGETHER.contains(&name.ident.as_str()) || over.gives_few(typeck, tcx)
                }
                _ => false,
            }
    }

    fn starts_beside(
        self,
        typeck: &TypeckResults<'tcx>,
        tcx: TyCtxt<'tcx>,
    ) -> Option<Option<&'tcx Expr<'tcx>>> {
        let spawns = |name: Symbol| name.as_str().starts_with("spawn");
        match &self.kind {
            ExprKind::MethodCall(name, on, ..) => {
                spawns(name.ident.name).then_some(Some(*on))
            }
            ExprKind::Call(called, _) => {
                let of = typeck.expr_ty(called).ty_adt_def().map(|of| of.did());
                let of = match typeck.expr_ty(called).kind() {
                    ty::FnDef(of, _) => Some(*of),
                    _ => of,
                };
                spawns(tcx.item_name(of?)).then_some(None)
            }
            _ => None,
        }
    }

    fn waits(self) -> bool {
        matches!(
            &self.kind,
            ExprKind::Closure(closure) if matches!(
                closure.kind,
                ClosureKind::Coroutine(CoroutineKind::Desugared(CoroutineDesugaring::Async, CoroutineSource::Block))
            )
        )
    }
}

/// A walk through the loops of a piece of code.
pub(crate) struct Loops<'l, 'tcx> {
    pub(crate) tcx: TyCtxt<'tcx>,
    pub(crate) typeck: &'tcx TypeckResults<'tcx>,
    /// What the piece belongs to.
    pub(crate) owner: LocalDefId,
    /// Whom each loop calls.
    pub(crate) found: &'l mut Vec<BTreeSet<Used>>,
}

impl<'tcx> Visitor<'tcx> for Loops<'_, 'tcx> {
    fn visit_expr(&mut self, expr: &'tcx Expr<'tcx>) {
        if let Some([_, runs]) = expr.each_item(self.typeck, self.tcx) {
            let mut calls = BTreeSet::new();
            let mut once = Body::of(self.tcx, self.owner, Runs::ForEach, &mut calls);
            once.visit_expr(runs);
            once.end();
            calls.retain(|call| call.how != How::Held);
            if !calls.is_empty() {
                self.found.push(calls);
            }
        }
        intravisit::walk_expr(self, expr);
    }
}
