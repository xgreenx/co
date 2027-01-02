//! Reads the code of a crate's functions and closures, and its types.

use std::{
    collections::{
        BTreeSet,
        HashMap,
        HashSet,
    },
    mem,
};

use co_facts::flow::{
    Block,
    Body,
    CUT,
    Call,
    Crash,
    Draft,
    End,
    Inside,
    Kind,
    Local,
    Makes,
    Misfit,
    Name,
    Place,
    Step,
    Test,
    Type,
    TypeOf,
    Value,
    Variant,
    Write,
};
use rustc_abi::FieldIdx;
use rustc_attr_ir::lang_items::LangItem;
use rustc_hir::{
    Mutability,
    def::{
        CtorOf,
        DefKind,
    },
    def_id::{
        DefId,
        LocalDefId,
    },
};
use rustc_middle::{
    mir::{
        self,
        AggregateKind,
        AssertKind,
        BinOp,
        CastKind,
        Const,
        ConstOperand,
        CopyNonOverlapping,
        InlineAsmOperand,
        NonDivergingIntrinsic,
        Operand,
        ProjectionElem,
        Rvalue,
        StatementKind,
        TerminatorKind,
        UnOp,
        VarDebugInfoContents,
        visit::Visitor,
    },
    ty::{
        self,
        AdtDef,
        CallerBoundsIterator as _,
        Instance,
        InstanceKind,
        Interner as _,
        TyCtxt,
        TypingEnv,
        Unnormalized,
        VariantDef,
        print::{
            with_no_trimmed_paths,
            with_no_visible_paths,
            with_resolve_crate_name,
        },
    },
};
use rustc_span::{
    Span,
    Spanned,
    hygiene::{
        ExpnKind,
        MacroKind,
    },
    sym,
};

/// How many letters of a constant are kept.
const SHOWN: usize = 300;

/// The crates of the language.
const LANGUAGE: [&str; 3] = ["alloc", "core", "std"];

/// The traits by which the language calculates, and what may not fit there.
const CALCULATES: [(LangItem, Misfit); 15] = [
    (LangItem::Add, Misfit::Overflow),
    (LangItem::AddAssign, Misfit::Overflow),
    (LangItem::Sub, Misfit::Overflow),
    (LangItem::SubAssign, Misfit::Overflow),
    (LangItem::Mul, Misfit::Overflow),
    (LangItem::MulAssign, Misfit::Overflow),
    (LangItem::Neg, Misfit::Overflow),
    (LangItem::Shl, Misfit::Overflow),
    (LangItem::ShlAssign, Misfit::Overflow),
    (LangItem::Shr, Misfit::Overflow),
    (LangItem::ShrAssign, Misfit::Overflow),
    (LangItem::Div, Misfit::Division),
    (LangItem::DivAssign, Misfit::Division),
    (LangItem::Rem, Misfit::Division),
    (LangItem::RemAssign, Misfit::Division),
];

trait MayHold {
    /// Whether a value of this type may hold a borrow.
    fn may_hold(self) -> bool;

    /// Whether its name tells that it holds a borrow or a pointer by which something may be changed.
    fn lends(self) -> bool;
}

impl MayHold for ty::Ty<'_> {
    fn may_hold(self) -> bool {
        self.walk().any(|one| {
            one.as_region().is_some()
                || one.as_type().is_some_and(|of| {
                    matches!(
                        of.kind(),
                        ty::Param(_)
                            | ty::Alias(..)
                            | ty::Dynamic(..)
                            | ty::Closure(..)
                            | ty::Coroutine(..)
                            | ty::RawPtr(..)
                    )
                })
        })
    }

    fn lends(self) -> bool {
        let mut parts = self.walk();
        while let Some(one) = parts.next() {
            match one.as_type().map(|of| of.kind()) {
                Some(ty::Ref(_, _, Mutability::Mut) | ty::RawPtr(..)) => return true,
                // What lies behind another borrow is not changed, and what a function is given it does not hold.
                Some(ty::Ref(..) | ty::FnPtr(..) | ty::FnDef(..) | ty::Dynamic(..)) => {
                    parts.skip_current_subtree();
                }
                _ => {}
            }
        }
        false
    }
}

trait BoundsOf<'tcx> {
    /// The traits that a type has of which the code knows no more than that; none of any other type.
    fn bounds_of(
        self,
        tcx: TyCtxt<'tcx>,
    ) -> impl Iterator<Item = ty::PolyTraitClause<'tcx>>;
}

impl<'tcx> BoundsOf<'tcx> for ty::Ty<'tcx> {
    fn bounds_of(
        self,
        tcx: TyCtxt<'tcx>,
    ) -> impl Iterator<Item = ty::PolyTraitClause<'tcx>> {
        let id = match self.kind() {
            ty::Alias(_, of) => Some(of.kind.of_alias()),
            _ => None,
        };
        let bounds = id.map(|id| tcx.item_self_bounds(id).skip_binder());
        let bounds = bounds.into_iter().flat_map(|bounds| bounds.iter());
        bounds.filter_map(|one| one.as_trait_clause())
    }
}

trait RunsLate {
    /// Whether whoever has a value of this trait can run what somebody else put into it: a function, an iterator or a future.
    fn runs_late(self, of: DefId) -> bool;
}

impl RunsLate for TyCtxt<'_> {
    fn runs_late(self, of: DefId) -> bool {
        let any = |of: DefId| {
            self.item_name(of).as_str() == "Any" && self.crate_name(of.krate) == sym::core
        };
        self.supertrait_def_ids(of).any(|of| {
            self.is_callable_trait(of)
                || self.is_diagnostic_item(sym::Iterator, of)
                || self.lang_items().future_trait() == Some(of)
                || any(of)
        })
    }
}

trait OfAlias {
    /// The definition of the type that the alias stands for.
    fn of_alias(self) -> DefId;
}

/// What a call runs.
struct Called {
    /// The function that it names.
    to: Name,
    /// The one that runs.
    real: Name,
    /// Whether only the running program knows that one.
    dynamic: bool,
    /// The types that the one that runs is called for.
    made_for: Vec<TypeOf<Name>>,
}

impl Called {
    /// One of which no more is known than what it names.
    fn untold(to: Name) -> Self {
        Self {
            to,
            real: to,
            dynamic: true,
            made_for: Vec::new(),
        }
    }
}

impl OfAlias for ty::AliasTyKind<'_> {
    fn of_alias(self) -> DefId {
        match self {
            ty::AliasTyKind::Projection { def_id } => def_id.into(),
            ty::AliasTyKind::Inherent { def_id } => def_id.into(),
            ty::AliasTyKind::Opaque { def_id } => def_id.into(),
            ty::AliasTyKind::Free { def_id } => def_id.into(),
        }
    }
}

trait CanRun<'tcx> {
    /// Whether something lies in a value of this type that runs a function which the type does not name.
    fn hides(self, tcx: TyCtxt<'tcx>, within: DefId) -> bool;

    /// Whether whoever has a value of this type can run it, in the code of `within`.
    fn can_run(self, tcx: TyCtxt<'tcx>, within: DefId) -> bool;
}

impl<'tcx> CanRun<'tcx> for ty::Ty<'tcx> {
    fn hides(self, tcx: TyCtxt<'tcx>, within: DefId) -> bool {
        let bounds = tcx.param_env(within).caller_bounds();
        let late = |bound: ty::Clause<'tcx>| {
            let of = bound.as_trait_clause().map(|of| of.skip_binder());
            of.filter(|of| tcx.runs_late(of.def_id()))
                .map(|of| of.self_ty())
        };
        let late: HashSet<_> = bounds.all_clauses(tcx).iter().filter_map(late).collect();
        // The compiler knows what a function of ours answers as `impl`.
        let env = TypingEnv::post_analysis(tcx, within);
        let told = tcx.try_normalize_erasing_regions(
            env,
            Unnormalized::new(tcx.erase_and_anonymize_regions(self)),
        );
        let (mut seen, mut todo) = (HashSet::new(), vec![told.unwrap_or(self)]);
        while let Some(one) = todo.pop() {
            if !seen.insert(one) {
                continue;
            }
            let hides = match one.kind() {
                ty::FnPtr(..) => true,
                ty::Dynamic(of, ..) => {
                    of.principal_def_id().is_some_and(|of| tcx.runs_late(of))
                }
                ty::Param(_) => late.contains(&one),
                ty::Alias(_, of) => {
                    let bounds = tcx.item_self_bounds(of.kind.of_alias()).skip_binder();
                    let mut bounds =
                        bounds.iter().filter_map(|one| one.as_trait_clause());
                    late.contains(&one) || bounds.any(|of| tcx.runs_late(of.def_id()))
                }
                ty::Adt(_, of) => {
                    todo.extend(of.types());
                    false
                }
                ty::Tuple(parts) => {
                    todo.extend(parts.iter());
                    false
                }
                ty::Array(one, _)
                | ty::Slice(one)
                | ty::Ref(_, one, _)
                | ty::RawPtr(one, _) => {
                    todo.push(*one);
                    false
                }
                // What a closure took from around it is seen where it is made.
                _ => false,
            };
            if hides {
                return true;
            }
        }
        false
    }

    fn can_run(self, tcx: TyCtxt<'tcx>, within: DefId) -> bool {
        let runs = |bound: ty::Clause<'tcx>| {
            let of = bound.as_trait_clause().map(|of| of.skip_binder());
            of.is_some_and(|of| {
                tcx.is_callable_trait(of.def_id()) && of.self_ty() == self
            })
        };
        let is_bound = || {
            let bounds = tcx.param_env(within).caller_bounds();
            bounds.all_clauses(tcx).iter().any(runs)
        };
        match self.kind() {
            ty::Closure(..)
            | ty::CoroutineClosure(..)
            | ty::FnDef(..)
            | ty::FnPtr(..) => true,
            ty::Dynamic(of, ..) => of
                .principal_def_id()
                .is_some_and(|of| tcx.is_callable_trait(of)),
            ty::Param(_) => is_bound(),
            ty::Alias(..) => {
                let mut bounds = self.bounds_of(tcx);
                is_bound() || bounds.any(|of| tcx.is_callable_trait(of.def_id()))
            }
            ty::Ref(_, of, _) => of.can_run(tcx, within),
            ty::Adt(adt, of)
                if adt.is_box()
                    || [sym::Rc, sym::Arc]
                        .iter()
                        .any(|name| tcx.is_diagnostic_item(*name, adt.did())) =>
            {
                of.type_at(0).can_run(tcx, within)
            }
            _ => false,
        }
    }
}

trait Tells<'tcx> {
    /// Whether a value of this type tells how something ended, or is a future, which may.
    fn tells(self, of: ty::Ty<'tcx>) -> bool;
    /// Whether it is a future, also behind a borrow, a box or a pin.
    fn is_future(self, of: ty::Ty<'tcx>) -> bool;
    /// Whether it is a constant or a static with a name, or a `const` block.
    fn is_constant(self, id: LocalDefId) -> bool;
}

impl<'tcx> Tells<'tcx> for TyCtxt<'tcx> {
    fn tells(self, of: ty::Ty<'tcx>) -> bool {
        match of.kind() {
            ty::Bool => true,
            ty::Adt(adt, _) => {
                [sym::Result, sym::Option]
                    .iter()
                    .any(|name| self.is_diagnostic_item(*name, adt.did()))
                    || self.is_future(of)
            }
            _ => self.is_future(of),
        }
    }

    fn is_future(self, of: ty::Ty<'tcx>) -> bool {
        let Some(future) = self.lang_items().future_trait() else {
            return false;
        };
        match of.kind() {
            ty::Coroutine(..) => true,
            ty::Dynamic(of, ..) => of.principal_def_id() == Some(future),
            ty::Alias(..) => of.bounds_of(self).any(|of| of.def_id() == future),
            ty::Adt(adt, inside)
                if adt.is_box() || self.lang_items().pin_type() == Some(adt.did()) =>
            {
                self.is_future(inside.type_at(0))
            }
            ty::Ref(_, of, _) => self.is_future(*of),
            ty::Adt(..) => self.non_blanket_impls_for_ty(future, of).next().is_some(),
            _ => false,
        }
    }

    fn is_constant(self, id: LocalDefId) -> bool {
        match self.def_kind(id) {
            DefKind::Const { .. }
            | DefKind::AssocConst { .. }
            | DefKind::Static { .. } => true,
            // The length of a list is one too, and no value of the code.
            DefKind::AnonConst => self.is_typeck_child(id.to_def_id()),
            _ => false,
        }
    }
}

trait HasRoom<'tcx> {
    /// Whether each number of this type is the same number in the type `to`; of anything but numbers, whether it stays what
    /// it is.
    fn has_room_in(self, to: ty::Ty<'tcx>, tcx: TyCtxt<'tcx>) -> bool;
}

impl<'tcx> HasRoom<'tcx> for ty::Ty<'tcx> {
    fn has_room_in(self, to: ty::Ty<'tcx>, tcx: TyCtxt<'tcx>) -> bool {
        if self.is_floating_point() || to.is_floating_point() {
            return self == to;
        }
        // A letter is a number without a sign.
        let is_number = |of: Self| of.is_integral() || of.is_char();
        if !is_number(self) || !is_number(to) {
            return true;
        }
        let (own, other) = (self.primitive_size(tcx), to.primitive_size(tcx));
        match (self.is_signed(), to.is_signed()) {
            (true, false) => false,
            (false, true) => own < other,
            (true, true) | (false, false) => own <= other,
        }
    }
}

/// Where the language looks for itself whether something fits, in one body.
struct Looks<'tcx> {
    tcx: TyCtxt<'tcx>,
    env: TypingEnv<'tcx>,
    /// The locals that hold what it finds: nobody in the code asked for that.
    own: HashSet<mir::Local>,
    /// The locals that hold what the code calculates of fixed numbers alone.
    fixed: HashSet<mir::Local>,
    /// The locals that hold one fixed value, as an index that is written out.
    worth: HashMap<mir::Local, ConstOperand<'tcx>>,
}

impl<'tcx> Looks<'tcx> {
    fn of(body: &mir::Body<'tcx>, tcx: TyCtxt<'tcx>) -> Self {
        let mut looks = Self {
            tcx,
            env: TypingEnv::post_analysis(tcx, body.source.def_id()),
            own: HashSet::new(),
            fixed: HashSet::new(),
            worth: HashMap::new(),
        };
        let named = body
            .var_debug_info
            .iter()
            .filter_map(|one| match one.value {
                VarDebugInfoContents::Place(place) => Some(place.local),
                VarDebugInfoContents::Const(_) => None,
            });
        let named: HashSet<_> = named.collect();
        let blocks = || body.basic_blocks.iter();
        let writes = || {
            let all = blocks().flat_map(|block| &block.statements);
            all.filter_map(|one| match &one.kind {
                StatementKind::Assign(both) => Some(&**both),
                _ => None,
            })
        };
        let answers = blocks().filter_map(|block| match &block.terminator().kind {
            TerminatorKind::Call { destination, .. } => Some(destination.local),
            _ => None,
        });
        // One that is given something twice may hold either.
        let mut given: HashMap<mir::Local, usize> = HashMap::new();
        for local in writes().map(|(to, _)| to.local).chain(answers) {
            *given.entry(local).or_default() += 1;
        }
        let once = writes().filter_map(|(to, made)| Some((to.as_local()?, made)));
        let once =
            once.filter(|(to, _)| !named.contains(to) && given.get(to) == Some(&1));
        for (to, made) in once {
            let is_fixed = match made {
                Rvalue::Use(one, ..) => looks.is_fixed(one),
                Rvalue::BinaryOp(_, two) => {
                    looks.is_fixed(&two.0) && looks.is_fixed(&two.1)
                }
                _ => false,
            };
            looks.fixed.extend(is_fixed.then_some(to));
            if let Rvalue::Use(Operand::Constant(one), ..) = made {
                looks.worth.insert(to, **one);
            }
        }
        let asked = blocks().filter_map(|block| match &block.terminator().kind {
            TerminatorKind::Assert { cond, .. } => Some(cond.place()?.local),
            _ => None,
        });
        looks.own.extend(asked);
        // Whether a division is too large is put together of two such answers.
        for (to, made) in writes() {
            if let Rvalue::BinaryOp(BinOp::BitAnd, two) = made
                && looks.own.contains(&to.local)
            {
                let both = [&two.0, &two.1].into_iter();
                let both = both.filter_map(|one| one.place());
                looks.own.extend(both.map(|place| place.local));
            }
        }
        looks
    }

    /// The bits of a number that the code fixes.
    fn worth(&self, one: &Operand<'tcx>) -> Option<u128> {
        match one {
            Operand::Constant(of) => self.bits(of),
            Operand::Copy(place) | Operand::Move(place) => {
                self.bits(self.worth.get(&place.as_local()?)?)
            }
            Operand::RuntimeChecks(_) => None,
        }
    }

    /// The bits of a constant number; none for one that is known only where its function is used, as a const parameter.
    fn bits(&self, of: &ConstOperand<'tcx>) -> Option<u128> {
        let of = of.const_;
        let bits = || of.try_eval_bits(self.tcx, self.env);
        of.ty().is_integral().then(bits)?
    }

    /// Whether a value is fixed by the code, as far as it stands there or is calculated of such.
    fn is_fixed(&self, one: &Operand<'tcx>) -> bool {
        match one {
            Operand::Constant(of) => self.bits(of).is_some(),
            Operand::Copy(place) | Operand::Move(place) => {
                self.fixed.contains(&place.local)
                    && place
                        .projection
                        .iter()
                        .all(|step| matches!(step, ProjectionElem::Field(..)))
            }
            Operand::RuntimeChecks(_) => false,
        }
    }
}

/// A crate on its way into facts.
pub(crate) struct Reader<'tcx> {
    pub(crate) tcx: TyCtxt<'tcx>,
    pub(crate) draft: Draft,
    /// What stands behind the crate's own paths.
    apart: Option<String>,
    /// The enums of others that the code branches by.
    pub(crate) foreign: HashSet<DefId>,
    /// The compiler takes long to print a path, and a crate names one again and again.
    paths: HashMap<DefId, Name>,
    /// The paths of fields, each by its struct or variant and its number.
    fields: HashMap<(DefId, FieldIdx), Name>,
    /// Whether constants and statics are made without a function that is not the language's.
    plain: HashMap<DefId, bool>,
    /// The constants that the compiler drew out of functions and that have a body here.
    drawn: HashSet<(DefId, mir::Promoted)>,
    /// Whether a value of a type may hold something that runs.
    running: HashMap<ty::Ty<'tcx>, bool>,
    /// What runs where a value of a type ends.
    drops: HashMap<ty::Ty<'tcx>, Vec<Name>>,
}

impl<'tcx> Reader<'tcx> {
    /// A crate that no other can name says what it is.
    pub(crate) fn new(tcx: TyCtxt<'tcx>, draft: Draft, apart: Option<String>) -> Self {
        Self {
            tcx,
            draft,
            apart,
            foreign: HashSet::new(),
            paths: HashMap::new(),
            fields: HashMap::new(),
            plain: HashMap::new(),
            drawn: HashSet::new(),
            running: HashMap::new(),
            drops: HashMap::new(),
        }
    }

    fn path(&mut self, id: DefId) -> Name {
        if let Some(name) = self.paths.get(&id) {
            return *name;
        }
        let path = self.path_of(id);
        let name = self.draft.name(path);
        self.paths.insert(id, name);
        name
    }

    /// The path of a field of this struct or variant.
    fn field(&mut self, of: &VariantDef, at: FieldIdx) -> Name {
        if let Some(name) = self.fields.get(&(of.def_id, at)) {
            return *name;
        }
        let path = format!("{}::{}", self.path_of(of.def_id), of.fields[at].name);
        let name = self.draft.name(path);
        self.fields.insert((of.def_id, at), name);
        name
    }

    /// The path of a variant, and of the function that makes one, is that of its enum and its name.
    fn path_of(&self, id: DefId) -> String {
        match self.tcx.def_kind(id) {
            DefKind::Ctor(CtorOf::Variant, _) => return self.path_of(self.tcx.parent(id)),
            DefKind::Variant => {
                let of = self.path_of(self.tcx.parent(id));
                return format!("{of}::{}", self.tcx.item_name(id));
            }
            _ => {}
        }
        let path = with_resolve_crate_name!(with_no_visible_paths!(
            with_no_trimmed_paths!(self.tcx.def_path_str(id))
        ));
        match &self.apart {
            Some(apart) if id.is_local() => format!("{path}@{apart}"),
            _ => path,
        }
    }

    /// The file of a span, its first and its last line. What a macro makes stands where the macro is called, and what the
    /// compiler writes of its own stands in no file.
    pub(crate) fn lines(&self, span: Span) -> (String, u32, u32) {
        let span = span.source_callsite();
        // Its place would be that of the first file which the compiler read, and that is `clippy.toml`.
        if span.is_dummy() {
            return (String::new(), 0, 0);
        }
        let map = self.tcx.sess.source_map();
        let (first, last) = (
            map.lookup_char_pos(span.lo()),
            map.lookup_char_pos(span.hi()),
        );
        let line = |line: usize| u32::try_from(line).unwrap_or(u32::MAX);
        (
            first.file.name.prefer_local_unconditionally().to_string(),
            line(first.line),
            line(last.line),
        )
    }

    fn line(&self, span: Span) -> u32 {
        let map = self.tcx.sess.source_map();
        let at = map.lookup_line(span.source_callsite().lo());
        at.map_or(0, |at| u32::try_from(at.line + 1).unwrap_or(u32::MAX))
    }

    /// Takes in the code of each function and closure, and in place of each that is `written` already that one.
    pub(crate) fn bodies(
        &mut self,
        mut written: HashMap<LocalDefId, (Body<Name>, Inside<Name>)>,
    ) {
        let tcx = self.tcx;
        let is_read = |id| {
            matches!(
                tcx.def_kind(id),
                DefKind::Fn
                    | DefKind::AssocFn
                    | DefKind::Closure
                    | DefKind::SyntheticCoroutineBody
            ) || tcx.is_constant(id)
        };
        // Nearly all of the time goes into this, also where the crate itself has not changed: cargo's `incremental` folder
        // does not keep it, and `ensure_ok` would build nothing there.
        tcx.par_hir_body_owners(|id| {
            if is_read(id) && !tcx.is_constant(id) && !written.contains_key(&id) {
                let _ = tcx.mir_drops_elaborated_and_const_checked(id);
            }
        });
        for id in tcx.hir_body_owners().filter(|id| is_read(*id)) {
            let body = written.remove(&id).unwrap_or_else(|| self.body(id));
            self.draft.bodies.push(body);
        }
    }

    fn body(&mut self, id: LocalDefId) -> (Body<Name>, Inside<Name>) {
        let tcx = self.tcx;
        if tcx.is_constant(id) {
            return self.inside(id, Kind::Constant, tcx.mir_for_ctfe(id));
        }
        let kind = if tcx.is_coroutine(id.to_def_id()) {
            Kind::Async
        } else if tcx.is_closure_like(id.to_def_id()) {
            Kind::Closure
        } else {
            Kind::Function
        };
        let steal = tcx.mir_drops_elaborated_and_const_checked(id);
        // Whoever optimised it already took it.
        if steal.is_stolen() {
            return self.inside(id, kind, tcx.optimized_mir(id));
        }
        self.inside(id, kind, &steal.borrow())
    }

    /// What `body` holds, the code of the async function or block `id` as it is written. Whoever waits for it reads what it
    /// answers out of a `Poll::Ready`, which the compiler puts around it only as it makes a state machine of it.
    pub(crate) fn awaited(
        &mut self,
        id: LocalDefId,
        body: &mir::Body<'tcx>,
    ) -> (Body<Name>, Inside<Name>) {
        let (head, mut inside) = self.inside(id, Kind::Async, body);
        let ready = self.tcx.lang_items().poll_ready_variant();
        if let Some(ready) = ready.filter(|_| self.tcx.coroutine_is_async(id.to_def_id()))
        {
            let ready = self.path(ready);
            let whole = |local| Place {
                local,
                steps: Vec::new(),
            };
            let answer = inside.locals.len();
            let holds = inside.locals.first().is_none_or(|one| one.holds);
            let lends = inside.locals.first().is_some_and(|one| one.lends);
            let tells = inside.locals.first().is_some_and(|one| one.tells);
            inside.locals.push(Local {
                name: None,
                may_change: false,
                holds,
                lends,
                tells,
            });
            for (block, read) in inside.blocks.iter_mut().zip(body.basic_blocks.iter()) {
                if !matches!(block.end, End::Return) {
                    continue;
                }
                let line = self.line(read.terminator().source_info.span);
                let mut write = |to, makes, of| {
                    block.writes.push(Write {
                        to: whole(to),
                        makes,
                        of: vec![Value::Place(whole(of))],
                        line,
                    });
                };
                write(answer, Makes::Same, 0);
                write(0, Makes::Made(ready), answer);
            }
        }
        (head, inside)
    }

    /// What `body`, the code of `id`, holds.
    fn inside(
        &mut self,
        id: LocalDefId,
        kind: Kind,
        body: &mir::Body<'tcx>,
    ) -> (Body<Name>, Inside<Name>) {
        let tcx = self.tcx;
        let mut item = id.to_def_id();
        while tcx.is_typeck_child(item) {
            item = tcx.parent(item);
        }
        let of_trait = tcx
            .opt_associated_item(item)
            .and_then(|one| one.trait_item_def_id())
            .filter(|of| *of != item);
        let of_type = of_trait.and_then(|_| {
            let of = tcx.impl_trait_ref(tcx.impl_of_assoc(item)?).skip_binder();
            // The type that has the trait stands first. A text that is made from a type of ours goes by that one.
            let types = of.args.iter().flat_map(|one| one.walk());
            let mut types = types.filter_map(|one| one.as_type()?.ty_adt_def());
            Some(match types.find(|adt| !self.is_language(adt.did())) {
                Some(adt) => self.path(adt.did()),
                None => self.draft.name(String::new()),
            })
        });
        let (file, line, _) = self.lines(body.span);
        let written_by = written_by(body.span);
        let head = Body {
            path: self.path(id.to_def_id()),
            item: self.path(item),
            kind,
            file: self.draft.name(file),
            line,
            args: body.arg_count,
            implements: of_trait.map(|of| self.path(of)),
            of_type,
            written_by: written_by.map(|by| self.draft.name(by)),
        };
        let mut locals: Vec<_> = body
            .local_decls
            .iter()
            .map(|one| Local {
                name: None,
                // A list that `vec!` makes is filled through a pointer which says that it changes nothing.
                may_change: match one.ty.kind() {
                    ty::Ref(_, _, how) => how.is_mut(),
                    ty::RawPtr(..) => true,
                    _ => false,
                },
                holds: one.ty.may_hold(),
                lends: one.ty.lends(),
                tells: tcx.tells(one.ty),
            })
            .collect();
        for one in &body.var_debug_info {
            if let VarDebugInfoContents::Place(place) = one.value
                && place.projection.is_empty()
                && let Some(local) = locals.get_mut(place.local.as_usize())
            {
                local.name = Some(self.draft.name(one.name.to_string()));
            }
        }
        let looks = Looks::of(body, self.tcx);
        let blocks = body.basic_blocks.iter();
        let blocks = blocks.map(|one| self.block(id, body, one, &looks));
        let blocks = blocks.collect();
        let all = body.basic_blocks.iter_enumerated();
        // The compiler works a constant out, and refuses one that does not fit.
        let all = all.filter(|_| kind != Kind::Constant);
        let crashes = all
            .filter(|(_, one)| !one.is_cleanup)
            .filter_map(|(at, one)| {
                let (by, of) = self.crash(body, one, &looks)?;
                Some(Crash {
                    block: at.as_usize(),
                    by,
                    of,
                    line: self.line(one.terminator().source_info.span),
                })
            });
        let crashes = crashes.collect();
        (
            head,
            Inside {
                locals,
                blocks,
                crashes,
            },
        )
    }

    /// Why the language may end the program at the end of a block, and by which values; none where the code alone shows
    /// that it does not.
    fn crash(
        &mut self,
        body: &mir::Body<'tcx>,
        block: &mir::BasicBlockData<'tcx>,
        looks: &Looks<'tcx>,
    ) -> Option<(Misfit, Vec<Value<Name>>)> {
        let tcx = self.tcx;
        let (cond, msg) = match &block.terminator().kind {
            TerminatorKind::Call { func, args, .. } => {
                let index = self.indexes(body, func, args);
                return index.or_else(|| self.calculates(body, func, args, looks));
            }
            TerminatorKind::Assert { cond, msg, .. } => (cond, msg),
            _ => return None,
        };
        let worth = |one: &Operand<'tcx>| looks.worth(one);
        let (by, of) = match &**msg {
            AssertKind::BoundsCheck { len, index } => {
                let fits = worth(index).zip(worth(len));
                if fits.is_some_and(|(index, len)| index < len) {
                    return None;
                }
                (Misfit::Index, vec![index, len])
            }
            AssertKind::DivisionByZero(of) | AssertKind::RemainderByZero(of) => {
                // The divisor stands in the question alone.
                let asked = cond.place()?.local;
                let divisor =
                    block
                        .statements
                        .iter()
                        .rev()
                        .find_map(|one| match &one.kind {
                            StatementKind::Assign(both) if both.0.local == asked => {
                                match &both.1 {
                                    Rvalue::BinaryOp(BinOp::Eq, two) => Some(&two.0),
                                    _ => None,
                                }
                            }
                            _ => None,
                        });
                if divisor.and_then(worth).is_some_and(|divisor| divisor != 0) {
                    return None;
                }
                (Misfit::Division, divisor.into_iter().chain([of]).collect())
            }
            AssertKind::Overflow(BinOp::Div | BinOp::Rem, of, by) => {
                // Only the smallest number divided by -1 is too large.
                let size = by.ty(body, tcx).primitive_size(tcx);
                let least = size.unsigned_int_max();
                if worth(by).is_some_and(|by| by != least) {
                    return None;
                }
                (Misfit::Overflow, vec![of, by])
            }
            // The compiler refuses a fixed one that is too large.
            AssertKind::Overflow(BinOp::Shl | BinOp::Shr, _, by)
                if looks.is_fixed(by) =>
            {
                return None;
            }
            AssertKind::Overflow(_, one, other) => {
                if looks.is_fixed(one) && looks.is_fixed(other) {
                    return None;
                }
                (Misfit::Overflow, vec![one, other])
            }
            AssertKind::OverflowNeg(of) => (Misfit::Overflow, vec![of]),
            _ => return None,
        };
        let of = of.into_iter().map(|one| self.value(body, one));
        Some((by, of.collect()))
    }

    /// The same of a call: that of an index or a range into a list, a map or a text of the language.
    fn indexes(
        &mut self,
        body: &mir::Body<'tcx>,
        func: &Operand<'tcx>,
        args: &[Spanned<Operand<'tcx>>],
    ) -> Option<(Misfit, Vec<Value<Name>>)> {
        let tcx = self.tcx;
        let ty::FnDef(id, generics) = func.ty(body, tcx).kind() else {
            return None;
        };
        let of = tcx.trait_of_assoc(*id)?;
        let items = tcx.lang_items();
        if ![items.index_trait(), items.index_mut_trait()].contains(&Some(of)) {
            return None;
        }
        let list = generics.skip_binder().type_at(0);
        let known = match list.kind() {
            ty::Adt(adt, _) => self.is_language(adt.did()),
            ty::Slice(_) | ty::Array(..) | ty::Str => true,
            _ => false,
        };
        let [_, at] = args else { return None };
        if !known {
            return None;
        }
        let by = match at.node.ty(body, tcx).kind() {
            ty::Adt(adt, _) if tcx.is_lang_item(adt.did(), LangItem::RangeFull) => {
                return None;
            }
            ty::Adt(adt, _) => {
                let ranges = [
                    LangItem::Range,
                    LangItem::RangeFrom,
                    LangItem::RangeInclusiveStruct,
                    LangItem::RangeTo,
                    LangItem::RangeToInclusive,
                ];
                match ranges.iter().any(|one| tcx.is_lang_item(adt.did(), *one)) {
                    true => Misfit::Slice,
                    false => Misfit::Index,
                }
            }
            _ => Misfit::Index,
        };
        Some((by, vec![self.value(body, &at.node)]))
    }

    /// The same of a call by which the language calculates with a borrowed number, or divides a `Duration`.
    fn calculates(
        &mut self,
        body: &mir::Body<'tcx>,
        func: &Operand<'tcx>,
        args: &[Spanned<Operand<'tcx>>],
        looks: &Looks<'tcx>,
    ) -> Option<(Misfit, Vec<Value<Name>>)> {
        let tcx = self.tcx;
        let ty::FnDef(id, _) = func.ty(body, tcx).kind() else {
            return None;
        };
        let of = tcx.trait_of_assoc(*id)?;
        let mut all = CALCULATES.iter();
        let (item, by) = all.find(|(item, _)| tcx.is_lang_item(of, *item))?;
        if *by == Misfit::Overflow && !tcx.sess.overflow_checks() {
            return None;
        }
        let bare = |one: &Spanned<Operand<'tcx>>| one.node.ty(body, tcx).peel_refs();
        let is_time = |of: ty::Ty<'tcx>| {
            let adt = of.ty_adt_def().map(|adt| adt.did());
            adt.is_some_and(|did| {
                self.is_language(did) && tcx.item_name(did).as_str() == "Duration"
            })
        };
        let numbers = args.iter().all(|one| bare(one).is_integral());
        let divides = *by == Misfit::Division;
        let time = divides
            && matches!(args, [one, by] if is_time(bare(one)) && bare(by).is_integral());
        if !numbers && !time {
            return None;
        }
        let worth = |one: &Spanned<Operand<'tcx>>| looks.worth(&one.node);
        let of = match args {
            [_, by] if divides && worth(by).is_some_and(|by| by != 0) => return None,
            [one, by] if divides => vec![by, one],
            [one, by] => {
                let shifts = [
                    LangItem::Shl,
                    LangItem::ShlAssign,
                    LangItem::Shr,
                    LangItem::ShrAssign,
                ];
                let bits = bare(one).primitive_size(tcx).bits();
                if shifts.contains(item)
                    && worth(by).is_some_and(|by| by < u128::from(bits))
                {
                    return None;
                }
                vec![one, by]
            }
            // The opposite of a number without a sign is none that the language has.
            [one] => vec![one],
            _ => return None,
        };
        let of = of.into_iter().map(|one| {
            let mut value = self.value(body, &one.node);
            let mut ty = one.node.ty(body, tcx);
            while let (Value::Place(place), ty::Ref(_, to, _)) = (&mut value, ty.kind()) {
                place.steps.push(Step::Behind);
                ty = *to;
            }
            value
        });
        Some((*by, of.collect()))
    }

    fn block(
        &mut self,
        id: LocalDefId,
        body: &mir::Body<'tcx>,
        block: &mir::BasicBlockData<'tcx>,
        looks: &Looks<'tcx>,
    ) -> Block<Name> {
        // What unwinds is no way out that a caller reads.
        if block.is_cleanup {
            return Block {
                writes: Vec::new(),
                end: End::Dead,
            };
        }
        let writes = block.statements.iter().filter_map(|one| {
            let (to, (makes, of)) = match &one.kind {
                StatementKind::Assign(both) => {
                    let (makes, of) = self.made(body, &both.1);
                    let makes = match makes {
                        Makes::Compared { .. } if looks.own.contains(&both.0.local) => {
                            Makes::Computed
                        }
                        makes => makes,
                    };
                    (self.place(body, &both.0), (makes, of))
                }
                StatementKind::SetDiscriminant { place, .. } => {
                    (self.place(body, place), (Makes::Untold, Vec::new()))
                }
                StatementKind::Intrinsic(does) => match &**does {
                    NonDivergingIntrinsic::CopyNonOverlapping(CopyNonOverlapping {
                        dst: Operand::Copy(to) | Operand::Move(to),
                        ..
                    }) => {
                        let mut to = self.place(body, to);
                        to.steps.push(Step::Behind);
                        (to, (Makes::Untold, Vec::new()))
                    }
                    // A pointer that is fixed leads to no place of this code.
                    NonDivergingIntrinsic::CopyNonOverlapping(_)
                    | NonDivergingIntrinsic::Assume(_) => return None,
                },
                // None of them changes a value.
                StatementKind::FakeRead(_)
                | StatementKind::StorageLive(_)
                | StatementKind::StorageDead(_)
                | StatementKind::PlaceMention(_)
                | StatementKind::AscribeUserType(..)
                | StatementKind::Coverage(_)
                | StatementKind::ConstEvalCounter
                | StatementKind::Nop
                | StatementKind::BackwardIncompatibleDropHint { .. } => return None,
            };
            Some(Write {
                to,
                makes,
                of,
                line: self.line(one.source_info.span),
            })
        });
        let mut writes: Vec<_> = writes.collect();
        let end = block.terminator();
        let line = self.line(end.source_info.span);
        let untold = |to| Write {
            to,
            makes: Makes::Untold,
            of: Vec::new(),
            line,
        };
        let end = match &end.kind {
            TerminatorKind::Call {
                func,
                args,
                destination,
                target,
                ..
            } => {
                let of = func.ty(body, self.tcx);
                let called = self.called(id.to_def_id(), of);
                let tcx = self.tcx;
                let given = args.iter().map(|one| one.node.ty(body, tcx));
                let given = given.map(|of| self.type_of(of, id.to_def_id())).collect();
                let types = match of.kind() {
                    // A conversion or a `collect` picks a function by what it answers.
                    ty::FnDef(id, generics) if !id.is_local() => {
                        let tcx = self.tcx;
                        let generics = generics.skip_binder();
                        let given = args.iter().map(|one| one.node.ty(body, tcx));
                        let given = given.chain(generics.types());
                        self.taken(given.chain([destination.ty(body, tcx).ty]))
                    }
                    _ => Vec::new(),
                };
                let run = args.iter().enumerate().filter(|(_, one)| {
                    let of = one.node.ty(body, self.tcx);
                    of.can_run(self.tcx, id.to_def_id())
                });
                let run = run.map(|(at, _)| at).collect();
                let hidden = args.iter().enumerate().filter(|(_, one)| {
                    let of = one.node.ty(body, self.tcx);
                    of.hides(self.tcx, id.to_def_id())
                });
                let hidden = hidden.map(|(at, _)| at).collect();
                let by = !matches!(of.kind(), ty::FnDef(..));
                let by = by.then(|| self.value(body, func));
                End::Call(Box::new(Call {
                    to: called.to,
                    real: called.real,
                    dynamic: called.dynamic,
                    given,
                    made_for: called.made_for,
                    args: args.iter().map(|one| self.value(body, &one.node)).collect(),
                    result: self.place(body, destination),
                    types,
                    run,
                    hidden,
                    by,
                    next: target.map(|at| at.as_usize()),
                    line,
                }))
            }
            TerminatorKind::SwitchInt { discr, targets } => End::Switch {
                on: self.value(body, discr),
                values: targets
                    .iter()
                    .map(|(value, at)| {
                        (self.draft.name(value.to_string()), at.as_usize())
                    })
                    .collect(),
                other: targets.otherwise().as_usize(),
            },
            TerminatorKind::Drop { place, target, .. } => End::Drop {
                of: self.place(body, place),
                runs: self.drops(place.ty(body, self.tcx).ty),
                next: target.as_usize(),
                line,
            },
            TerminatorKind::Return => End::Return,
            TerminatorKind::Goto { target, .. }
            | TerminatorKind::FalseUnwind {
                real_target: target,
                ..
            }
            | TerminatorKind::FalseEdge {
                real_target: target,
                ..
            }
            | TerminatorKind::Assert { target, .. } => End::Go(target.as_usize()),
            TerminatorKind::Yield {
                resume, resume_arg, ..
            } => {
                writes.push(untold(self.place(body, resume_arg)));
                End::Go(resume.as_usize())
            }
            TerminatorKind::InlineAsm {
                operands, targets, ..
            } => {
                let written = operands.iter().filter_map(|one| match one {
                    InlineAsmOperand::Out { place, .. } => place.as_ref(),
                    InlineAsmOperand::InOut { out_place, .. } => out_place.as_ref(),
                    InlineAsmOperand::In { .. }
                    | InlineAsmOperand::Const { .. }
                    | InlineAsmOperand::SymFn { .. }
                    | InlineAsmOperand::SymStatic { .. }
                    | InlineAsmOperand::Label { .. } => None,
                });
                writes.extend(written.map(|to| untold(self.place(body, to))));
                match &**targets {
                    [] => End::Dead,
                    [one] => End::Go(one.as_usize()),
                    [one, others @ ..] => End::Switch {
                        on: Value::Untold(Vec::new()),
                        values: others
                            .iter()
                            .map(|to| (self.draft.name(String::new()), to.as_usize()))
                            .collect(),
                        other: one.as_usize(),
                    },
                }
            }
            // What the function that runs in this one's place answers is what this one answers.
            TerminatorKind::TailCall { .. } => {
                writes.push(untold(Place {
                    local: 0,
                    steps: Vec::new(),
                }));
                End::Return
            }
            TerminatorKind::UnwindResume
            | TerminatorKind::UnwindTerminate(_)
            | TerminatorKind::Unreachable
            | TerminatorKind::CoroutineDrop => End::Dead,
        };
        Block { writes, end }
    }

    /// The structs and enums in these types that are not the language's, and an empty name for what is not named.
    fn taken(&mut self, types: impl Iterator<Item = ty::Ty<'tcx>>) -> Vec<Name> {
        let mut taken = BTreeSet::new();
        for one in types
            .flat_map(|of| of.walk())
            .filter_map(|one| one.as_type())
        {
            match one.kind() {
                ty::Adt(adt, _) if !self.is_language(adt.did()) => {
                    taken.insert(self.path(adt.did()));
                }
                ty::Param(_) | ty::Dynamic(..) | ty::Alias(..) => {
                    taken.insert(self.draft.name(String::new()));
                }
                _ => {}
            }
        }
        taken.into_iter().collect()
    }

    fn is_language(&self, id: DefId) -> bool {
        LANGUAGE.contains(&self.tcx.crate_name(id.krate).as_str())
    }

    /// The functions `Drop::drop` that run where a value of this type ends, but for those of the language, and an empty
    /// name where the type does not tell all that it holds.
    fn drops(&mut self, of: ty::Ty<'tcx>) -> Vec<Name> {
        let tcx = self.tcx;
        if let Some(known) = self.drops.get(&of) {
            return known.clone();
        }
        let (mut ends, mut seen, mut untold) = (Vec::new(), HashSet::new(), false);
        // Beside each type stands whether it is a field's, whose parameters are looked at with the type around it.
        let mut todo = vec![(of, false)];
        while let Some((one, of_field)) = todo.pop() {
            if !seen.insert((one, of_field)) {
                continue;
            }
            match one.kind() {
                ty::Adt(adt, generics) => {
                    todo.extend(generics.types().map(|one| (one, of_field)));
                    // What a type of the language ends is what it holds.
                    if self.is_language(adt.did()) {
                        continue;
                    }
                    ends.extend(tcx.adt_destructor(adt.did()).map(|end| end.did));
                    let fields = adt.all_fields();
                    todo.extend(
                        fields.map(|field| (tcx.type_of(field.did).skip_binder(), true)),
                    );
                }
                ty::Tuple(parts) => todo.extend(parts.iter().map(|one| (one, of_field))),
                ty::Array(one, _) | ty::Slice(one) => todo.push((*one, of_field)),
                ty::Closure(_, of) => {
                    let taken = of.as_closure().upvar_tys();
                    todo.extend(taken.iter().map(|one| (one, of_field)));
                }
                ty::Param(_) => untold |= !of_field,
                ty::Dynamic(..)
                | ty::Alias(..)
                | ty::Coroutine(..)
                | ty::CoroutineClosure(..) => untold = true,
                _ => {}
            }
        }
        let mut ends: Vec<_> = ends.into_iter().map(|id| self.path(id)).collect();
        ends.extend(untold.then(|| self.draft.name(String::new())));
        self.drops.insert(of, ends.clone());
        ends
    }

    fn called(&mut self, by: DefId, of: ty::Ty<'tcx>) -> Called {
        let ty::FnDef(id, generics) = of.kind() else {
            let none = self.draft.name(String::new());
            return Called::untold(none);
        };
        let tcx = self.tcx;
        let to = self.path(*id);
        let generics = tcx.erase_and_anonymize_regions(generics.skip_binder());
        let env = TypingEnv::post_analysis(tcx, by);
        let Ok(Some(found)) = Instance::try_resolve(tcx, env, *id, generics) else {
            return Called::untold(to);
        };
        let made_for = match self.is_language(found.def_id()) {
            false if found.args.types().next().is_some() => found
                .args
                .iter()
                .map(|one| {
                    let of = one.as_type();
                    of.map_or(TypeOf::Untold, |of| self.type_of(of, by))
                })
                .collect(),
            _ => Vec::new(),
        };
        Called {
            to,
            real: self.path(found.def_id()),
            dynamic: matches!(found.def, InstanceKind::Virtual(..)),
            made_for,
        }
    }

    /// The type of a value in the code of `within`.
    fn type_of(&mut self, of: ty::Ty<'tcx>, within: DefId) -> TypeOf<Name> {
        let bare = of.peel_refs();
        let bare = match bare.kind() {
            // The compiler knows what a function of ours answers as `impl`.
            ty::Alias(..) => {
                let tcx = self.tcx;
                let told = tcx.try_normalize_erasing_regions(
                    TypingEnv::post_analysis(tcx, within),
                    Unnormalized::new(tcx.erase_and_anonymize_regions(bare)),
                );
                told.unwrap_or(bare).peel_refs()
            }
            _ => bare,
        };
        let word = match bare.kind() {
            ty::Adt(adt, _) => return TypeOf::Named(self.path(adt.did())),
            ty::Param(one) => return TypeOf::Parameter(one.index as usize),
            ty::Dynamic(..) => return TypeOf::Dynamic,
            ty::Bool | ty::Char | ty::Int(_) | ty::Uint(_) | ty::Float(_) | ty::Str => {
                bare.to_string()
            }
            ty::Slice(_) => "slice".to_owned(),
            ty::Array(..) => "array".to_owned(),
            ty::Tuple(_) => "tuple".to_owned(),
            ty::RawPtr(..) => "pointer".to_owned(),
            ty::FnDef(..) | ty::FnPtr(..) => "function".to_owned(),
            ty::Closure(..) | ty::CoroutineClosure(..) => "closure".to_owned(),
            ty::Coroutine(..) => "future".to_owned(),
            _ => return TypeOf::Untold,
        };
        TypeOf::Named(self.draft.name(word))
    }

    fn place(&mut self, body: &mir::Body<'tcx>, place: &mir::Place<'tcx>) -> Place<Name> {
        let mut steps = Vec::new();
        for (base, step) in place.iter_projections() {
            let step = match step {
                ProjectionElem::Deref => Step::Behind,
                ProjectionElem::Downcast(Some(name), _) => {
                    Step::Variant(self.draft.name(name.to_string()))
                }
                ProjectionElem::Field(at, _) => {
                    let of = base.ty(body, self.tcx);
                    let ty::Adt(adt, _) = of.ty.kind() else {
                        steps.push(Step::Part(at.index()));
                        continue;
                    };
                    let variant = match of.variant_index {
                        Some(at) => adt.variant(at),
                        None if adt.is_enum() => continue,
                        None => adt.non_enum_variant(),
                    };
                    Step::Field(self.field(variant, at))
                }
                ProjectionElem::Index(_)
                | ProjectionElem::ConstantIndex { .. }
                | ProjectionElem::Subslice { .. } => Step::Element,
                // What a future keeps lies in the one of its states that it belongs to.
                ProjectionElem::Downcast(None, state) => {
                    Step::Variant(self.draft.name(state.as_usize().to_string()))
                }
                // The same value by another type.
                ProjectionElem::OpaqueCast(_)
                | ProjectionElem::UnwrapUnsafeBinder(_)
                | ProjectionElem::PhantomDeref => continue,
            };
            steps.push(step);
        }
        Place {
            local: place.local.as_usize(),
            steps,
        }
    }

    fn value(&mut self, body: &mir::Body<'tcx>, value: &Operand<'tcx>) -> Value<Name> {
        match value {
            Operand::Copy(place) | Operand::Move(place) => {
                Value::Place(self.place(body, place))
            }
            Operand::Constant(one) => self.constant(one, body.source.def_id()),
            Operand::RuntimeChecks(_) => Value::Untold(Vec::new()),
        }
    }

    /// Whether a value of this type may hold a function, a closure or a value of `dyn`, also where the type does not tell.
    fn may_run(&mut self, of: ty::Ty<'tcx>) -> bool {
        if let Some(known) = self.running.get(&of) {
            return *known;
        }
        let tcx = self.tcx;
        // Beside each type stands whether it is a field's, whose parameters are looked at with the type around it.
        let (mut seen, mut todo) = (HashSet::new(), vec![(of, false)]);
        let mut runs = false;
        while let Some((one, of_field)) = todo.pop() {
            if !seen.insert((one, of_field)) {
                continue;
            }
            match one.kind() {
                ty::Bool
                | ty::Char
                | ty::Int(_)
                | ty::Uint(_)
                | ty::Float(_)
                | ty::Str
                | ty::Never => {}
                ty::Adt(adt, generics) => {
                    todo.extend(generics.types().map(|one| (one, of_field)));
                    let fields = adt.all_fields();
                    todo.extend(
                        fields.map(|field| (tcx.type_of(field.did).skip_binder(), true)),
                    );
                }
                ty::Tuple(parts) => todo.extend(parts.iter().map(|one| (one, of_field))),
                ty::Array(one, _)
                | ty::Slice(one)
                | ty::Ref(_, one, _)
                | ty::RawPtr(one, _)
                | ty::Pat(one, _) => todo.push((*one, of_field)),
                ty::Param(_) if of_field => {}
                _ => {
                    runs = true;
                    break;
                }
            }
        }
        self.running.insert(of, runs);
        runs
    }

    /// Whether all that a constant is made of is fixed, where it stands in the code of `within`.
    fn is_fixed(&mut self, one: &ConstOperand<'tcx>, within: DefId) -> bool {
        let tcx = self.tcx;
        let env = TypingEnv::post_analysis(tcx, within);
        let of = one.const_.ty();
        // Others may fill what changes inside, such as a lock.
        let changes =
            |behind: ty::Ty<'tcx>| of.is_mutable_ptr() || !behind.is_freeze(tcx, env);
        if of.builtin_deref(true).is_some_and(changes) {
            return false;
        }
        // Whoever has a function may run it, whatever it lies in.
        if self.may_run(of) {
            return false;
        }
        if let Some(of) = one.check_static_ptr(tcx) {
            return self.is_plain(of);
        }
        match one.const_ {
            Const::Val(..) => true,
            Const::Ty(_, of) => of.try_to_value().is_some(),
            Const::Unevaluated(of, _) => {
                if let Some(at) = of.promoted {
                    return self.is_plain_body(&tcx.promoted_mir(of.def)[at], within);
                }
                let generics = tcx.erase_and_anonymize_regions(of.args);
                match Instance::try_resolve(tcx, env, of.def, generics) {
                    Ok(Some(found)) => self.is_plain(found.def_id()),
                    _ => false,
                }
            }
        }
    }

    fn is_plain(&mut self, id: DefId) -> bool {
        if let Some(known) = self.plain.get(&id) {
            return *known;
        }
        let is_static = matches!(self.tcx.def_kind(id), DefKind::Static { .. });
        // Statics may name one another. What makes one of another crate, or of C, is not told.
        self.plain.insert(id, true);
        // Of a number or a text that stands there as it is, a crate keeps no code.
        let plain = self.is_language(id)
            || (!is_static && self.tcx.is_trivial_const(id))
            || ((id.is_local() || !is_static)
                && !self.tcx.is_foreign_item(id)
                && self.is_plain_body(self.tcx.mir_for_ctfe(id), id));
        self.plain.insert(id, plain);
        plain
    }

    fn is_plain_body(&mut self, body: &mir::Body<'tcx>, within: DefId) -> bool {
        let tcx = self.tcx;
        let calls = body.basic_blocks.iter().filter(|block| !block.is_cleanup);
        let mut calls = calls.filter_map(|block| match &block.terminator().kind {
            TerminatorKind::Call { func, .. } => Some(func.ty(body, tcx)),
            _ => None,
        });
        let told = calls.all(|of| {
            matches!(of.kind(), ty::FnDef(id, _)
                if self.is_language(*id) || tcx.is_constructor(*id))
        });
        // Whether it holds a function its type says.
        let values = Operands::of(body).values.into_iter();
        let mut values = values.filter(|one| !one.const_.ty().is_fn());
        told && values.all(|one| self.is_fixed(&one, within))
    }

    /// The functions, the closures, and the constants and statics that are not the language's, which a constant is made of.
    fn made_of(&mut self, one: &ConstOperand<'tcx>, within: DefId) -> Vec<Name> {
        let tcx = self.tcx;
        let mut found = Vec::new();
        let mut todo = vec![*one];
        while let Some(one) = todo.pop() {
            if let ty::FnDef(id, _) = one.const_.ty().kind() {
                found.push(*id);
            } else if let Some(of) = one.check_static_ptr(tcx) {
                found.push(of);
            } else if let Const::Unevaluated(of, _) = one.const_ {
                if let Some(at) = of.promoted {
                    let all = Operands::of(&tcx.promoted_mir(of.def)[at]);
                    found.extend(all.closures);
                    todo.extend(all.values);
                    continue;
                }
                let env = TypingEnv::post_analysis(tcx, within);
                let generics = tcx.erase_and_anonymize_regions(of.args);
                let real = Instance::try_resolve(tcx, env, of.def, generics);
                found.push(match real {
                    Ok(Some(real)) => real.def_id(),
                    _ => of.def,
                });
            }
        }
        found.retain(|id| tcx.def_kind(*id).is_fn_like() || !self.is_language(*id));
        found.into_iter().map(|id| self.path(id)).collect()
    }

    fn constant(&mut self, one: &ConstOperand<'tcx>, within: DefId) -> Value<Name> {
        let value = one.const_;
        if let ty::FnDef(..) = value.ty().kind() {
            // Of a trait's function that of the type, where the code tells it.
            let called = self.called(within, value.ty());
            return Value::Function(match called.dynamic {
                true => called.to,
                false => called.real,
            });
        }
        if !self.is_fixed(one, within) {
            return Value::Untold(self.made_of(one, within));
        }
        if let Const::Unevaluated(of, _) = value
            && of.promoted.is_none()
            && self.tcx.opt_item_name(of.def).is_some()
        {
            return Value::Named(self.path(of.def));
        }
        if let Some(of) = one.check_static_ptr(self.tcx) {
            return Value::Named(self.path(of));
        }
        if let Const::Unevaluated(of, _) = value
            && let Some(at) = of.promoted
            && let Some(id) = of.def.as_local()
            && self.tcx.promoted_mir(of.def)[at].makes_a_type()
        {
            return Value::Named(self.drawn(id, at));
        }
        let text = match value {
            // The compiler drew it out of the function: what it is made of says more than its name.
            Const::Unevaluated(of, _) if let Some(at) = of.promoted => {
                let mut shown = Vec::new();
                Constants(&mut shown).visit_body(&self.tcx.promoted_mir(of.def)[at]);
                match shown.as_slice() {
                    [] => "an empty value".to_owned(),
                    shown => shown.join(", "),
                }
            }
            _ => with_no_trimmed_paths!(value.to_string()),
        };
        let text = match text.char_indices().nth(SHOWN) {
            Some((end, _)) => format!("{}{CUT}", &text[..end]),
            None => text,
        };
        Value::Fixed(self.draft.name(text))
    }

    /// The path of a constant that the compiler drew out of a function, which gets a body of its own.
    fn drawn(&mut self, id: LocalDefId, at: mir::Promoted) -> Name {
        let of = id.to_def_id();
        let path = format!("{}::{{constant#{}}}", self.path_of(of), at.as_usize());
        let path = self.draft.name(path);
        if self.drawn.insert((of, at)) {
            let body = self.drawn_body(id, path, &self.tcx.promoted_mir(of)[at]);
            self.draft.bodies.push(body);
        }
        path
    }

    /// The body of a constant that was drawn out of the function `id`, by the path `path`.
    fn drawn_body(
        &mut self,
        id: LocalDefId,
        path: Name,
        made: &mir::Body<'tcx>,
    ) -> (Body<Name>, Inside<Name>) {
        let (head, inside) = self.inside(id, Kind::Constant, made);
        let head = Body {
            path,
            implements: None,
            of_type: None,
            ..head
        };
        (head, inside)
    }

    fn made(
        &mut self,
        body: &mir::Body<'tcx>,
        value: &Rvalue<'tcx>,
    ) -> (Makes<Name>, Vec<Value<Name>>) {
        match value {
            Rvalue::Cast(CastKind::IntToInt, one, to)
                if !one.ty(body, self.tcx).has_room_in(*to, self.tcx) =>
            {
                (Makes::Computed, vec![self.value(body, one)])
            }
            Rvalue::Cast(
                CastKind::FloatToFloat | CastKind::FloatToInt | CastKind::IntToFloat,
                one,
                _,
            ) => (Makes::Computed, vec![self.value(body, one)]),
            Rvalue::Use(one, ..)
            | Rvalue::Cast(_, one, _)
            | Rvalue::WrapUnsafeBinder(one, _) => {
                (Makes::Same, vec![self.value(body, one)])
            }
            Rvalue::CopyForDeref(place) | Rvalue::Reborrow(_, _, place) => {
                (Makes::Same, vec![Value::Place(self.place(body, place))])
            }
            Rvalue::UnaryOp(UnOp::Not, one) if one.ty(body, self.tcx).is_bool() => {
                (Makes::Not, vec![self.value(body, one)])
            }
            Rvalue::UnaryOp(_, one) => (Makes::Computed, vec![self.value(body, one)]),
            Rvalue::Repeat(one, _) => (Makes::Tuple, vec![self.value(body, one)]),
            Rvalue::Ref(_, _, place) | Rvalue::RawPtr(_, place) => {
                (Makes::Borrow, vec![Value::Place(self.place(body, place))])
            }
            Rvalue::BinaryOp(does, two) => {
                let test = match does {
                    BinOp::Lt => Some(Test::Less),
                    BinOp::Le => Some(Test::AtMost),
                    BinOp::Gt => Some(Test::More),
                    BinOp::Ge => Some(Test::AtLeast),
                    BinOp::Eq => Some(Test::Same),
                    BinOp::Ne => Some(Test::Other),
                    _ => None,
                };
                let total = !two.0.ty(body, self.tcx).is_floating_point();
                let makes =
                    test.map_or(Makes::Computed, |test| Makes::Compared { test, total });
                let two = [&two.0, &two.1].map(|one| self.value(body, one));
                (makes, two.into())
            }
            Rvalue::Discriminant(place) => {
                let makes = match place.ty(body, self.tcx).ty.kind() {
                    ty::Adt(adt, _) => {
                        if !adt.did().is_local() {
                            self.foreign.insert(adt.did());
                        }
                        Makes::VariantOf(self.path(adt.did()))
                    }
                    // Which step of its own a coroutine is at.
                    _ => Makes::Computed,
                };
                (makes, vec![Value::Place(self.place(body, place))])
            }
            Rvalue::Aggregate(kind, parts) => {
                let mut parts: Vec<_> =
                    parts.iter().map(|one| self.value(body, one)).collect();
                let makes = match &**kind {
                    AggregateKind::Adt(id, at, ..) => {
                        let adt = self.tcx.adt_def(*id);
                        Makes::Made(if adt.is_enum() {
                            self.path(adt.variant(*at).def_id)
                        } else {
                            self.path(*id)
                        })
                    }
                    AggregateKind::Closure(id, _)
                    | AggregateKind::Coroutine(id, _)
                    | AggregateKind::CoroutineClosure(id, _) => {
                        Makes::Closure(self.path(*id))
                    }
                    // Behind the pointer stands how long it is.
                    AggregateKind::RawPtr(..) => {
                        parts.truncate(1);
                        Makes::Same
                    }
                    AggregateKind::Array(_) | AggregateKind::Tuple => Makes::Tuple,
                };
                (makes, parts)
            }
            Rvalue::ThreadLocalRef(id) => {
                (Makes::Untold, vec![Value::Untold(vec![self.path(*id)])])
            }
        }
    }

    /// Takes in the crate's structs and enums, and the enums of others that its code branches by.
    pub(crate) fn types(&mut self) {
        let tcx = self.tcx;
        for id in tcx.hir_crate_items(()).definitions() {
            if matches!(tcx.def_kind(id), DefKind::Struct | DefKind::Enum) {
                self.of_type(tcx.adt_def(id));
            }
        }
        let mut foreign: Vec<_> = mem::take(&mut self.foreign).into_iter().collect();
        foreign.sort_by_key(|id| self.path_of(*id));
        for id in foreign {
            self.of_type(tcx.adt_def(id));
        }
    }

    fn fields(&mut self, of: &VariantDef) -> Vec<Name> {
        let names = of.fields.iter().map(|one| one.name.to_string());
        names.map(|name| self.draft.name(name)).collect()
    }

    fn of_type(&mut self, adt: AdtDef<'tcx>) {
        let own = match adt.is_struct() {
            true => self.fields(adt.non_enum_variant()),
            false => Vec::new(),
        };
        let mut variants = Vec::new();
        if adt.is_enum() {
            for (at, number) in adt.discriminants(self.tcx) {
                let of = adt.variant(at);
                variants.push(Variant {
                    fields: self.fields(of),
                    number: self.draft.name(number.val.to_string()),
                    name: self.draft.name(of.name.to_string()),
                });
            }
        }
        let path = self.path(adt.did());
        self.draft.types.push(Type {
            path,
            variants,
            fields: own,
        });
    }
}

/// What a body makes its values of, beside the functions that it calls.
#[derive(Default)]
struct Operands<'tcx> {
    values: Vec<ConstOperand<'tcx>>,
    closures: Vec<DefId>,
}

impl<'tcx> Operands<'tcx> {
    fn of(body: &mir::Body<'tcx>) -> Self {
        let mut all = Self::default();
        all.visit_body(body);
        all
    }
}

impl<'tcx> Visitor<'tcx> for Operands<'tcx> {
    fn visit_const_operand(&mut self, one: &ConstOperand<'tcx>, _: mir::Location) {
        self.values.push(*one);
    }

    fn visit_rvalue(&mut self, made: &Rvalue<'tcx>, at: mir::Location) {
        if let Rvalue::Aggregate(kind, _) = made
            && let AggregateKind::Closure(id, _) | AggregateKind::CoroutineClosure(id, _) =
                **kind
        {
            self.closures.push(id);
        }
        self.super_rvalue(made, at);
    }

    fn visit_terminator(&mut self, end: &mir::Terminator<'tcx>, at: mir::Location) {
        let TerminatorKind::Call { args, .. } = &end.kind else {
            return self.super_terminator(end, at);
        };
        for one in args {
            self.visit_operand(&one.node, at);
        }
    }
}

trait MakesAType {
    /// Whether a struct or an enum's variant is put together there.
    fn makes_a_type(&self) -> bool;
}

impl MakesAType for mir::Body<'_> {
    fn makes_a_type(&self) -> bool {
        let blocks = self.basic_blocks.iter();
        let mut all = blocks.flat_map(|block| &block.statements);
        all.any(|one| {
            matches!(&one.kind, StatementKind::Assign(both)
                if matches!(&both.1, Rvalue::Aggregate(kind, _)
                    if matches!(**kind, AggregateKind::Adt(..))))
        })
    }
}

/// The constants in a body, as the compiler prints them.
struct Constants<'a>(&'a mut Vec<String>);

impl<'tcx> Visitor<'tcx> for Constants<'_> {
    fn visit_const_operand(&mut self, one: &ConstOperand<'tcx>, _: mir::Location) {
        self.0.push(with_no_trimmed_paths!(one.const_.to_string()));
    }
}

/// The macro that wrote what stands at `span`, none where a person did.
fn written_by(span: Span) -> Option<String> {
    let by = span.ctxt().outer_expn_data();
    match by.kind {
        ExpnKind::Macro(MacroKind::Derive, name) => Some(format!("derive({name})")),
        ExpnKind::Macro(MacroKind::Attr, name) => Some(format!("#[{name}]")),
        ExpnKind::Macro(MacroKind::Bang, name) => Some(format!("{name}!")),
        ExpnKind::Root | ExpnKind::AstPass(_) | ExpnKind::Desugaring(_) => None,
    }
}
