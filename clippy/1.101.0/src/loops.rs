//! The loops over items, by whom they call for each.

use std::collections::{
    BTreeMap,
    BTreeSet,
    HashSet,
};

use clippy_utils::{
    higher::ForLoop,
    ty::implements_trait_with_env,
};
use rustc_hir::{
    ClosureKind,
    CoroutineDesugaring,
    CoroutineKind,
    CoroutineSource,
    Expr,
    ExprKind,
    HirId,
    MatchSource,
    Param,
    Pat,
    PatKind,
    QPath,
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
    BytePos,
    Span,
    Symbol,
    sym,
};

use crate::facts::{
    Body,
    InTurn,
    Reads as _,
    Runs,
    Turn,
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

/// A loop over items.
pub(crate) struct Each<'tcx> {
    /// What it goes over.
    pub(crate) over: &'tcx Expr<'tcx>,
    /// What it runs for each item.
    runs: &'tcx Expr<'tcx>,
    /// By what this code names the item.
    item: Item<'tcx>,
}

/// What stands for the item in the code of a loop.
enum Item<'tcx> {
    /// The pattern of a `for`.
    Pattern(&'tcx Pat<'tcx>),
    /// The parameters of a closure; none where a function runs by its name.
    Given(&'tcx [Param<'tcx>]),
}

/// Code as its loops are told.
pub(crate) trait Repeats<'tcx> {
    /// It, where it is a loop whose items the code does not count.
    fn each_item(
        self,
        typeck: &TypeckResults<'tcx>,
        tcx: TyCtxt<'tcx>,
    ) -> Option<Each<'tcx>>;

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

    /// The code that runs where what it asks about is an error.
    fn on_errors(self) -> Vec<&'tcx Expr<'tcx>>;

    /// The function that it calls, with the span of its name.
    fn calls(self, typeck: &TypeckResults<'tcx>) -> Option<(DefId, Span)>;
}

impl<'tcx> Repeats<'tcx> for &'tcx Expr<'tcx> {
    fn each_item(
        self,
        typeck: &TypeckResults<'tcx>,
        tcx: TyCtxt<'tcx>,
    ) -> Option<Each<'tcx>> {
        let each = match ForLoop::hir(self) {
            Some(each) if matches!(each.pat.kind, PatKind::Wild) => return None,
            Some(each) => Each {
                over: each.arg,
                runs: each.body,
                item: Item::Pattern(each.pat),
            },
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
                let (runs, given): (_, &[_]) = match &first.kind {
                    ExprKind::Closure(closure) => {
                        let body = tcx.hir_body(closure.body);
                        (body.value, body.params)
                    }
                    // A function by its name.
                    _ => (first, &[]),
                };
                Each {
                    over,
                    runs,
                    item: Item::Given(given),
                }
            }
        };
        (!each.over.gives_few(typeck, tcx)).then_some(each)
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
        let is_error = value.is_some_and(|value| match &value.kind {
            ExprKind::Call(made, _) => {
                matches!(&made.kind, ExprKind::Path(path) if path.is_err())
            }
            _ => false,
        });
        self.span.desugaring_kind().is_none() && !is_error
    }

    fn on_errors(self) -> Vec<&'tcx Expr<'tcx>> {
        let is_error = |pat: &Pat<'_>| match &pat.kind {
            PatKind::TupleStruct(path, ..) => path.is_err(),
            _ => false,
        };
        match &self.kind {
            ExprKind::Match(_, arms, MatchSource::Normal) => arms
                .iter()
                .filter(|arm| is_error(arm.pat))
                .map(|arm| arm.body)
                .collect(),
            ExprKind::If(on, then, _) => match &on.kind {
                ExprKind::Let(on) if is_error(on.pat) => vec![*then],
                _ => Vec::new(),
            },
            _ => Vec::new(),
        }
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

/// A call in a loop.
struct Call {
    name: Symbol,
    /// Where its name stands.
    at: Span,
    line: u32,
    /// Where it ends, with all that it is given.
    ends: BytePos,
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
    /// Where it deals with an error, up to its sleep before it tries again.
    tries_again: Vec<Span>,
    /// Whether it waits for anything.
    waits: bool,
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
            tries_again: Vec::new(),
            waits: false,
        };
        round.visit_expr(runs);
        round
    }

    /// Takes in the names that the code of the loop has for `item`.
    fn take(&mut self, item: &Item<'tcx>) {
        match item {
            Item::Pattern(pat) => self.visit_pat(pat),
            Item::Given(given) => given.iter().for_each(|one| self.visit_pat(one.pat)),
        }
    }

    /// The calls at the place of `used`.
    fn same(&self, used: &Used) -> impl Iterator<Item = &Call> {
        self.calls
            .iter()
            .filter(|call| used.is_of(call.name.as_str(), call.line))
    }

    /// What the loop does with the call `used`.
    fn place(&self, used: &Used) -> InTurn {
        let given: BTreeSet<u32> = self
            .same(used)
            .flat_map(|call| call.given.intersection(&self.made))
            .map(|of| of.local_id.as_u32())
            .collect();
        InTurn {
            ends: self.same(used).map(|call| call.ends.0).max(),
            given: given.into_iter().collect(),
            carried: self.same(used).any(|call| {
                let mut set = call.given.intersection(&self.set);
                set.any(|of| !self.made.contains(of))
            }),
        }
    }

    /// Whether the loop may be asked about the call `used`: it waits for it, does not end by its answer, and makes it in no
    /// pause between two tries.
    fn asks_about(&self, used: &Used) -> bool {
        let line = used.line();
        // What the error is of may stand on the first line of the pause.
        let is_in = |pause: &Span| {
            let (_, first, last) = self.tcx.lines(*pause);
            (first..=last).contains(&line)
                && self.same(used).all(|call| pause.contains(call.at))
        };
        self.ends.is_none_or(|end| end < line)
            && !self.tries_again.iter().any(is_in)
            && !self.same(used).any(|call| call.is_future && !self.waits)
    }
}

impl<'tcx> Visitor<'tcx> for Round<'tcx> {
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
            let gives = self.typeck.expr_ty(expr);
            let here = ty::TypingEnv::non_body_analysis(self.tcx, self.typeck.hir_owner);
            let future = self.tcx.lang_items().future_trait();
            let called = self.tcx.item_name(of);
            self.waits |= called.as_str() == "block_on";
            self.calls.push(Call {
                name: called,
                at: name.source_callsite(),
                line: self.tcx.lines(name).1,
                ends: expr.span.source_callsite().hi(),
                is_future: future.is_some_and(|future| {
                    implements_trait_with_env(self.tcx, here, gives, future, None, &[])
                }),
                given: given.found,
            });
        }
        let before = self.calls.len();
        intravisit::walk_expr(self, expr);
        for runs in expr.on_errors() {
            let runs = runs.span.source_callsite();
            let inside = self.calls.iter().skip(before);
            let sleeps = inside
                .filter(|call| call.name.as_str() == "sleep" && runs.contains(call.at));
            let last = sleeps.map(|call| call.at.hi()).max();
            self.tries_again.extend(last.map(|last| runs.with_hi(last)));
        }
    }
}

/// A path as the code writes it.
trait Written {
    /// Whether it is `Err`.
    fn is_err(&self) -> bool;
}

impl Written for QPath<'_> {
    fn is_err(&self) -> bool {
        matches!(
            self,
            QPath::Resolved(_, path)
                if path.segments.last().is_some_and(|last| last.ident.name == sym::Err)
        )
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
    pub(crate) found: &'l mut Vec<Turn>,
}

impl<'tcx> Visitor<'tcx> for Loops<'_, 'tcx> {
    fn visit_expr(&mut self, expr: &'tcx Expr<'tcx>) {
        if let Some(each) = expr.each_item(self.typeck, self.tcx) {
            let mut calls = BTreeSet::new();
            let mut once = Body::of(self.tcx, self.owner, Runs::ForEach, &mut calls);
            once.visit_expr(each.runs);
            once.end();
            let mut round = Round::of(self.tcx, self.typeck, each.runs);
            round.take(&each.item);
            let calls = calls
                .into_iter()
                .filter(|call| call.is_called() && round.asks_about(call));
            let calls: BTreeMap<_, _> = calls
                .map(|call| {
                    let place = round.place(&call);
                    (call, place)
                })
                .collect();
            if !calls.is_empty() {
                self.found.push(Turn(calls));
            }
        }
        intravisit::walk_expr(self, expr);
    }
}
