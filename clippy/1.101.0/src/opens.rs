//! Where a person or another program starts a function of the crate, as the code itself shows it.

use std::collections::{
    BTreeMap,
    BTreeSet,
};

use co_facts::{
    Opened,
    Opens,
    Paths,
};
use rustc_ast::ast::LitKind;
use rustc_hir::{
    Expr,
    ExprKind,
    Node,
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
use rustc_lexer::TokenKind;
use rustc_middle::ty::{
    self,
    TyCtxt,
    TypeckResults,
};
use rustc_span::{
    ExpnKind,
    MacroKind,
};

use crate::{
    facts::Reads as _,
    says::{
        Textual as _,
        Tokens as _,
    },
};

/// The functions that take another one and run it later, by their crate.
const TAKES: [(Opened, &str, &[&str]); 7] = [
    (
        Opened::Route,
        "axum",
        &[
            "any",
            "connect",
            "delete",
            "fallback",
            "from_fn",
            "from_fn_with_state",
            "get",
            "head",
            "on",
            "options",
            "patch",
            "post",
            "put",
            "trace",
        ],
    ),
    (Opened::Route, "actix_web", &["default_service", "to"]),
    (Opened::Route, "jsonrpsee", REGISTERS),
    (Opened::Route, "jsonrpsee_core", REGISTERS),
    (Opened::Route, "jsonrpsee_server", REGISTERS),
    (
        Opened::Task,
        "tokio",
        &["spawn", "spawn_blocking", "spawn_local", "spawn_on"],
    ),
    (Opened::Task, "std", &["spawn"]),
];
/// Those of a jsonrpsee module, whose first argument is the method's name.
const REGISTERS: &[&str] = &[
    "register_async_method",
    "register_blocking_method",
    "register_method",
    "register_subscription",
];
/// The names of axum's functions that are no method of HTTP.
const NO_METHOD: [&str; 5] = ["any", "fallback", "from_fn", "from_fn_with_state", "on"];
/// The macros by which actix-web and its like hand a path to the function below.
const METHODS: [&str; 10] = [
    "connect", "delete", "get", "head", "options", "patch", "post", "put", "route",
    "trace",
];
/// The crates that hold clap's builder.
const CLAP: [&str; 2] = ["clap", "clap_builder"];

/// What a crate opens.
pub(crate) trait Opening<'tcx> {
    /// Each place that starts one of its functions, or one that it is given.
    fn opens(self, paths: &mut Paths) -> Vec<Opens>;

    /// The text that the constant `id` holds, where it is one.
    fn text_in(self, id: DefId) -> Option<String>;

    /// Whether `id` stands in an `impl` of a trait.
    fn is_impl_of_trait(self, id: LocalDefId) -> bool;

    /// The macros that stand above an item as attributes.
    fn attributes(self) -> BTreeSet<Above>;

    /// How the function `id` is opened by itself, by the block or the trait around it, or by one of the macros `above`.
    fn opened(self, id: LocalDefId, above: &[&Above]) -> Option<Open>;
}

/// A macro above an item.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Above {
    file: String,
    line: u32,
    /// Its name.
    name: String,
    /// It as it is written.
    text: String,
}

impl Above {
    /// Its first text.
    fn first_text(&self) -> Option<String> {
        self.text_after(|_| true)
    }

    /// The first text behind a word that `is` it.
    fn text_after(&self, is: impl Fn(&str) -> bool) -> Option<String> {
        let mut word = "";
        for (kind, text) in self.text.tokens() {
            match kind {
                TokenKind::Ident => word = text,
                TokenKind::Literal { kind, .. } if kind.is_text() && is(word) => {
                    return Some(text.trim_matches('"').to_owned())
                }
                _ => {}
            }
        }
        None
    }

    /// The first word in its brackets.
    fn first_word(&self) -> Option<&str> {
        let (_, given) = self.text.split_once('(')?;
        let word = given.trim_start();
        word.split(|letter: char| !letter.is_alphanumeric() && letter != '_')
            .next()
    }

    /// The method and the path that it gives to the function below.
    fn route(&self) -> Option<Open> {
        let (method, path) = match self.name.as_str() {
            "path" => (self.first_word()?, self.text_after(|word| word == "path")?),
            name if METHODS.contains(&name) => (name, self.first_text()?),
            _ => return None,
        };
        let name = match method {
            "route" => path.clone(),
            _ => format!("{} {path}", method.to_uppercase()),
        };
        Some(Open {
            to: Opened::Route,
            name: Some(name),
            path: Some(path),
        })
    }
}

/// How a function is opened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Open {
    to: Opened,
    name: Option<String>,
    path: Option<String>,
}

impl<'tcx> Opening<'tcx> for TyCtxt<'tcx> {
    fn opens(self, paths: &mut Paths) -> Vec<Opens> {
        let mut found: Vec<(Vec<DefId>, Open)> = Vec::new();
        let above = self.attributes();
        // An attribute stands above the first item that begins behind it.
        let mut below: BTreeMap<(String, u32), Vec<&Above>> = BTreeMap::new();
        let places = self.hir_crate_items(()).definitions().filter_map(|id| {
            let is_item = matches!(
                self.def_kind(id),
                DefKind::Fn | DefKind::AssocFn | DefKind::Impl { .. } | DefKind::Trait
            );
            let span = self.def_span(id);
            let own = is_item
                && !matches!(
                    span.ctxt().outer_expn_data().kind,
                    ExpnKind::Macro(MacroKind::Attr | MacroKind::Derive, _)
                );
            let (file, line, _) = self.lines(span);
            own.then_some((file, line))
        });
        let places: BTreeSet<(String, u32)> = places.collect();
        for one in &above {
            let first = places.range((one.file.clone(), one.line)..).next();
            if let Some(place) = first.filter(|(file, _)| *file == one.file) {
                below.entry(place.clone()).or_default().push(one);
            }
        }
        for id in self.hir_crate_items(()).definitions() {
            if !matches!(self.def_kind(id), DefKind::Fn | DefKind::AssocFn) {
                continue;
            }
            let (file, line, _) = self.lines(self.def_span(id));
            let own = below.get(&(file, line)).map_or(&[][..], Vec::as_slice);
            let around = self
                .opt_local_parent(id)
                .filter(|around| matches!(self.def_kind(*around), DefKind::Impl { .. }));
            let around = around.and_then(|around| {
                let (file, line, _) = self.lines(self.def_span(around));
                below.get(&(file, line))
            });
            let is_public =
                self.local_visibility(id).is_public() && !self.is_impl_of_trait(id);
            let exports = around.filter(|_| is_public).into_iter().flatten();
            let exports = exports
                .filter(|above| above.name == "wasm_bindgen")
                .copied();
            let above: Vec<&Above> = own.iter().copied().chain(exports).collect();
            if let Some(open) = self.opened(id, &above) {
                found.push((vec![id.to_def_id()], open));
            }
        }
        for owner in self.hir_body_owners() {
            if let Some(item) = self.item_of(owner) {
                let mut body = Hands {
                    tcx: self,
                    typeck: self.typeck(owner),
                    item,
                    found: &mut found,
                };
                body.visit_body(self.hir_body_owned_by(owner));
            }
        }
        let opens = found.into_iter().map(|(by, open)| Opens {
            by: by
                .into_iter()
                .map(|id| paths.number(self.path_of(id)))
                .collect(),
            to: open.to,
            name: open.name,
            path: open.path,
        });
        opens.collect()
    }

    fn text_in(self, id: DefId) -> Option<String> {
        let is_constant = matches!(
            self.def_kind(id),
            DefKind::Const { .. } | DefKind::AssocConst { .. }
        );
        if !is_constant {
            return None;
        }
        // Its value waits for the types of what stands around, but a text that is written there does not.
        if self.generics_of(id).requires_monomorphization(self) {
            let body = self.hir_maybe_body_owned_by(id.as_local()?)?;
            return match body.value.kind {
                ExprKind::Lit(lit) => match lit.node {
                    LitKind::Str(text, _) => Some(text.to_string()),
                    _ => None,
                },
                _ => None,
            };
        }
        let of = self.type_of(id).instantiate_identity().skip_norm_wip();
        let is_text = matches!(of.kind(), ty::Ref(_, of, _) if of.is_str());
        let value = is_text.then(|| self.const_eval_poly(id).ok())??;
        let bytes = value.try_get_slice_bytes_for_diagnostics(self)?;
        String::from_utf8(bytes.to_vec()).ok()
    }

    fn is_impl_of_trait(self, id: LocalDefId) -> bool {
        self.opt_local_parent(id).is_some_and(|around| {
            matches!(self.def_kind(around), DefKind::Impl { of_trait: true })
        })
    }

    fn attributes(self) -> BTreeSet<Above> {
        let mut above = BTreeSet::new();
        for id in self.hir_crate_items(()).definitions() {
            let mut span = self.def_span(id);
            while span.from_expansion() {
                let made = span.ctxt().outer_expn_data();
                if let ExpnKind::Macro(MacroKind::Attr, name) = made.kind
                    && let Ok(text) =
                        self.sess.source_map().span_to_snippet(made.call_site)
                {
                    let (file, line, _) = self.lines(made.call_site);
                    // It is written with the path that the code uses.
                    let name = name.as_str().rsplit("::").next().unwrap_or_default();
                    above.insert(Above {
                        file,
                        line,
                        name: name.to_owned(),
                        text,
                    });
                }
                span = made.call_site;
            }
        }
        above
    }

    fn opened(self, id: LocalDefId, above: &[&Above]) -> Option<Open> {
        if let Some(route) = above.iter().find_map(|above| above.route()) {
            return Some(route);
        }
        let around = self.opt_local_parent(id);
        let is_foreign =
            around.is_some_and(|around| self.def_kind(around) == DefKind::ForeignMod);
        let exported = self.codegen_fn_attrs(id).contains_extern_indicator()
            || self.fn_sig(id).skip_binder().abi() != rustc_abi::ExternAbi::Rust;
        let export = above.iter().any(|above| above.name == "wasm_bindgen");
        if !is_foreign && (exported || export) {
            return Some(Open {
                to: Opened::Export,
                name: None,
                path: None,
            });
        }
        // A server of jsonrpsee or tonic: the trait that a macro or a build script makes of a remote interface.
        let item = self
            .opt_associated_item(id.to_def_id())?
            .trait_item_def_id()?;
        let of = self.trait_of_assoc(item)?;
        if of.is_local() && around.is_some_and(|around| around.to_def_id() == of) {
            return None;
        }
        let made = self.expn_that_defined(of).expn_data();
        let by_macro = matches!(
            made.kind,
            ExpnKind::Macro(MacroKind::Attr, name) if name.as_str().ends_with("rpc")
        );
        let module = self.opt_item_name(self.parent(of));
        let is_server =
            by_macro || module.is_some_and(|module| module.as_str().ends_with("_server"));
        is_server.then(|| Open {
            to: Opened::Route,
            name: Some(format!("{}::{}", self.item_name(of), self.item_name(id))),
            path: None,
        })
    }
}

/// Reads what the code hands to a server, starts beside itself or gives to clap.
struct Hands<'a, 'tcx> {
    tcx: TyCtxt<'tcx>,
    typeck: &'tcx TypeckResults<'tcx>,
    /// The function that it reads.
    item: LocalDefId,
    found: &'a mut Vec<(Vec<DefId>, Open)>,
}

/// What an argument hands on.
enum Handed {
    /// A function, by its name or by a call of it.
    Function(DefId),
    /// Code that stands there.
    Closure,
}

impl<'tcx> Hands<'_, 'tcx> {
    /// The function that `called` names.
    fn function(&self, called: &'tcx Expr<'tcx>) -> Option<DefId> {
        match &called.kind {
            ExprKind::Path(path) => match self.typeck.qpath_res(path, called.hir_id) {
                Res::Def(DefKind::Fn | DefKind::AssocFn, id) => Some(id),
                _ => None,
            },
            _ => None,
        }
    }

    fn handed(&self, given: &'tcx Expr<'tcx>) -> Option<Handed> {
        match &given.kind {
            ExprKind::Closure(_) => Some(Handed::Closure),
            ExprKind::Call(called, _) => self.function(called).map(Handed::Function),
            ExprKind::MethodCall(..) => self
                .typeck
                .type_dependent_def_id(given.hir_id)
                .map(Handed::Function),
            ExprKind::Path(_) => self.function(given).map(Handed::Function),
            ExprKind::AddrOf(_, _, inner) | ExprKind::DropTemps(inner) => {
                self.handed(inner)
            }
            ExprKind::Block(block, _) => self.handed(block.expr?),
            _ => None,
        }
    }

    /// The text that `expr` gives, or it as it is written where that is not known.
    fn text(&self, expr: &'tcx Expr<'tcx>) -> Option<String> {
        let written = || self.tcx.sess.source_map().span_to_snippet(expr.span).ok();
        self.value(expr).or_else(written)
    }

    /// The text that `expr` gives, where the compiler knows it.
    fn value(&self, expr: &'tcx Expr<'tcx>) -> Option<String> {
        match &expr.kind {
            ExprKind::Lit(lit) => match lit.node {
                LitKind::Str(text, _) => Some(text.to_string()),
                _ => None,
            },
            ExprKind::Path(path) => match self.typeck.qpath_res(path, expr.hir_id) {
                Res::Def(DefKind::Const { .. } | DefKind::AssocConst { .. }, id) => {
                    self.tcx.text_in(id)
                }
                _ => None,
            },
            ExprKind::AddrOf(_, _, inner) => self.value(inner),
            _ => None,
        }
    }

    /// The path that the nearest `route` around `expr` gives before it.
    fn path_around(&self, expr: &'tcx Expr<'tcx>) -> Option<String> {
        let mut inner = expr.hir_id;
        for (id, around) in self.tcx.hir_parent_iter(expr.hir_id) {
            let Node::Expr(around) = around else {
                return None;
            };
            if let ExprKind::MethodCall(name, _, [first, rest @ ..], _) = &around.kind
                && name.ident.as_str() == "route"
            {
                if rest.iter().any(|given| given.hir_id == inner) {
                    return self.text(first);
                }
                if first.hir_id == inner {
                    return None;
                }
            }
            inner = id;
        }
        None
    }

    /// Takes in the call `expr` of the function `id`.
    fn call(&mut self, expr: &'tcx Expr<'tcx>, id: DefId, given: &'tcx [Expr<'tcx>]) {
        let (of, name) = (self.tcx.crate_name(id.krate), self.tcx.item_name(id));
        let (of, name) = (of.as_str(), name.as_str());
        if CLAP.contains(&of) && name == "new" && self.tcx.is_of(id, "Arg") {
            let path = given.first().and_then(|first| self.value(first));
            let open = Open {
                to: Opened::Option,
                name: None,
                path,
            };
            return self.found.push((vec![self.item.to_def_id()], open));
        }
        let Some((to, _, _)) = TAKES
            .iter()
            .find(|(_, takes, names)| *takes == of && names.contains(&name))
        else {
            return;
        };
        let handed = given.iter().rev().filter_map(|given| self.handed(given));
        let (mut by, mut closure) = (Vec::new(), false);
        for one in handed {
            match one {
                Handed::Function(id) => by.push(id),
                Handed::Closure => closure = true,
            }
        }
        by.extend(closure.then_some(self.item.to_def_id()));
        if by.is_empty() {
            return;
        }
        let path = match (*to, of) {
            (Opened::Route, "axum" | "actix_web") => self.path_around(expr),
            (Opened::Route, _) => given.first().and_then(|first| self.text(first)),
            _ => None,
        };
        let is_method = of == "axum" && !NO_METHOD.contains(&name);
        let shown = path.as_ref().map(|path| match is_method {
            true => format!("{} {path}", name.to_uppercase()),
            false => path.clone(),
        });
        let open = Open {
            to: *to,
            name: shown,
            path,
        };
        self.found.push((by, open));
    }
}

impl<'tcx> Visitor<'tcx> for Hands<'_, 'tcx> {
    fn visit_expr(&mut self, expr: &'tcx Expr<'tcx>) {
        let called = match &expr.kind {
            ExprKind::Call(called, given) => self.function(called).map(|id| (id, *given)),
            ExprKind::MethodCall(_, _, given, _) => {
                let id = self.typeck.type_dependent_def_id(expr.hir_id);
                id.map(|id| (id, *given))
            }
            _ => None,
        };
        if let Some((id, given)) = called {
            self.call(expr, id, given);
        }
        intravisit::walk_expr(self, expr);
    }
}

/// The type that a function belongs to.
trait Belongs {
    /// Whether `id` stands in an `impl` of the type `name`.
    fn is_of(self, id: DefId, name: &str) -> bool;
}

impl Belongs for TyCtxt<'_> {
    fn is_of(self, id: DefId, name: &str) -> bool {
        self.inherent_impl_of_assoc(id).is_some_and(|around| {
            let of = self.type_of(around).instantiate_identity().skip_norm_wip();
            of.ty_adt_def()
                .is_some_and(|of| self.item_name(of.did()).as_str() == name)
        })
    }
}
