//! What the compiler knows of a crate's items and of whom each uses.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
        HashSet,
    },
    env,
    fs,
    hash::{
        DefaultHasher,
        Hash as _,
        Hasher as _,
    },
    io,
    iter,
    mem,
};

use co_facts::{
    Condition,
    ENDING,
    Facts,
    Field,
    How,
    Item,
    Kind,
    LoopCall,
    PartUse,
    Paths,
    Use,
    Variant,
    flow::Flow,
};
use rustc_abi::FieldIdx;
use rustc_attr_ir::{
    Attribute,
    AttributeKind,
    CfgEntry,
    find_attr,
};
use rustc_data_structures::base_n::{
    CASE_INSENSITIVE,
    ToBaseN as _,
};
use rustc_hir::{
    BinOpKind,
    BodyId,
    Expr,
    ExprKind,
    HirId,
    MatchSource,
    Node,
    Pat,
    PatExpr,
    PatExprKind,
    PatKind,
    Path,
    def::{
        CtorKind,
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
    hir::nested_filter,
    traits::ImplSource,
    ty::{
        self,
        AdtDef,
        FieldDef,
        GenericArgs,
        Instance,
        InstanceKind,
        TraitRef,
        Ty,
        TyCtxt,
        TypeckResults,
        TypingEnv,
        VariantDef,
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
use rustc_session::Session;
use rustc_span::{
    ExpnId,
    ExpnKind,
    Span,
    hygiene::AstPass,
};

use crate::{
    REFUSES,
    lints::Lints as _,
    loops::{
        Loops,
        Repeats as _,
    },
    opens::Opening as _,
    says::Saying as _,
    shapes::Shaped as _,
    words::Decides as _,
    written::Reading as _,
};

/// The crates of the standard library, of whose items a use is told of [`TOLD`] alone.
const STANDARD: [&str; 5] = ["std", "core", "alloc", "proc_macro", "test"];
/// What the facts tell of the standard library: what starts a thread, at which a part of a program begins, what asks
/// another program, and what names the one that runs, by which a test starts its own.
const TOLD: [&str; 7] = [
    "std::env::current_exe",
    "std::net::tcp::TcpStream::connect",
    "std::process::Command::new",
    "std::process::Command::output",
    "std::process::Command::spawn",
    "std::process::Command::status",
    "std::thread::functions::spawn",
];

/// The compiler's answers to whom an item uses.
pub(crate) trait Reads<'tcx> {
    /// Leaves the facts of the crate beside what the compiler makes of it, with what became of its `flow`.
    fn leave_facts(self, flow: Option<Flow>) -> io::Result<()>;

    /// The folder below the build's `incremental` from which the compiler takes up its work on the crate.
    fn incremental(self) -> Option<String>;

    /// A digest of what `items` are, by their paths.
    fn digest_of(self, items: HashSet<DefId>) -> u64;

    /// The path of `id` from its crate's name on.
    fn path_of(self, id: DefId) -> String;

    /// The item that `id` stands in: itself, or the function around a closure, or the type around what it derives.
    fn item_of(self, id: LocalDefId) -> Option<LocalDefId>;

    /// Whether `id` is a closure or stands in one of its item: whoever is given it runs it or not.
    fn is_given(self, id: LocalDefId) -> bool;

    /// The place of the item `id` in its crate, as an indexer of code writes it.
    fn place_of(self, id: LocalDefId) -> String;

    /// The first and last line of `id`, its comment and attributes included.
    fn whole(self, id: HirId) -> (u32, u32);

    /// The first line of the comment and the attributes of `id`.
    fn first_attribute(self, id: HirId) -> Option<u32>;

    /// Where the type of a field is written.
    fn type_span(self, field: LocalDefId) -> Span;

    /// The variants of the enum `id`; none of another item.
    fn variants_of(self, id: LocalDefId) -> Vec<Variant>;

    /// The fields of the type `id` that have a name; none of another item.
    fn fields_of(self, id: LocalDefId) -> Vec<Field>;

    /// The name of the field `field` of `of` below that type: an enum's stands behind its `variant`.
    fn field_name(
        self,
        of: AdtDef<'tcx>,
        variant: &VariantDef,
        field: &FieldDef,
    ) -> Option<String>;

    /// The traits of other packages that the type `id` derives.
    fn derived_by(self, id: LocalDefId) -> Vec<DefId>;

    /// Whether the compiler's test harness adds `id`: the `main` of a test program, and a constant for each test.
    fn is_of_harness(self, id: LocalDefId) -> bool;

    /// Whether `id` runs though no code names it: a trait asks for it, or a macro made it.
    fn is_run_by_others(self, id: LocalDefId) -> bool;

    /// The conditions of `id` and of the modules around it that ask for a feature.
    fn needs(self, id: LocalDefId) -> Option<Condition>;

    /// Whether `id` belongs to the standard library.
    fn is_standard(self, id: DefId) -> bool;

    /// The file and line where `span` begins, and the line where it ends, outside of any macro.
    fn lines(self, span: Span) -> (String, u32, u32);
}

/// A use whose path stands in it.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Used {
    path: String,
    line: u32,
    how: How,
    /// The last two, so that all of one place stand together.
    sure: bool,
    called: bool,
}

impl Used {
    /// Whether it is the use of `name` on the line `line`.
    pub(crate) fn is_of(&self, name: &str, line: u32) -> bool {
        self.line == line && self.path.rsplit("::").next() == Some(name)
    }

    /// Whether a function runs there.
    pub(crate) fn is_called(&self) -> bool {
        self.called
    }

    /// Its line, from 1.
    pub(crate) fn line(&self) -> u32 {
        self.line
    }

    /// It with the number of its path in `paths`.
    fn numbered(self, paths: &mut Paths) -> Use {
        Use {
            path: paths.number(self.path),
            line: self.line,
            how: self.how,
            sure: self.sure,
            called: self.called,
        }
    }
}

/// A variant or a field that stands in code.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Part {
    /// The path of its type.
    of: String,
    /// Its name below that.
    name: String,
    line: u32,
}

impl Part {
    /// It with the numbers of its names in `paths`.
    fn numbered(self, paths: &mut Paths) -> PartUse {
        PartUse {
            of: paths.number(self.of),
            name: paths.number(self.name),
            line: self.line,
        }
    }
}

/// What a piece of code names beside its uses.
pub(crate) struct Beside {
    /// What it uses of the standard library, and the types of its values there.
    standard: HashSet<DefId>,
    /// The variants and fields.
    parts: BTreeSet<Part>,
}

/// The uses of one item.
trait Uses {
    /// They, with the number of each path in `paths`.
    fn told(self, paths: &mut Paths) -> Vec<Use>;
}

impl Uses for BTreeSet<Used> {
    fn told(self, paths: &mut Paths) -> Vec<Use> {
        let mut uses: Vec<Use> = Vec::new();
        for used in self {
            let used = used.numbered(paths);
            if !uses.last_mut().is_some_and(|last| last.joins(&used)) {
                uses.push(used);
            }
        }
        uses
    }
}

/// A use that takes in another one of its place.
trait Joins {
    /// Whether `more` is the same use of the same line, which it then takes in.
    fn joins(&mut self, more: &Use) -> bool;
}

impl Joins for Use {
    fn joins(&mut self, more: &Use) -> bool {
        let is_same =
            (self.path, self.line, self.how) == (more.path, more.line, more.how);
        if is_same {
            self.sure |= more.sure;
            self.called |= more.called;
        }
        is_same
    }
}

/// What one turn of a loop does with a call.
pub(crate) struct InTurn {
    /// Where the call ends in the code; none of one that has no such place of its own.
    pub(crate) ends: Option<u32>,
    /// The variables of the turn that it is given.
    pub(crate) given: Vec<u32>,
    /// Whether it is given what a turn before set.
    pub(crate) carried: bool,
}

/// The calls that one turn of a loop makes.
pub(crate) struct Turn(pub(crate) BTreeMap<Used, InTurn>);

impl Turn {
    /// They in the order in which they end, with the number of each path in `paths`.
    fn told(self, paths: &mut Paths) -> Vec<LoopCall> {
        let mut told: Vec<(Option<u32>, LoopCall)> = Vec::new();
        for (used, turn) in self.0 {
            let calls = used.numbered(paths);
            // The turn does the same with two of one place.
            if !told
                .last_mut()
                .is_some_and(|(_, last)| last.calls.joins(&calls))
            {
                let InTurn {
                    ends,
                    given,
                    carried,
                } = turn;
                let call = LoopCall {
                    calls,
                    given,
                    carried,
                };
                told.push((ends, call));
            }
        }
        told.sort_by_key(|(ends, _)| *ends);
        told.into_iter().map(|(_, call)| call).collect()
    }
}

/// What `kind` is in the facts; none for what is no item there.
fn kind_of(kind: DefKind) -> Option<Kind> {
    match kind {
        DefKind::Fn | DefKind::AssocFn => Some(Kind::Function),
        DefKind::Const { .. } | DefKind::AssocConst { .. } | DefKind::Static { .. } => {
            Some(Kind::Constant)
        }
        DefKind::Struct
        | DefKind::Enum
        | DefKind::Union
        | DefKind::TyAlias
        | DefKind::AssocTy => Some(Kind::Type),
        DefKind::Trait => Some(Kind::Trait),
        DefKind::Macro(_) => Some(Kind::Macro),
        _ => None,
    }
}

impl<'tcx> Reads<'tcx> for TyCtxt<'tcx> {
    fn leave_facts(self, flow: Option<Flow>) -> io::Result<()> {
        let mut uses: HashMap<LocalDefId, BTreeSet<Used>> = HashMap::new();
        let mut loops: HashMap<LocalDefId, Vec<Turn>> = HashMap::new();
        let mut standard: HashMap<LocalDefId, HashSet<DefId>> = HashMap::new();
        let mut parts: HashMap<LocalDefId, BTreeSet<Part>> = HashMap::new();
        for owner in self.hir_body_owners() {
            let Some(item) = self
                .item_of(owner)
                .filter(|item| !self.is_of_harness(*item))
            else {
                continue;
            };
            let mut body =
                Body::of(self, owner, Runs::Once, uses.entry(item).or_default());
            body.visit_body(self.hir_body_owned_by(owner));
            let beside = body.end();
            standard.entry(item).or_default().extend(beside.standard);
            parts.entry(item).or_default().extend(beside.parts);
            // A build without tests holds the same code, but for what tests alone run.
            if !self.sess.is_test_crate() {
                let mut walk = Loops {
                    tcx: self,
                    typeck: self.typeck(owner),
                    owner,
                    found: loops.entry(item).or_default(),
                };
                walk.visit_body(self.hir_body_owned_by(owner));
            }
        }
        self.hir_walk_toplevel_module(&mut Aliases {
            tcx: self,
            uses: &mut uses,
        });
        let written = self.written();
        let mut items = Vec::new();
        let mut paths = Paths::default();
        for id in self.hir_crate_items(()).definitions() {
            let Some(kind) = kind_of(self.def_kind(id)) else {
                continue;
            };
            if self.item_of(id) != Some(id) || self.is_of_harness(id) {
                continue;
            }
            let hir = self.local_def_id_to_hir_id(id);
            let name = self
                .opt_item_ident(id)
                .map_or_else(|| self.def_span(id), |name| name.span);
            let (file, line, _) = self.lines(name);
            let (first, last) = self.whole(hir);
            let place = (file, line);
            let given = written.handed.get(&place);
            let handed = self.is_run_by_others(id) || given.is_some();
            let says = given.cloned().unwrap_or_else(|| self.says(id));
            let (file, line) = place;
            let mut uses = uses.remove(&id).unwrap_or_default();
            self.held_by(id, line, &mut uses);
            let path = self.path_of(id.to_def_id());
            // A derive names its own type.
            uses.retain(|used| used.path != path);
            let mut parts = parts.remove(&id).unwrap_or_default();
            parts.retain(|part| part.of != path);
            items.push(Item {
                file,
                line,
                first: first.min(line),
                last: last.max(line),
                path: paths.number(path),
                place: self.place_of(id),
                kind,
                variants: self.variants_of(id),
                fields: self.fields_of(id),
                derives: self
                    .derived_by(id)
                    .into_iter()
                    .map(|of| paths.number(self.path_of(of)))
                    .collect(),
                public: self.local_visibility(id).is_public()
                    && !self.is_impl_of_trait(id),
                text: self.text_in(id.to_def_id()),
                says,
                handed,
                needs: self.needs(id),
                implements: self
                    .opt_associated_item(id.to_def_id())
                    .and_then(|item| item.trait_item_def_id())
                    .filter(|of| *of != id.to_def_id())
                    .map(|of| paths.number(self.path_of(of))),
                loops: loops
                    .remove(&id)
                    .unwrap_or_default()
                    .into_iter()
                    .map(|turn| turn.told(&mut paths))
                    .collect(),
                uses: uses.told(&mut paths),
                parts: parts
                    .into_iter()
                    .map(|part| part.numbered(&mut paths))
                    .collect(),
                standard: self.digest_of(standard.remove(&id).unwrap_or_default()),
            });
        }
        items.sort_unstable();
        let known = items
            .iter()
            .map(|item| (item.file.as_str(), item.line))
            .collect();
        let left_out = written.left_out(&known);
        let free = self.free_functions(&written);
        if env::var_os(REFUSES).is_some() {
            for (span, free) in &free {
                if let Some(says) = free.belongs(|held| held.is_value) {
                    self.dcx().span_err(*span, says);
                }
            }
        }
        let mut finds = written.finds;
        // What a test compares decides nothing.
        if !self.sess.is_test_crate() {
            finds.extend(self.words());
        }
        let facts = Facts {
            maker: co_facts::CODE.to_owned(),
            name: self.crate_name(LOCAL_CRATE).to_string(),
            compiler: self.sess.cfg_version.to_owned(),
            with_tests: self.sess.is_test_crate(),
            incremental: self.incremental(),
            opens: self.opens(&mut paths),
            shapes: match self.sess.is_test_crate() {
                true => Vec::new(),
                false => self.shapes(),
            },
            paths: paths.into(),
            left_out,
            off: written.off.into_iter().collect(),
            finds,
            free: free.into_iter().map(|(_, free)| free).collect(),
            runs: written.runs,
            values: written.values,
            files: written.files,
            items,
            flow,
        };
        let path = self.output_filenames(()).with_extension(ENDING);
        fs::write(path, facts.written()?)
    }

    fn incremental(self) -> Option<String> {
        self.sess.opts.incremental.as_ref()?;
        let id = self.stable_crate_id(LOCAL_CRATE).as_u64();
        // As the compiler names it in `rustc_incremental::persist::fs`, which shows it to nobody.
        Some(format!(
            "{}-{}",
            self.crate_name(LOCAL_CRATE),
            id.to_base_fixed_len(CASE_INSENSITIVE)
        ))
    }

    fn digest_of(self, items: HashSet<DefId>) -> u64 {
        let paths: BTreeSet<String> =
            items.into_iter().map(|id| self.path_of(id)).collect();
        let mut hasher = DefaultHasher::new();
        paths.hash(&mut hasher);
        hasher.finish()
    }

    fn path_of(self, id: DefId) -> String {
        let path = with_resolve_crate_name!(with_no_visible_paths!(
            with_no_trimmed_paths!(self.def_path_str(id))
        ));
        match self.def_kind(id) {
            // A function may have the same path.
            DefKind::Macro(_) => path + "!",
            _ => path,
        }
    }

    fn is_given(self, id: LocalDefId) -> bool {
        iter::successors(Some(id), |id| self.opt_local_parent(*id))
            .take_while(|id| self.is_typeck_child(id.to_def_id()))
            .any(|id| {
                self.def_kind(id) == DefKind::Closure
                    && !self.is_coroutine(id.to_def_id())
            })
    }

    fn item_of(self, id: LocalDefId) -> Option<LocalDefId> {
        let around = || iter::successors(Some(id), |id| self.opt_local_parent(*id));
        // What a derive adds belongs to its type, the types and functions inside of it too.
        let derived = around()
            .filter(|id| {
                matches!(self.def_kind(*id), DefKind::Impl { of_trait: true })
                    && self.is_automatically_derived(id.to_def_id())
            })
            .last();
        if let Some(derived) = derived {
            let of = self.type_of(derived).instantiate_identity().skip_norm_wip();
            return self.item_of(of.ty_adt_def()?.did().as_local()?);
        }
        // `const _` holds what macros add.
        let items = || {
            around().filter(|id| {
                let kind = self.def_kind(*id);
                let unnamed = matches!(kind, DefKind::Const { .. })
                    && self
                        .opt_item_name(id.to_def_id())
                        .is_none_or(|name| name.as_str() == "_");
                kind_of(kind).is_some() && !unnamed
            })
        };
        // What stands inside of a function is part of that one.
        let running = items()
            .filter(|id| self.hir_maybe_body_owned_by(*id).is_some())
            .last();
        running.or_else(|| items().next())
    }

    fn place_of(self, id: LocalDefId) -> String {
        let around = || {
            iter::successors(self.opt_local_parent(id), |id| self.opt_local_parent(*id))
        };
        let mut place = String::new();
        let modules: Vec<LocalDefId> = around()
            .filter(|id| self.def_kind(*id) == DefKind::Mod && !id.is_top_level_module())
            .collect();
        for module in modules.into_iter().rev() {
            place.push_str(self.item_name(module).as_str());
            place.push('/');
        }
        // As it is written, but for what a macro adds.
        let written = |span: Span, else_as: &dyn Fn() -> String| {
            let text = Some(span)
                .filter(|span| !span.from_expansion())
                .and_then(|span| self.sess.source_map().span_to_snippet(span).ok());
            let text: String = text.unwrap_or_else(else_as).split_whitespace().collect();
            match text
                .chars()
                .all(|letter| letter.is_alphanumeric() || letter == '_')
            {
                true => text,
                false => format!("`{text}`"),
            }
        };
        match self
            .opt_local_parent(id)
            .map(|above| (above, self.def_kind(above)))
        {
            Some((above, DefKind::Impl { .. })) => {
                let implements = self.hir_expect_item(above).expect_impl();
                let of = written(implements.self_ty.span, &|| {
                    with_no_trimmed_paths!(
                        self.type_of(above)
                            .instantiate_identity()
                            .skip_norm_wip()
                            .to_string()
                    )
                });
                place.push_str(&format!("impl#[{of}]"));
                if let Some(header) = implements.of_trait {
                    let of = written(header.trait_ref.path.span, &|| {
                        header
                            .trait_ref
                            .trait_def_id()
                            .map_or_else(String::new, |of| self.item_name(of).to_string())
                    });
                    place.push_str(&format!("[{of}]"));
                }
            }
            Some((above, DefKind::Trait)) => {
                place.push_str(&format!("{}#", self.item_name(above)))
            }
            _ => {}
        }
        let ends = match kind_of(self.def_kind(id)) {
            Some(Kind::Function) => "().",
            Some(Kind::Constant) => ".",
            Some(Kind::Macro) => "!",
            _ => "#",
        };
        format!("{place}{}{ends}", self.item_name(id))
    }

    fn whole(self, id: HirId) -> (u32, u32) {
        let (_, first, last) = self.lines(self.hir_span_with_body(id));
        // The comment and the attributes stand before the item's own text.
        (first.min(self.first_attribute(id).unwrap_or(first)), last)
    }

    fn first_attribute(self, id: HirId) -> Option<u32> {
        let (file, ..) = self.lines(self.hir_span(id));
        let spans = self
            .hir_attrs(id)
            .iter()
            .filter_map(|attribute| match attribute {
                Attribute::Parsed(AttributeKind::DocComment { span, .. }) => Some(*span),
                Attribute::Parsed(_) => None,
                // A macro may write the brackets around what it was given.
                Attribute::Tool(written) | Attribute::DeriveHelper(written) => {
                    match written.span.from_expansion() {
                        true => Some(written.path.span),
                        false => Some(written.span),
                    }
                }
            });
        let lines = spans
            .map(|span| self.lines(span))
            .filter(|(of, ..)| *of == file);
        lines.map(|(_, begins, _)| begins).min()
    }

    fn type_span(self, field: LocalDefId) -> Span {
        match self.hir_node_by_def_id(field) {
            Node::Field(field) => field.ty.span,
            _ => self.def_span(field),
        }
    }

    fn variants_of(self, id: LocalDefId) -> Vec<Variant> {
        if self.def_kind(id) != DefKind::Enum {
            return Vec::new();
        }
        let variants = self.adt_def(id).variants().iter();
        let own =
            variants.filter_map(|variant| Some((variant.def_id.as_local()?, variant)));
        own.map(|(id, variant)| {
            let line = self.lines(variant.ident(self).span).1;
            let hir = self.local_def_id_to_hir_id(id);
            let (first, last) = match self.hir_span(hir).from_expansion() {
                // The macro's text has the place of its call, but what it was given has its own.
                true => {
                    let fields = variant
                        .fields
                        .iter()
                        .filter_map(|field| field.did.as_local());
                    let ends = fields.map(|field| self.lines(self.type_span(field)).2);
                    (line, ends.max().unwrap_or(line).max(line))
                }
                false => self.whole(hir),
            };
            Variant {
                name: variant.name.to_string(),
                line,
                first: first.min(self.first_attribute(hir).unwrap_or(first)),
                last,
            }
        })
        .collect()
    }

    fn fields_of(self, id: LocalDefId) -> Vec<Field> {
        if !matches!(
            self.def_kind(id),
            DefKind::Struct | DefKind::Enum | DefKind::Union
        ) {
            return Vec::new();
        }
        let of = self.adt_def(id);
        let fields = of.variants().iter().flat_map(|variant| {
            let fields = variant.fields.iter();
            fields.filter_map(move |field| {
                Some(Field {
                    name: self.field_name(of, variant, field)?,
                    line: self.lines(field.ident(self).span).1,
                })
            })
        });
        fields.collect()
    }

    fn field_name(
        self,
        of: AdtDef<'tcx>,
        variant: &VariantDef,
        field: &FieldDef,
    ) -> Option<String> {
        // One of a tuple has a number.
        if variant.ctor_kind() == Some(CtorKind::Fn) {
            return None;
        }
        Some(match of.is_enum() {
            true => format!("{}::{}", variant.name, field.name),
            false => field.name.to_string(),
        })
    }

    fn derived_by(self, id: LocalDefId) -> Vec<DefId> {
        if !matches!(
            self.def_kind(id),
            DefKind::Struct | DefKind::Enum | DefKind::Union
        ) {
            return Vec::new();
        }
        let of = self.adt_def(id).did();
        let all = self.all_local_trait_impls(()).iter();
        let derived = all.filter(|(implemented, impls)| {
            !self.is_standard(**implemented)
                && impls.iter().any(|one| {
                    let on = self.type_of(*one).instantiate_identity().skip_norm_wip();
                    self.is_automatically_derived(one.to_def_id())
                        && on.ty_adt_def().is_some_and(|on| on.did() == of)
                })
        });
        derived.map(|(implemented, _)| *implemented).collect()
    }

    fn is_of_harness(self, id: LocalDefId) -> bool {
        matches!(
            self.def_span(id).ctxt().outer_expn_data().kind,
            ExpnKind::AstPass(AstPass::TestHarness)
        ) || matches!(
            self.def_kind(id),
            DefKind::Const { .. } | DefKind::Static { .. }
        ) && self
            .type_of(id)
            .instantiate_identity()
            .skip_norm_wip()
            .ty_adt_def()
            .is_some_and(|of| {
                self.crate_name(of.did().krate).as_str() == "test"
                    && self.item_name(of.did()).as_str() == "TestDescAndFn"
            })
    }

    fn is_run_by_others(self, id: LocalDefId) -> bool {
        let is_of_trait = self.trait_of_assoc(id.to_def_id()).is_some()
            || self
                .opt_associated_item(id.to_def_id())
                .is_some_and(|item| item.trait_item_def_id().is_some());
        is_of_trait || self.def_span(id).from_expansion()
    }

    fn needs(self, id: LocalDefId) -> Option<Condition> {
        let hir = self.local_def_id_to_hir_id(id);
        let around = iter::once(hir).chain(self.hir_parent_id_iter(hir));
        let needs: Vec<Condition> = around
            .filter_map(|id| find_attr!(self, id, CfgTrace(all) => all))
            .flatten()
            .map(|(cfg, _)| cfg.condition())
            .filter(Asks::asks_for_a_feature)
            .collect();
        (!needs.is_empty()).then_some(Condition::All(needs))
    }

    fn is_standard(self, id: DefId) -> bool {
        STANDARD.contains(&self.crate_name(id.krate).as_str())
    }

    fn lines(self, span: Span) -> (String, u32, u32) {
        self.sess.lines(span)
    }
}

/// Where code stands.
pub(crate) trait Lines {
    /// The file of `span`, its first line and its last.
    fn lines(&self, span: Span) -> (String, u32, u32);
}

impl Lines for Session {
    fn lines(&self, span: Span) -> (String, u32, u32) {
        let span = span.source_callsite();
        let map = self.source_map();
        let (begins, ends) = (
            map.lookup_char_pos(span.lo()),
            map.lookup_char_pos(span.hi()),
        );
        let line = |line: usize| u32::try_from(line).unwrap_or(u32::MAX);
        let file = begins.file.name.prefer_local_unconditionally().to_string();
        (file, line(begins.line), line(ends.line))
    }
}

/// The condition of a `cfg` attribute, as the compiler reads it.
trait Conditioned {
    /// It as a fact.
    fn condition(&self) -> Condition;
}

impl Conditioned for CfgEntry {
    fn condition(&self) -> Condition {
        let each = |parts: &[CfgEntry]| parts.iter().map(Self::condition).collect();
        match self {
            CfgEntry::All(parts, _) => Condition::All(each(parts)),
            CfgEntry::Any(parts, _) => Condition::Any(each(parts)),
            CfgEntry::NameValue { name, value, .. } => match (name.as_str(), value) {
                ("feature", Some(value)) => Condition::Feature(value.to_string()),
                ("test", None) => Condition::Test,
                _ => Condition::Other,
            },
            _ => Condition::Other,
        }
    }
}

/// A condition as a fact.
trait Asks {
    /// Whether it names a feature that has to be on.
    fn asks_for_a_feature(&self) -> bool;
}

impl Asks for Condition {
    fn asks_for_a_feature(&self) -> bool {
        match self {
            Condition::All(parts) | Condition::Any(parts) => {
                parts.iter().any(Asks::asks_for_a_feature)
            }
            Condition::Feature(_) => true,
            Condition::Test | Condition::Other => false,
        }
    }
}

/// The types that an item names in its head.
pub(crate) trait Heads<'tcx> {
    /// Adds the types in the signature, the fields or the value of `id`, whose name stands on `line`.
    fn held_by(self, id: LocalDefId, line: u32, uses: &mut BTreeSet<Used>);

    /// The types in `of` that a crate beside the standard library defines.
    fn named_in(self, of: Ty<'tcx>) -> Vec<DefId>;
}

impl<'tcx> Heads<'tcx> for TyCtxt<'tcx> {
    fn held_by(self, id: LocalDefId, line: u32, uses: &mut BTreeSet<Used>) {
        let mut types = Vec::new();
        match self.def_kind(id) {
            DefKind::Fn | DefKind::AssocFn => {
                let signature = self.fn_sig(id).instantiate_identity().skip_norm_wip();
                let signature = signature.skip_binder();
                types.extend(signature.inputs_and_output.iter().map(|of| (of, line)));
            }
            DefKind::Struct | DefKind::Enum | DefKind::Union => {
                for field in self.adt_def(id).all_fields() {
                    let of = self
                        .type_of(field.did)
                        .instantiate_identity()
                        .skip_norm_wip();
                    let written = field.did.as_local().map_or_else(
                        || self.def_span(field.did),
                        |field| self.type_span(field),
                    );
                    types.push((of, self.lines(written).1));
                }
            }
            // A trait's own may name no type.
            DefKind::AssocTy if !self.defaultness(id).has_value() => {}
            DefKind::TyAlias
            | DefKind::AssocTy
            | DefKind::Const { .. }
            | DefKind::Static { .. }
            | DefKind::AssocConst { .. } => {
                types.push((
                    self.type_of(id).instantiate_identity().skip_norm_wip(),
                    line,
                ));
            }
            _ => {}
        }
        // The traits that it asks of what it is generic over, and the one that it is a part of the `impl` of.
        let asked = self.clauses_of(id).clauses.iter();
        let mut traits: Vec<DefId> = asked
            .filter_map(|(clause, _)| {
                clause.as_trait_clause().map(|asked| asked.def_id())
            })
            .collect();
        let implements = self
            .opt_associated_item(id.to_def_id())
            .and_then(|item| item.trait_item_def_id());
        traits.extend(implements.and_then(|of| self.trait_of_assoc(of)));
        uses.extend(
            traits
                .into_iter()
                .filter(|of| !self.is_standard(*of))
                .map(|of| Used {
                    path: self.path_of(of),
                    line,
                    how: How::Held,
                    sure: true,
                    called: false,
                }),
        );
        for (of, line) in types {
            uses.extend(self.named_in(of).into_iter().map(|of| Used {
                path: self.path_of(of),
                line,
                how: How::Held,
                sure: true,
                called: false,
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

/// The other names of types that the code writes: the compiler puts the type itself in their place.
struct Aliases<'a, 'tcx> {
    tcx: TyCtxt<'tcx>,
    uses: &'a mut HashMap<LocalDefId, BTreeSet<Used>>,
}

impl<'tcx> Visitor<'tcx> for Aliases<'_, 'tcx> {
    type NestedFilter = nested_filter::All;

    fn maybe_tcx(&mut self) -> TyCtxt<'tcx> {
        self.tcx
    }

    fn visit_path(&mut self, path: &Path<'tcx>, id: HirId) {
        if let Res::Def(DefKind::TyAlias, of) = path.res
            && !self.tcx.is_standard(of)
            && let Some(item) = self.tcx.item_of(id.owner.def_id)
        {
            self.uses.entry(item).or_default().insert(Used {
                path: self.tcx.path_of(of),
                line: self.tcx.lines(path.span).1,
                how: How::Held,
                sure: true,
                called: false,
            });
        }
        intravisit::walk_path(self, path);
    }
}

/// How often a piece of code runs.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Runs {
    /// As often as the item it belongs to.
    Once,
    /// For each item of a loop: what a loop inside it runs is that loop's, and what it starts to run beside it runs apart.
    ForEach,
}

/// A piece of code being read.
pub(crate) struct Body<'b, 'tcx> {
    runs: Runs,
    tcx: TyCtxt<'tcx>,
    typeck: &'tcx TypeckResults<'tcx>,
    env: TypingEnv<'tcx>,
    /// The expansions whose macros it took in.
    expanded: HashSet<ExpnId>,
    /// The types of its values, each with the first line that holds one.
    held: BTreeMap<String, u32>,
    /// Whether a run may pass over what is being read.
    maybe: bool,
    /// Whether a run may have left before what is being read.
    left: bool,
    uses: &'b mut BTreeSet<Used>,
    beside: Beside,
}

impl<'b, 'tcx> Body<'b, 'tcx> {
    /// A piece of what `owner` holds, which has to be walked.
    pub(crate) fn of(
        tcx: TyCtxt<'tcx>,
        owner: LocalDefId,
        runs: Runs,
        uses: &'b mut BTreeSet<Used>,
    ) -> Self {
        Body {
            runs,
            tcx,
            typeck: tcx.typeck(owner),
            env: TypingEnv::post_analysis(tcx, owner),
            expanded: HashSet::new(),
            held: BTreeMap::new(),
            maybe: tcx.is_given(owner),
            left: false,
            uses,
            beside: Beside {
                standard: HashSet::new(),
                parts: BTreeSet::new(),
            },
        }
    }

    /// Reads by `walk` what a run may pass over.
    fn perhaps(&mut self, walk: impl FnOnce(&mut Self)) {
        let before = mem::replace(&mut self.maybe, true);
        walk(self);
        self.maybe = before;
    }

    /// Walks through the parts of `expr`.
    fn walk(&mut self, expr: &'tcx Expr<'tcx>) {
        match &expr.kind {
            ExprKind::If(on, then, other) => {
                self.visit_expr(on);
                self.perhaps(|own| {
                    own.visit_expr(then);
                    other.iter().for_each(|other| own.visit_expr(other));
                });
            }
            ExprKind::Match(on, arms, MatchSource::Normal | MatchSource::Postfix) => {
                self.visit_expr(on);
                self.perhaps(|own| arms.iter().for_each(|arm| own.visit_arm(arm)));
            }
            // It leaves with an error, which it turns into the function's own.
            ExprKind::Match(on, arms, MatchSource::TryDesugar(_)) => {
                self.visit_expr(on);
                if self.runs == Runs::Once {
                    self.perhaps(|own| arms.iter().for_each(|arm| own.visit_arm(arm)));
                }
            }
            ExprKind::Binary(by, left, right)
                if matches!(by.node, BinOpKind::And | BinOpKind::Or) =>
            {
                self.visit_expr(left);
                self.perhaps(|own| own.visit_expr(right));
            }
            ExprKind::Loop(..) => self.perhaps(|own| intravisit::walk_expr(own, expr)),
            _ => {
                intravisit::walk_expr(self, expr);
                self.left |= expr.leaves();
            }
        }
    }

    /// Takes in the types of its values, and gives what it names beside its uses.
    pub(crate) fn end(self) -> Beside {
        self.uses
            .extend(self.held.into_iter().map(|(path, line)| Used {
                path,
                line,
                how: How::Held,
                sure: true,
                called: false,
            }));
        self.beside
    }

    /// Takes in that the code at `span` names the variant or the field `name` of `of`.
    fn part(&mut self, of: DefId, name: String, span: Span) {
        if !self.tcx.is_standard(of) {
            self.beside.parts.insert(Part {
                of: self.tcx.path_of(of),
                name,
                line: self.tcx.lines(span).1,
            });
        }
    }

    /// Takes in a use of the variant `id`, which is one of its enum too.
    fn variant(&mut self, id: DefId, span: Span) {
        let of = self.tcx.parent(id);
        self.add(of, span, How::Named);
        self.part(of, self.tcx.item_name(id).to_string(), span);
    }

    /// Takes in the field `number` of `variant` of `of`.
    fn field(
        &mut self,
        (of, variant): (AdtDef<'tcx>, &VariantDef),
        number: FieldIdx,
        span: Span,
    ) {
        let field = variant.fields.get(number);
        let name = field.and_then(|field| self.tcx.field_name(of, variant, field));
        if let Some(name) = name {
            self.part(of.did(), name, span);
        }
    }

    /// Takes in the `fields` that stand in the braces behind `path`, each by its id and place, where a value of `of` is made or
    /// taken apart.
    fn fields(
        &mut self,
        (of, path): (Ty<'tcx>, Res),
        fields: impl IntoIterator<Item = (HirId, Span)>,
    ) {
        let Some(of) = of.ty_adt_def() else {
            return;
        };
        let variant = of.variant_of_res(path);
        for (id, span) in fields {
            if let Some(number) = self.typeck.opt_field_index(id) {
                self.field((of, variant), number, span);
            }
        }
    }

    fn add(&mut self, id: DefId, span: Span, how: How) {
        let Some(item) = id.as_local().map_or(Some(id), |own| {
            self.tcx.item_of(own).map(LocalDefId::to_def_id)
        }) else {
            return;
        };
        // A closure or a `static` inside of a function, as `tracing` writes one, does not run that function.
        let runs =
            |id: DefId| matches!(self.tcx.def_kind(id), DefKind::Fn | DefKind::AssocFn);
        let is_run = runs(id);
        if runs(item) && !is_run {
            return;
        }
        let id = item;
        let is_standard = self.tcx.is_standard(id);
        if is_standard {
            self.beside.standard.insert(id);
        }
        let path = self.tcx.path_of(id);
        if !is_standard || TOLD.contains(&path.as_str()) {
            self.uses.insert(Used {
                path,
                line: self.tcx.lines(span).1,
                how,
                sure: !self.maybe && !self.left,
                called: how != How::Held && is_run,
            });
        }
    }

    fn hold(&mut self, of: Ty<'tcx>, span: Span) {
        let types = of.walk().filter_map(|part| part.as_type()?.ty_adt_def());
        let types = types.map(|of| of.did());
        self.beside
            .standard
            .extend(types.filter(|of| self.tcx.is_standard(*of)));
        for of in self.tcx.named_in(of) {
            let line = self.tcx.lines(span).1;
            let first = self.held.entry(self.tcx.path_of(of)).or_insert(line);
            *first = line.min(*first);
        }
    }

    /// Takes in the macros that made the code at `span`.
    fn expand(&mut self, span: Span) {
        let mut at = span;
        while at.from_expansion() && self.expanded.insert(at.ctxt().outer_expn()) {
            let made = at.ctxt().outer_expn_data();
            if let Some(by) = made.macro_def_id {
                self.add(by, span, How::Named);
            }
            at = made.call_site;
        }
    }

    /// Takes in what a path leads to.
    fn name(&mut self, res: Res, id: HirId, span: Span) {
        match res {
            Res::Def(DefKind::Fn | DefKind::AssocFn, _) => {
                // The type of a function's name holds what it is generic over, that of a call too which the compiler adds.
                if let ty::FnDef(of, args) = self.typeck.node_type(id).kind() {
                    self.call(
                        *of,
                        self.tcx.instantiate_bound_regions_with_erased(*args),
                        span,
                    );
                }
            }
            Res::Def(DefKind::AssocConst { .. }, of) => {
                self.call(of, self.typeck.node_args(id), span);
            }
            Res::Def(DefKind::Const { .. } | DefKind::Static { .. }, of) => {
                self.add(of, span, How::Named)
            }
            Res::Def(DefKind::Ctor(..), of) => {
                // A constructor stands below its type, that of a variant below the variant.
                let of = self.tcx.parent(of);
                match self.tcx.def_kind(of) {
                    DefKind::Variant => self.variant(of, span),
                    _ => self.add(of, span, How::Named),
                }
            }
            Res::Def(DefKind::Variant, of) => self.variant(of, span),
            Res::Def(DefKind::Struct | DefKind::Union, of) => {
                self.add(of, span, How::Named)
            }
            _ => {}
        }
    }

    /// Takes in a use of the function or constant `of`, generic over `args`.
    fn call(&mut self, of: DefId, args: GenericArgs<'tcx>, span: Span) {
        if let Some(of) = self.tcx.trait_of_assoc(of) {
            self.add(of, span, How::Held);
        }
        let args = self.tcx.erase_and_anonymize_regions(args);
        let instance = Instance::try_resolve(self.tcx, self.env, of, args)
            .ok()
            .flatten();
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
        (id, args): (DefId, GenericArgs<'tcx>),
        span: Span,
        seen: &mut HashSet<TraitRef<'tcx>>,
    ) {
        let asked = self.tcx.clauses_of(id).instantiate(self.tcx, args);
        for clause in asked.clauses {
            let Some(asked) = clause
                .skip_norm_wip()
                .as_trait_clause()
                .and_then(|asked| asked.no_bound_vars())
            else {
                continue;
            };
            let asked = self.tcx.erase_and_anonymize_regions(asked.trait_ref);
            // A type of no crate of ours runs nothing of ours.
            if asked
                .args
                .types()
                .all(|of| self.tcx.named_in(of).is_empty())
            {
                continue;
            }
            let Ok(asked) = self.tcx.try_normalize_erasing_regions(
                self.env,
                ty::Unnormalized::new_wip(asked),
            ) else {
                continue;
            };
            let Ok(ImplSource::UserDefined(found)) = self
                .tcx
                .codegen_select_candidate(self.env.as_query_input(asked))
            else {
                continue;
            };
            if !seen.insert(asked) || self.tcx.is_automatically_derived(found.impl_def_id)
            {
                continue;
            }
            if self.tcx.is_standard(found.impl_def_id) {
                // As `&T` does by `T`, and `Vec<T>` by each `T` in it.
                self.handed((found.impl_def_id, found.args), span, seen);
                continue;
            }
            for item in self
                .tcx
                .associated_items(found.impl_def_id)
                .in_definition_order()
            {
                if item.is_fn() {
                    self.add(item.def_id, span, How::Through);
                }
            }
        }
    }
}

impl<'tcx> Visitor<'tcx> for Body<'_, 'tcx> {
    fn visit_nested_body(&mut self, id: BodyId) {
        // A closure of an item is read by itself. A constant has types of its own.
        let owner = self.tcx.hir_body_owner_def_id(id);
        if self.runs == Runs::ForEach && self.tcx.def_kind(owner) == DefKind::Closure {
            self.visit_body(self.tcx.hir_body(id));
        }
    }

    fn visit_expr(&mut self, expr: &'tcx Expr<'tcx>) {
        if self.runs == Runs::ForEach {
            if expr.waits() {
                return;
            }
            if let Some(each) = expr.each_item(self.typeck, self.tcx) {
                return self.visit_expr(each.over);
            }
        }
        let of = self.typeck.expr_ty(expr);
        self.hold(of, expr.span);
        self.expand(expr.span);
        let mut from = of;
        for adjusted in self.typeck.expr_adjustments(expr) {
            if let Adjust::Deref(DerefAdjustKind::Overloaded(by)) = &adjusted.kind {
                let args = self.tcx.mk_args(&[from.into()]);
                self.call(by.method_call(self.tcx), args, expr.span);
            }
            from = adjusted.target;
        }
        match &expr.kind {
            ExprKind::Path(path) => self.name(
                self.typeck.qpath_res(path, expr.hir_id),
                expr.hir_id,
                expr.span,
            ),
            ExprKind::Struct(path, fields, _) => {
                let res = self.typeck.qpath_res(path, expr.hir_id);
                self.name(res, expr.hir_id, expr.span);
                let fields = fields.iter().map(|one| (one.hir_id, one.ident.span));
                self.fields((of, res), fields);
            }
            ExprKind::Field(on, name) => {
                let on = self.typeck.expr_ty_adjusted(on).ty_adt_def();
                if let Some(on) = on.filter(|on| !on.is_enum())
                    && let Some(number) = self.typeck.opt_field_index(expr.hir_id)
                {
                    self.field((on, on.non_enum_variant()), number, name.span);
                }
            }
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
        match (self.runs, expr.starts_beside(self.typeck, self.tcx)) {
            (Runs::ForEach, Some(on)) => {
                on.into_iter().for_each(|on| self.visit_expr(on))
            }
            _ => self.walk(expr),
        }
    }

    fn visit_pat(&mut self, pat: &'tcx Pat<'tcx>) {
        if let PatKind::Struct(path, ..) | PatKind::TupleStruct(path, ..) = &pat.kind {
            let res = self.typeck.qpath_res(path, pat.hir_id);
            self.name(res, pat.hir_id, pat.span);
            if let PatKind::Struct(_, fields, _) = &pat.kind {
                let fields = fields.iter().map(|one| (one.hir_id, one.ident.span));
                self.fields((self.typeck.pat_ty(pat), res), fields);
            }
        }
        intravisit::walk_pat(self, pat);
    }

    fn visit_pat_expr(&mut self, pat: &'tcx PatExpr<'tcx>) {
        if let PatExprKind::Path(path) = &pat.kind {
            self.name(
                self.typeck.qpath_res(path, pat.hir_id),
                pat.hir_id,
                pat.span,
            );
        }
        intravisit::walk_pat_expr(self, pat);
    }
}
