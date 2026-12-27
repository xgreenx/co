//! What the compiler knows of a crate's items and of whom each uses.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    fs,
    io,
};

use clippy_utils::is_in_test;
use co_facts::{
    ENDING,
    FORM,
    Facts,
    How,
    Item,
    Kind,
    Use,
};
use rustc_hir::{
    Attribute,
    Expr,
    ExprKind,
    HirId,
    Pat,
    PatExpr,
    PatExprKind,
    PatKind,
    attrs::AttributeKind,
    def::{
        DefKind,
        Res,
    },
    def_id::{
        DefId,
        LOCAL_CRATE,
        LocalDefId,
    },
    intravisit::{
        self,
        Visitor,
    },
};
use rustc_middle::{
    traits::ImplSource,
    ty::{
        self,
        GenericArgsRef,
        Instance,
        InstanceKind,
        TraitRef,
        Ty,
        TyCtxt,
        TypeckResults,
        TypingEnv,
        adjustment::{
            Adjust,
            DerefAdjustKind,
        },
        print::{
            with_no_trimmed_paths,
            with_no_visible_paths,
            with_resolve_crate_name,
        },
    },
};
use rustc_span::{
    ExpnKind,
    MacroKind,
    Span,
    hygiene::AstPass,
    sym,
};

/// The crates of the standard library, of whose items a use is told of [`STARTS`] alone.
const STANDARD: [&str; 5] = ["std", "core", "alloc", "proc_macro", "test"];
/// Starts a thread, at which a part of a program begins.
const STARTS: &str = "std::thread::functions::spawn";

/// The compiler's answers to whom an item uses.
pub(crate) trait Reads<'tcx> {
    /// Leaves the facts of the crate beside what the compiler makes of it.
    fn leave_facts(self) -> io::Result<()>;

    /// The path of `id` from its crate's name on.
    fn path_of(self, id: DefId) -> String;

    /// The item that `id` stands in: itself, or the function around a closure, or the type around what it derives.
    fn item_of(self, id: LocalDefId) -> Option<LocalDefId>;

    /// Whether the compiler's test harness adds `id`: the `main` of a test program, and a constant for each test.
    fn is_of_harness(self, id: LocalDefId) -> bool;

    /// Whether `id` belongs to the standard library.
    fn is_standard(self, id: DefId) -> bool;

    /// The file and line where `span` begins, and the line where it ends, outside of any macro.
    fn lines(self, span: Span) -> (String, u32, u32);
}

/// What `kind` is in the facts; none for what is no item there.
fn kind_of(kind: DefKind) -> Option<Kind> {
    match kind {
        DefKind::Fn | DefKind::AssocFn => Some(Kind::Function),
        DefKind::Const { .. } | DefKind::AssocConst { .. } | DefKind::Static { .. } => Some(Kind::Constant),
        DefKind::Struct | DefKind::Enum | DefKind::Union | DefKind::TyAlias => Some(Kind::Type),
        DefKind::Trait => Some(Kind::Trait),
        _ => None,
    }
}

impl<'tcx> Reads<'tcx> for TyCtxt<'tcx> {
    fn leave_facts(self) -> io::Result<()> {
        let mut uses: HashMap<LocalDefId, BTreeSet<Use>> = HashMap::new();
        for owner in self.hir_body_owners() {
            let Some(item) = self.item_of(owner).filter(|item| !self.is_of_harness(*item)) else {
                continue;
            };
            let mut body = Body {
                tcx: self,
                typeck: self.typeck(owner),
                env: TypingEnv::post_analysis(self, owner),
                held: BTreeMap::new(),
                uses: uses.entry(item).or_default(),
            };
            body.visit_body(self.hir_body_owned_by(owner));
            body.end();
        }
        let mut items = Vec::new();
        for id in self.hir_crate_items(()).definitions() {
            let Some(kind) = kind_of(self.def_kind(id)) else {
                continue;
            };
            if self.item_of(id) != Some(id) || self.is_of_harness(id) {
                continue;
            }
            let hir = self.local_def_id_to_hir_id(id);
            let name = self.opt_item_ident(id).map_or_else(|| self.def_span(id), |name| name.span);
            let (file, line, _) = self.lines(name);
            let (_, mut first, last) = self.lines(self.hir_span_with_body(hir));
            // The comment and the attributes stand before the item's own text.
            for attribute in self.hir_attrs(hir) {
                let span = match attribute {
                    Attribute::Parsed(AttributeKind::DocComment { span, .. }) => Some(*span),
                    Attribute::Parsed(_) => None,
                    Attribute::Unparsed(written) => Some(written.span),
                };
                if let Some(span) = span {
                    let (of, begins, _) = self.lines(span);
                    if of == file {
                        first = first.min(begins);
                    }
                }
            }
            let mut uses = uses.remove(&id).unwrap_or_default();
            self.held_by(id, line, &mut uses);
            let path = self.path_of(id.to_def_id());
            // A derive names its own type.
            uses.retain(|used| used.path != path);
            items.push(Item {
                file,
                line,
                first: first.min(line),
                last: last.max(line),
                path,
                kind,
                test: is_in_test(self, hir),
                implements: self
                    .opt_associated_item(id.to_def_id())
                    .and_then(|item| item.trait_item_def_id())
                    .filter(|of| *of != id.to_def_id())
                    .map(|of| self.path_of(of)),
                uses: uses.into_iter().collect(),
            });
        }
        items.sort_unstable();
        let facts = Facts {
            form: FORM,
            name: self.crate_name(LOCAL_CRATE).to_string(),
            compiler: self.sess.cfg_version.to_owned(),
            items,
        };
        let path = self.output_filenames(()).with_extension(ENDING);
        fs::write(path, facts.written()?)
    }

    fn path_of(self, id: DefId) -> String {
        with_resolve_crate_name!(with_no_visible_paths!(with_no_trimmed_paths!(self.def_path_str(id))))
    }

    fn item_of(self, id: LocalDefId) -> Option<LocalDefId> {
        let mut id = id;
        loop {
            // What a derive adds belongs to its type.
            if matches!(self.def_kind(id), DefKind::Impl { of_trait: true }) && self.is_automatically_derived(id.to_def_id()) {
                let of = self.type_of(id).instantiate_identity().skip_norm_wip();
                return of.ty_adt_def()?.did().as_local();
            }
            let above = self.opt_local_parent(id);
            let derived = above.is_some_and(|above| {
                matches!(self.def_kind(above), DefKind::Impl { of_trait: true })
                    && self.is_automatically_derived(above.to_def_id())
            });
            // `const _` holds what macros add.
            let unnamed = matches!(self.def_kind(id), DefKind::Const { .. })
                && self.opt_item_name(id.to_def_id()).is_none_or(|name| name.as_str() == "_");
            if !derived && !unnamed && kind_of(self.def_kind(id)).is_some() {
                return Some(id);
            }
            id = above?;
        }
    }

    fn is_of_harness(self, id: LocalDefId) -> bool {
        let made = self.def_span(id).ctxt().outer_expn_data().kind;
        match made {
            ExpnKind::AstPass(AstPass::TestHarness) => true,
            ExpnKind::Macro(MacroKind::Attr, name) => name == sym::test && matches!(self.def_kind(id), DefKind::Const { .. }),
            _ => false,
        }
    }

    fn is_standard(self, id: DefId) -> bool {
        STANDARD.contains(&self.crate_name(id.krate).as_str())
    }

    fn lines(self, span: Span) -> (String, u32, u32) {
        let span = span.source_callsite();
        let map = self.sess.source_map();
        let (begins, ends) = (map.lookup_char_pos(span.lo()), map.lookup_char_pos(span.hi()));
        let line = |line: usize| u32::try_from(line).unwrap_or(u32::MAX);
        let file = begins.file.name.prefer_local_unconditionally().to_string();
        (file, line(begins.line), line(ends.line))
    }
}

/// The types that an item names in its head.
trait Heads<'tcx> {
    /// Adds the types in the signature, the fields or the value of `id`, whose name stands on `line`.
    fn held_by(self, id: LocalDefId, line: u32, uses: &mut BTreeSet<Use>);

    /// The types in `of` that a crate beside the standard library defines.
    fn named_in(self, of: Ty<'tcx>) -> Vec<DefId>;
}

impl<'tcx> Heads<'tcx> for TyCtxt<'tcx> {
    fn held_by(self, id: LocalDefId, line: u32, uses: &mut BTreeSet<Use>) {
        let mut types = Vec::new();
        match self.def_kind(id) {
            DefKind::Fn | DefKind::AssocFn => {
                let signature = self.fn_sig(id).instantiate_identity().skip_norm_wip();
                let signature = signature.skip_binder();
                types.extend(signature.inputs_and_output.iter().map(|of| (of, line)));
            }
            DefKind::Struct | DefKind::Enum | DefKind::Union => {
                for field in self.adt_def(id).all_fields() {
                    let of = self.type_of(field.did).instantiate_identity().skip_norm_wip();
                    types.push((of, self.lines(self.def_span(field.did)).1));
                }
            }
            DefKind::TyAlias | DefKind::Const { .. } | DefKind::Static { .. } | DefKind::AssocConst { .. } => {
                types.push((self.type_of(id).instantiate_identity().skip_norm_wip(), line));
            }
            _ => {}
        }
        for (of, line) in types {
            uses.extend(self.named_in(of).into_iter().map(|of| Use {
                path: self.path_of(of),
                line,
                how: How::Held,
            }));
        }
    }

    fn named_in(self, of: Ty<'tcx>) -> Vec<DefId> {
        let parts = of.walk().filter_map(|part| part.as_type());
        let types = parts.filter_map(|part| match part.kind() {
            ty::Adt(of, _) => Some(of.did()),
            ty::Dynamic(of, ..) => of.principal_def_id(),
            _ => None,
        });
        types.filter(|of| !self.is_standard(*of)).collect()
    }
}

/// A piece of code being read.
struct Body<'b, 'tcx> {
    tcx: TyCtxt<'tcx>,
    typeck: &'tcx TypeckResults<'tcx>,
    env: TypingEnv<'tcx>,
    /// The types of its values, each with the first line that holds one.
    held: BTreeMap<String, u32>,
    uses: &'b mut BTreeSet<Use>,
}

impl<'tcx> Body<'_, 'tcx> {
    /// Takes in the types of its values.
    fn end(self) {
        self.uses.extend(self.held.into_iter().map(|(path, line)| Use {
            path,
            line,
            how: How::Held,
        }));
    }

    fn add(&mut self, id: DefId, span: Span, how: How) {
        let path = self.tcx.path_of(id);
        if !self.tcx.is_standard(id) || path == STARTS {
            self.uses.insert(Use {
                path,
                line: self.tcx.lines(span).1,
                how,
            });
        }
    }

    fn hold(&mut self, of: Ty<'tcx>, span: Span) {
        for of in self.tcx.named_in(of) {
            let line = self.tcx.lines(span).1;
            let first = self.held.entry(self.tcx.path_of(of)).or_insert(line);
            *first = line.min(*first);
        }
    }

    /// Takes in what a path leads to.
    fn name(&mut self, res: Res, id: HirId, span: Span) {
        match res {
            Res::Def(DefKind::Fn | DefKind::AssocFn, _) => {
                // The type of a function's name holds what it is generic over, that of a call too which the compiler adds.
                if let ty::FnDef(of, args) = self.typeck.node_type(id).kind() {
                    self.call(*of, self.tcx.instantiate_bound_regions_with_erased(*args), span);
                }
            }
            Res::Def(DefKind::AssocConst { .. }, of) => {
                self.call(of, self.typeck.node_args(id), span);
            }
            Res::Def(DefKind::Const { .. } | DefKind::Static { .. }, of) => self.add(of, span, How::Named),
            Res::Def(DefKind::Ctor(..), of) => {
                // A constructor stands below its type, that of a variant below the variant.
                let of = self.tcx.parent(of);
                let of = match self.tcx.def_kind(of) {
                    DefKind::Variant => self.tcx.parent(of),
                    _ => of,
                };
                self.add(of, span, How::Named);
            }
            Res::Def(DefKind::Variant, of) => self.add(self.tcx.parent(of), span, How::Named),
            Res::Def(DefKind::Struct | DefKind::Union, of) => self.add(of, span, How::Named),
            _ => {}
        }
    }

    /// Takes in a use of the function or constant `of`, generic over `args`.
    fn call(&mut self, of: DefId, args: GenericArgsRef<'tcx>, span: Span) {
        let args = self.tcx.erase_and_anonymize_regions(args);
        let instance = Instance::try_resolve(self.tcx, self.env, of, args).ok().flatten();
        let Some(instance) = instance else {
            // A trait's own, on a type that is not known here.
            return self.add(of, span, How::Trait);
        };
        let how = match instance.def {
            InstanceKind::Virtual(..) => How::Trait,
            _ => How::Named,
        };
        let id = instance.def_id();
        self.add(id, span, how);
        if !id.is_local() {
            self.handed((id, instance.args), span, &mut HashSet::new());
        }
    }

    /// Takes in what the function or `impl` of another crate, generic over the types beside it, runs of them: it asks a
    /// trait of each. `seen` are the traits asked so far.
    fn handed(
        &mut self,
        (id, args): (DefId, GenericArgsRef<'tcx>),
        span: Span,
        seen: &mut HashSet<TraitRef<'tcx>>,
    ) {
        let asked = self.tcx.clauses_of(id).instantiate(self.tcx, args);
        for clause in asked.clauses {
            let Some(asked) = clause.skip_norm_wip().as_trait_clause().and_then(|asked| asked.no_bound_vars()) else {
                continue;
            };
            let asked = self.tcx.erase_and_anonymize_regions(asked.trait_ref);
            // A type of no crate of ours runs nothing of ours.
            if asked.args.types().all(|of| self.tcx.named_in(of).is_empty()) {
                continue;
            }
            let Ok(asked) = self.tcx.try_normalize_erasing_regions(self.env, ty::Unnormalized::new_wip(asked)) else {
                continue;
            };
            let Ok(ImplSource::UserDefined(found)) = self.tcx.codegen_select_candidate(self.env.as_query_input(asked)) else {
                continue;
            };
            if !seen.insert(asked) || self.tcx.is_automatically_derived(found.impl_def_id) {
                continue;
            }
            if self.tcx.is_standard(found.impl_def_id) {
                // As `&T` does by `T`, and `Vec<T>` by each `T` in it.
                self.handed((found.impl_def_id, found.args), span, seen);
                continue;
            }
            for item in self.tcx.associated_items(found.impl_def_id).in_definition_order() {
                if item.is_fn() {
                    self.add(item.def_id, span, How::Through);
                }
            }
        }
    }
}

impl<'tcx> Visitor<'tcx> for Body<'_, 'tcx> {
    fn visit_expr(&mut self, expr: &'tcx Expr<'tcx>) {
        let of = self.typeck.expr_ty(expr);
        self.hold(of, expr.span);
        let mut from = of;
        for adjusted in self.typeck.expr_adjustments(expr) {
            if let Adjust::Deref(DerefAdjustKind::Overloaded(by)) = &adjusted.kind {
                let args = self.tcx.mk_args(&[from.into()]);
                self.call(by.method_call(self.tcx), args, expr.span);
            }
            from = adjusted.target;
        }
        match &expr.kind {
            ExprKind::Path(path) => self.name(self.typeck.qpath_res(path, expr.hir_id), expr.hir_id, expr.span),
            ExprKind::Struct(path, ..) => self.name(self.typeck.qpath_res(path, expr.hir_id), expr.hir_id, expr.span),
            _ => {
                // A method, or an operator that a type defines.
                if let Some(of) = self.typeck.type_dependent_def_id(expr.hir_id) {
                    let at = match &expr.kind {
                        ExprKind::MethodCall(name, ..) => name.ident.span,
                        _ => expr.span,
                    };
                    self.call(of, self.typeck.node_args(expr.hir_id), at);
                }
            }
        }
        intravisit::walk_expr(self, expr);
    }

    fn visit_pat(&mut self, pat: &'tcx Pat<'tcx>) {
        if let PatKind::Struct(path, ..) | PatKind::TupleStruct(path, ..) = &pat.kind {
            self.name(self.typeck.qpath_res(path, pat.hir_id), pat.hir_id, pat.span);
        }
        intravisit::walk_pat(self, pat);
    }

    fn visit_pat_expr(&mut self, pat: &'tcx PatExpr<'tcx>) {
        if let PatExprKind::Path(path) = &pat.kind {
            self.name(self.typeck.qpath_res(path, pat.hir_id), pat.hir_id, pat.span);
        }
        intravisit::walk_pat_expr(self, pat);
    }
}

