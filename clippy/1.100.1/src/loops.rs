//! The loops over items, by whom they call for each.

use std::{
    cmp::Reverse,
    collections::{
        BTreeSet,
        HashSet,
    },
};

use clippy_utils::higher::ForLoop;
use co_facts::How;
use rustc_attr_ir::lang_items::LangItem;
use rustc_hir::{
    ClosureKind,
    CoroutineDesugaring,
    CoroutineKind,
    CoroutineSource,
    Expr,
    ExprKind,
    HirId,
    MatchSource,
    Pat,
    PatKind,
    QPath,
    Stmt,
    def::{
        DefKind,
        Res,
    },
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
    TyCtxt,
    TypeckResults,
};
use rustc_span::{
    Span,
    Symbol,
    sym,
};

use crate::facts::{
    Body,
    Reads as _,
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

    /// Whether it is a `return`, but of an error, which `?` writes too.
    fn leaves(self) -> bool;

    /// The function that it calls, with the span of its name.
    fn calls(self, typeck: &TypeckResults<'tcx>) -> Option<(DefId, Span)>;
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

    fn leaves(self) -> bool {
        let ExprKind::Ret(value) = &self.kind else {
            return false;
        };
        let is_error = value.is_some_and(|value| {
            matches!(
                &value.kind,
                ExprKind::Call(made, _) if matches!(
                    &made.kind,
                    ExprKind::Path(QPath::Resolved(_, path))
                        if path.segments.last().is_some_and(|last| last.ident.name == sym::Err)
                )
            )
        });
        self.span.desugaring_kind().is_none() && !is_error
    }

    fn calls(self, typeck: &TypeckResults<'tcx>) -> Option<(DefId, Span)> {
        match &self.kind {
            ExprKind::MethodCall(name, ..) => {
                Some((typeck.type_dependent_def_id(self.hir_id)?, name.ident.span))
            }
            ExprKind::Call(called, _) => match typeck.expr_ty(called).kind() {
                ty::FnDef(of, _) => Some((*of, called.span)),
                _ => None,
            },
            _ => None,
        }
    }
}

/// What stands above a piece of code.
trait Explains {
    /// Whether the line above `span` is a comment.
    fn is_explained(self, span: Span) -> bool;
}

impl Explains for TyCtxt<'_> {
    fn is_explained(self, span: Span) -> bool {
        let at = self
            .sess
            .source_map()
            .lookup_char_pos(span.source_callsite().lo());
        // Lines count from 1 there and from 0 here.
        let above = at
            .line
            .checked_sub(2)
            .and_then(|above| at.file.get_line(above));
        above.is_some_and(|above| above.trim_start().starts_with("//"))
    }
}

/// A call in a loop.
struct Call {
    name: Symbol,
    line: u32,
    /// Whether it gives what somebody has to wait for.
    is_future: bool,
    /// The variables that it is given.
    given: HashSet<HirId>,
}

/// What one run of a loop does with the calls in it.
struct Round<'tcx> {
    tcx: TyCtxt<'tcx>,
    typeck: &'tcx TypeckResults<'tcx>,
    calls: Vec<Call>,
    /// The loops inside it.
    inner: HashSet<HirId>,
    /// The variables that it makes, and those that it sets.
    made: HashSet<HirId>,
    set: HashSet<HirId>,
    /// The last line at which it may end the loop.
    ends: Option<u32>,
    /// Whether it waits for anything.
    waits: bool,
    /// The first and last line of each statement, and whether a comment stands above it.
    statements: Vec<(u32, u32, bool)>,
}

impl<'tcx> Round<'tcx> {
    /// That of the code `runs`.
    fn of(
        tcx: TyCtxt<'tcx>,
        typeck: &'tcx TypeckResults<'tcx>,
        runs: &'tcx Expr<'tcx>,
    ) -> Round<'tcx> {
        let mut round = Round {
            tcx,
            typeck,
            calls: Vec::new(),
            inner: HashSet::new(),
            made: HashSet::new(),
            set: HashSet::new(),
            ends: None,
            waits: false,
            statements: Vec::new(),
        };
        round.visit_expr(runs);
        round
    }

    /// Whether the loop may be asked about the call `used`: it waits for it, neither ends by its answer nor hands the
    /// answer to the next one, and no comment says why.
    fn asks_about(&self, used: &Used) -> bool {
        let line = used.line();
        let around = self
            .statements
            .iter()
            .filter(|(first, last, _)| (*first..=*last).contains(&line));
        let is_explained = around
            .max_by_key(|(first, last, _)| (*first, Reverse(*last)))
            .is_some_and(|(.., explained)| *explained);
        let is_carried = |call: &Call| {
            call.given
                .iter()
                .any(|of| self.set.contains(of) && !self.made.contains(of))
        };
        let mut same = self
            .calls
            .iter()
            .filter(|call| used.is_of(call.name.as_str(), call.line));
        !is_explained
            && self.ends.is_none_or(|end| end < line)
            && !same.any(|call| call.is_future && !self.waits || is_carried(call))
    }
}

impl<'tcx> Visitor<'tcx> for Round<'tcx> {
    fn visit_stmt(&mut self, stmt: &'tcx Stmt<'tcx>) {
        let (_, first, last) = self.tcx.lines(stmt.span);
        self.statements
            .push((first, last, self.tcx.is_explained(stmt.span)));
        intravisit::walk_stmt(self, stmt);
    }

    fn visit_pat(&mut self, pat: &'tcx Pat<'tcx>) {
        if let PatKind::Binding(_, id, ..) = pat.kind {
            self.made.insert(id);
        }
        intravisit::walk_pat(self, pat);
    }

    fn visit_expr(&mut self, expr: &'tcx Expr<'tcx>) {
        // What it gives may ask, on a line below its first.
        let line = self.tcx.lines(expr.span).2;
        match &expr.kind {
            ExprKind::Loop(..) => {
                self.inner.insert(expr.hir_id);
            }
            ExprKind::Break(to, _)
                if to.target_id.is_ok_and(|to| !self.inner.contains(&to)) =>
            {
                self.ends = self.ends.max(Some(line));
            }
            ExprKind::Match(_, _, MatchSource::AwaitDesugar) => self.waits = true,
            ExprKind::Assign(to, ..) => {
                self.set.extend(self.typeck.variable(to));
            }
            _ => {}
        }
        if expr.leaves() {
            self.ends = self.ends.max(Some(line));
        }
        if let Some((of, name)) = expr.calls(self.typeck) {
            let mut given = Variables {
                typeck: self.typeck,
                found: HashSet::new(),
            };
            intravisit::walk_expr(&mut given, expr);
            let is_pin = |of: DefId| self.tcx.is_lang_item(of, LangItem::Pin);
            let gives = self.typeck.expr_ty(expr).ty_adt_def();
            self.calls.push(Call {
                name: self.tcx.item_name(of),
                line: self.tcx.lines(name).1,
                is_future: self.tcx.asyncness(of).is_async()
                    || gives.is_some_and(|of| is_pin(of.did())),
                given: given.found,
            });
        }
        intravisit::walk_expr(self, expr);
    }
}

/// What a piece of code says of variables.
trait Names {
    /// The variable that `expr` is.
    fn variable(&self, expr: &Expr<'_>) -> Option<HirId>;
}

impl Names for TypeckResults<'_> {
    fn variable(&self, expr: &Expr<'_>) -> Option<HirId> {
        let ExprKind::Path(path) = &expr.kind else {
            return None;
        };
        match self.qpath_res(path, expr.hir_id) {
            Res::Local(of) => Some(of),
            _ => None,
        }
    }
}

/// A walk that gathers the variables of a piece of code.
struct Variables<'tcx> {
    typeck: &'tcx TypeckResults<'tcx>,
    found: HashSet<HirId>,
}

impl<'tcx> Visitor<'tcx> for Variables<'tcx> {
    fn visit_expr(&mut self, expr: &'tcx Expr<'tcx>) {
        self.found.extend(self.typeck.variable(expr));
        intravisit::walk_expr(self, expr);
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
        if let Some([_, runs]) = expr.each_item(self.typeck, self.tcx)
            && !self.tcx.is_explained(expr.span)
        {
            let mut calls = BTreeSet::new();
            let mut once = Body::of(self.tcx, self.owner, Runs::ForEach, &mut calls);
            once.visit_expr(runs);
            once.end();
            let round = Round::of(self.tcx, self.typeck, runs);
            calls.retain(|call| call.how != How::Held && round.asks_about(call));
            if !calls.is_empty() {
                self.found.push(calls);
            }
        }
        intravisit::walk_expr(self, expr);
    }
}
