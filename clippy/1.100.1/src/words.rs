//! Where code goes by the words of a text: what it does next then changes with the wording.

use std::{
    collections::BTreeMap,
    iter,
};

use clippy_utils::{
    res::MaybeDef as _,
    sym,
    ty::implements_trait_with_env,
};
use co_facts::Find;
use rustc_ast::ast::LitKind;
use rustc_attr_ir::lang_items::LangItem;
use rustc_hir::{
    BinOpKind,
    Expr,
    ExprKind,
    HirId,
    MatchSource,
    Node,
    Pat,
    PatExpr,
    PatExprKind,
    PatKind,
    QPath,
    UnOp,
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
    Ty,
    TyCtxt,
    TypeckResults,
    TypingEnv,
};
use rustc_span::{
    ExpnKind,
    MacroKind,
    Span,
};

use crate::{
    facts::Reads as _,
    opens::Opening as _,
};

/// The lint's name.
const LINT: &str = "words-decide";
/// The methods of `str` that look for a pattern.
const LOOKS: [&str; 19] = [
    "contains",
    "ends_with",
    "eq_ignore_ascii_case",
    "find",
    "match_indices",
    "matches",
    "rfind",
    "rmatch_indices",
    "rmatches",
    "rsplit",
    "rsplit_once",
    "rsplitn",
    "split",
    "split_inclusive",
    "split_once",
    "splitn",
    "starts_with",
    "strip_prefix",
    "strip_suffix",
];
/// The calls that give the texts of a list, or one of them, as they stand in it.
const SAME: [&str; 10] = [
    "as_ref",
    "as_str",
    "clone",
    "cloned",
    "copied",
    "into_iter",
    "iter",
    "next",
    "to_owned",
    "to_string",
];
/// The functions that give the text that they are given.
const HANDS_ON: [&str; 6] = [
    "branch",
    "from",
    "from_utf8",
    "from_utf8_lossy",
    "into_iter",
    "next",
];
/// The fields that hold what a program printed.
const PRINTED: [&str; 2] = ["stderr", "stdout"];
/// The traits in whose implementations a format is read: there its words stand once.
const READS_A_FORMAT: [&str; 3] = ["Deserialize", "FromStr", "TryFrom"];
/// How many steps are gone back to where a value comes from.
const STEPS: usize = 16;
/// The most letters of the words that a find shows.
const SHOWN: usize = 60;

/// The words that decide in a crate.
pub(crate) trait Decides {
    /// Each constant that a function tests a text by, once in the function: a whole sentence in any text, and any word where
    /// a program or an error said the text.
    fn words(self) -> Vec<Find>;
}

impl Decides for TyCtxt<'_> {
    fn words(self) -> Vec<Find> {
        let mut found = BTreeMap::new();
        for owner in self.hir_body_owners() {
            let Some(item) = self
                .item_of(owner)
                .filter(|item| !self.is_of_harness(*item))
            else {
                continue;
            };
            let mut tests = Tests {
                code: Code {
                    tcx: self,
                    typeck: self.typeck(owner),
                },
                item,
                reads_a_format: self.reads_a_format(owner),
                found: &mut found,
            };
            tests.visit_body(self.hir_body_owned_by(owner));
        }
        found.into_values().collect()
    }
}

/// What the types around a function say.
trait Around {
    /// Whether `of` is a text.
    fn is_text(self, of: Ty<'_>) -> bool;

    /// Whether `id` stands in a trait's implementation that reads a format.
    fn reads_a_format(self, id: LocalDefId) -> bool;
}

impl Around for TyCtxt<'_> {
    fn is_text(self, of: Ty<'_>) -> bool {
        let of = of.peel_refs();
        let of = match of.kind() {
            ty::Adt(adt, args) if self.is_diagnostic_item(sym::Cow, adt.did()) => {
                args.types().next().unwrap_or(of)
            }
            _ => of,
        };
        of.is_str() || of.is_lang_item(&self, LangItem::String)
    }

    fn reads_a_format(self, id: LocalDefId) -> bool {
        iter::successors(Some(id), |id| self.opt_local_parent(*id))
            .filter(|id| matches!(self.def_kind(*id), DefKind::Impl { of_trait: true }))
            .any(|id| {
                let of = self
                    .impl_trait_ref(id)
                    .instantiate_identity()
                    .skip_norm_wip();
                match self.item_name(of.def_id).as_str() {
                    "TryFrom" => {
                        of.args.types().nth(1).is_some_and(|of| self.is_text(of))
                    }
                    name => READS_A_FORMAT.contains(&name),
                }
            })
    }
}

/// Words as a constant holds them.
trait Wording {
    /// Whether two words of it stand beside each other, with a blank between them alone.
    fn is_sentence(&self) -> bool;

    /// Whether two of its letters stand in a row.
    fn has_word(&self) -> bool;

    /// The parts of a regular expression that stand for themselves.
    fn literal_parts(&self) -> Vec<String>;
}

impl Wording for str {
    fn is_sentence(&self) -> bool {
        let is_word = |word: &&str| {
            let word = word.trim_matches(|sign: char| !sign.is_alphanumeric());
            word.chars().filter(|sign| sign.is_alphabetic()).count() > 1
                && word
                    .chars()
                    .all(|sign| sign.is_alphanumeric() || "'’-_".contains(sign))
        };
        let words: Vec<bool> =
            self.split_whitespace().map(|word| is_word(&word)).collect();
        words.windows(2).any(|two| two == [true, true])
    }

    fn has_word(&self) -> bool {
        let letters: Vec<bool> = self.chars().map(char::is_alphabetic).collect();
        letters.windows(2).any(|two| two == [true, true])
    }

    fn literal_parts(&self) -> Vec<String> {
        let mut parts = vec![String::new()];
        let mut signs = self.chars().peekable();
        while let Some(sign) = signs.next() {
            let stands = match sign {
                '\\' => signs.next().filter(|escaped| !escaped.is_alphanumeric()),
                '[' => {
                    while signs.next_if(|inner| *inner != ']').is_some() {}
                    signs.next();
                    None
                }
                '{' => {
                    while signs.next_if(|inner| *inner != '}').is_some() {}
                    signs.next();
                    None
                }
                '(' if signs.next_if_eq(&'?').is_some() => {
                    // A name or flags.
                    while signs.next_if(|inner| !":>)".contains(*inner)).is_some() {}
                    signs.next();
                    None
                }
                '(' | ')' | '|' | '*' | '+' | '?' | '.' | '^' | '$' => None,
                other => Some(other),
            };
            match (stands, parts.last_mut()) {
                (Some(sign), Some(part)) => part.push(sign),
                _ => parts.push(String::new()),
            }
        }
        parts.retain(|part| !part.is_empty());
        parts
    }
}

/// Code with its types.
#[derive(Clone, Copy)]
struct Code<'tcx> {
    tcx: TyCtxt<'tcx>,
    typeck: &'tcx TypeckResults<'tcx>,
}

/// How a pattern gives a variable its value.
struct Bound<'tcx> {
    /// What the pattern is held against.
    from: &'tcx Expr<'tcx>,
    /// Whether it takes out a field that holds what a program or an error said.
    said: bool,
}

impl<'tcx> Code<'tcx> {
    /// Whether `of` is an error.
    fn is_error(self, of: Ty<'tcx>) -> bool {
        let mut of = of.peel_refs();
        while let Some(inner) = of.boxed_ty() {
            of = inner.peel_refs();
        }
        if let ty::Adt(adt, _) = of.kind()
            && self.tcx.crate_name(adt.did().krate).as_str() == "anyhow"
        {
            return self.tcx.item_name(adt.did()).as_str() == "Error";
        }
        let here = TypingEnv::non_body_analysis(self.tcx, self.typeck.hir_owner);
        self.tcx
            .get_diagnostic_item(sym::Error)
            .is_some_and(|error| {
                implements_trait_with_env(self.tcx, here, of, error, None, &[])
            })
    }

    /// Whether the field `name` of `of` holds what a program or an error said.
    fn is_said(self, of: Ty<'tcx>, name: &str) -> bool {
        PRINTED.contains(&name) || self.is_error(of)
    }

    /// The function that `called` names.
    fn function(self, called: &'tcx Expr<'tcx>) -> Option<DefId> {
        let ExprKind::Path(path) = &called.kind else {
            return None;
        };
        match self.typeck.qpath_res(path, called.hir_id) {
            Res::Def(DefKind::Fn | DefKind::AssocFn, id) => Some(id),
            _ => None,
        }
    }

    /// How the variable `of` gets its value.
    fn bound(self, of: HirId) -> Option<Bound<'tcx>> {
        let mut said = false;
        let mut around = self.tcx.hir_parent_iter(of);
        while let Some((id, node)) = around.next() {
            let from = match node {
                Node::PatField(field) => {
                    let whole = self.tcx.parent_hir_node(id);
                    if let Node::Pat(whole) = whole {
                        let of = self.typeck.pat_ty(whole);
                        said |= self.is_said(of, field.ident.as_str());
                    }
                    continue;
                }
                Node::Pat(_) => continue,
                Node::LetStmt(made) => made.init?,
                Node::Arm(_) => match around.next()?.1 {
                    Node::Expr(Expr {
                        kind: ExprKind::Match(from, ..),
                        ..
                    }) => from,
                    _ => return None,
                },
                Node::Expr(Expr {
                    kind: ExprKind::Let(held),
                    ..
                }) => held.init,
                // The closure's own caller gives it what it goes over.
                Node::Param(_) => {
                    let (closure, _) =
                        around.find(|(_, node)| matches!(node, Node::Expr(_)))?;
                    match self.tcx.parent_hir_node(closure) {
                        Node::Expr(Expr {
                            kind: ExprKind::MethodCall(_, over, ..),
                            ..
                        }) => over,
                        _ => return None,
                    }
                }
                _ => return None,
            };
            return Some(Bound { from, said });
        }
        None
    }

    /// What `expr` hands on as it is, one step back.
    fn behind(self, expr: &'tcx Expr<'tcx>) -> Option<&'tcx Expr<'tcx>> {
        match &expr.kind {
            ExprKind::AddrOf(_, _, inner)
            | ExprKind::DropTemps(inner)
            | ExprKind::Unary(UnOp::Deref, inner)
            | ExprKind::Index(inner, ..)
            | ExprKind::Match(inner, _, MatchSource::TryDesugar(_)) => Some(inner),
            ExprKind::Block(block, _) => block.expr,
            ExprKind::Call(called, [first, ..]) => {
                let of = self.function(called)?;
                HANDS_ON
                    .contains(&self.tcx.item_name(of).as_str())
                    .then_some(first)
            }
            _ => None,
        }
    }

    /// The texts of the constant that `expr` is, or of the list that it is one of; none where it is none.
    fn constants(self, expr: &'tcx Expr<'tcx>) -> Vec<String> {
        let mut at = expr;
        for _ in 0..STEPS {
            let next = match &at.kind {
                ExprKind::Lit(lit) => {
                    return match lit.node {
                        LitKind::Str(text, _) => vec![text.to_string()],
                        _ => Vec::new(),
                    };
                }
                ExprKind::Array(all) => {
                    return all.iter().flat_map(|one| self.constants(one)).collect();
                }
                ExprKind::Path(path) => match self.typeck.qpath_res(path, at.hir_id) {
                    Res::Local(of) => self.bound(of).map(|bound| bound.from),
                    Res::Def(
                        DefKind::Const { .. }
                        | DefKind::AssocConst { .. }
                        | DefKind::Static { .. },
                        id,
                    ) => return self.texts_in(id),
                    _ => None,
                },
                ExprKind::MethodCall(name, on, ..) => {
                    SAME.contains(&name.ident.as_str()).then_some(*on)
                }
                _ => self.behind(at),
            };
            match next {
                Some(next) => at = next,
                None => break,
            }
        }
        Vec::new()
    }

    /// The texts of the constant `id`.
    fn texts_in(self, id: DefId) -> Vec<String> {
        if let Some(text) = self.tcx.text_in(id) {
            return vec![text];
        }
        let own = id.as_local();
        let body =
            own.and_then(|own| Some((own, self.tcx.hir_maybe_body_owned_by(own)?)));
        body.map_or_else(Vec::new, |(own, body)| {
            let there = Code {
                tcx: self.tcx,
                typeck: self.tcx.typeck(own),
            };
            there.constants(body.value)
        })
    }

    /// Whether a program or an error said the text `expr`.
    fn is_foreign(self, expr: &'tcx Expr<'tcx>) -> bool {
        let mut at = expr;
        for _ in 0..STEPS {
            if self.is_format(at.span) {
                let mut errors = Errors {
                    code: self,
                    found: false,
                };
                errors.visit_expr(at);
                return errors.found;
            }
            let next = match &at.kind {
                ExprKind::Field(of, name) => {
                    let whole = self.typeck.expr_ty_adjusted(of);
                    return self.is_said(whole, name.as_str());
                }
                ExprKind::Path(path) => match self.typeck.qpath_res(path, at.hir_id) {
                    Res::Local(of) => match self.bound(of) {
                        Some(Bound { said: true, .. }) => return true,
                        bound => bound.map(|bound| bound.from),
                    },
                    _ => None,
                },
                ExprKind::MethodCall(name, on, ..) => {
                    if name.ident.as_str() == "to_string"
                        && self.is_error(self.typeck.expr_ty(on))
                    {
                        return true;
                    }
                    Some(*on)
                }
                _ => self.behind(at),
            };
            match next {
                Some(next) => at = next,
                None => break,
            }
        }
        false
    }

    /// Whether `format!` wrote `span`.
    fn is_format(self, span: Span) -> bool {
        matches!(
            span.ctxt().outer_expn_data().kind,
            ExpnKind::Macro(MacroKind::Bang, name) if name.as_str().ends_with("format")
        )
    }

    /// Whether `id` is a method of `str` that looks for a pattern.
    fn looks(self, id: DefId) -> bool {
        LOOKS.contains(&self.tcx.item_name(id).as_str())
            && self.tcx.inherent_impl_of_assoc(id).is_some_and(|around| {
                let of = self.tcx.type_of(around).instantiate_identity();
                of.skip_norm_wip().is_str()
            })
    }

    /// Whether `id` makes a regular expression of a text.
    fn makes_a_regex(self, id: DefId) -> bool {
        self.tcx.item_name(id).as_str() == "new"
            && self.tcx.crate_name(id.krate).as_str() == "regex"
    }

    /// Whether a derive or an attribute's macro wrote `span`.
    fn is_made(self, span: Span) -> bool {
        let mut span = span;
        while span.from_expansion() {
            let made = span.ctxt().outer_expn_data();
            if matches!(
                made.kind,
                ExpnKind::Macro(MacroKind::Attr | MacroKind::Derive, _)
            ) {
                return true;
            }
            span = made.call_site;
        }
        false
    }
}

/// Whether a piece of code names an error.
struct Errors<'tcx> {
    code: Code<'tcx>,
    found: bool,
}

impl<'tcx> Visitor<'tcx> for Errors<'tcx> {
    fn visit_expr(&mut self, expr: &'tcx Expr<'tcx>) {
        let is_named = matches!(
            expr.kind,
            ExprKind::Path(QPath::Resolved(..))
                | ExprKind::Field(..)
                | ExprKind::MethodCall(..)
        );
        if is_named && self.code.is_error(self.code.typeck.expr_ty(expr)) {
            self.found = true;
        }
        intravisit::walk_expr(self, expr);
    }
}

/// Reads the tests of texts in one body.
struct Tests<'a, 'tcx> {
    code: Code<'tcx>,
    /// What the body belongs to.
    item: LocalDefId,
    reads_a_format: bool,
    /// Each find by its function and its words.
    found: &'a mut BTreeMap<(u32, String), Find>,
}

impl<'tcx> Tests<'_, 'tcx> {
    /// Takes in a test at `span` by `words`, which are looked for in the text `of`. There is none where a text is compared as a
    /// whole: one word is a value then, such as a code or a name.
    fn test(&mut self, span: Span, words: Vec<String>, of: Option<&'tcx Expr<'tcx>>) {
        let counts: Vec<String> =
            words.into_iter().filter(|words| words.has_word()).collect();
        if counts.is_empty() || self.code.is_made(span) {
            return;
        }
        let is_foreign = of.is_some_and(|of| self.code.is_foreign(of));
        for words in counts {
            if !(is_foreign || words.is_sentence() && !self.reads_a_format) {
                continue;
            }
            let tcx = self.code.tcx;
            let name = tcx.item_name(self.item);
            let shown: String = words.trim().chars().take(SHOWN).collect();
            let (file, line, _) = tcx.lines(span);
            let find = Find {
                file,
                line,
                lint: LINT.to_owned(),
                key: format!("{name}: {shown}"),
                says: format!("`{name}` goes by the words {shown:?}"),
            };
            let item = self.item.local_def_index.as_u32();
            self.found.entry((item, words)).or_insert(find);
        }
    }

    /// The text that the pattern `pat` is held against, itself and no part of it.
    fn held_against(&self, pat: &Pat<'tcx>) -> Option<&'tcx Expr<'tcx>> {
        let mut around = self.code.tcx.hir_parent_iter(pat.hir_id);
        let from = loop {
            match around.next()?.1 {
                Node::Pat(Pat {
                    kind: PatKind::Or(_),
                    ..
                }) => {}
                Node::Arm(_) => match around.next()?.1 {
                    Node::Expr(Expr {
                        kind: ExprKind::Match(from, ..),
                        ..
                    }) => break *from,
                    _ => return None,
                },
                Node::Expr(Expr {
                    kind: ExprKind::Let(held),
                    ..
                }) => break held.init,
                _ => return None,
            }
        };
        Some(from)
    }

    /// The text of the constant in a pattern.
    fn text_of(&self, pat: &'tcx PatExpr<'tcx>) -> Vec<String> {
        match &pat.kind {
            PatExprKind::Lit { lit, .. } => match lit.node {
                LitKind::Str(text, _) => vec![text.to_string()],
                _ => Vec::new(),
            },
            PatExprKind::Path(path) => {
                match self.code.typeck.qpath_res(path, pat.hir_id) {
                    Res::Def(DefKind::Const { .. } | DefKind::AssocConst { .. }, id) => {
                        self.code.texts_in(id)
                    }
                    _ => Vec::new(),
                }
            }
        }
    }
}

impl<'tcx> Visitor<'tcx> for Tests<'_, 'tcx> {
    fn visit_expr(&mut self, expr: &'tcx Expr<'tcx>) {
        let code = self.code;
        match &expr.kind {
            ExprKind::MethodCall(_, on, [pattern, ..], _)
                if code
                    .typeck
                    .type_dependent_def_id(expr.hir_id)
                    .is_some_and(|id| code.looks(id))
                    && code.constants(on).is_empty() =>
            {
                self.test(expr.span, code.constants(pattern), Some(on));
            }
            ExprKind::Binary(how, left, right)
                if matches!(how.node, BinOpKind::Eq | BinOpKind::Ne)
                    && code.tcx.is_text(code.typeck.expr_ty(left))
                    && code.tcx.is_text(code.typeck.expr_ty(right)) =>
            {
                match (code.constants(left), code.constants(right)) {
                    (words, other) if other.is_empty() => {
                        self.test(expr.span, words, None);
                    }
                    (other, words) if other.is_empty() => {
                        self.test(expr.span, words, None);
                    }
                    _ => {}
                }
            }
            ExprKind::Call(called, [pattern, ..])
                if code
                    .function(called)
                    .is_some_and(|id| code.makes_a_regex(id)) =>
            {
                let parts = code.constants(pattern).into_iter();
                let parts = parts.flat_map(|whole| whole.literal_parts()).collect();
                self.test(pattern.span, parts, None);
            }
            _ => {}
        }
        intravisit::walk_expr(self, expr);
    }

    fn visit_pat(&mut self, pat: &'tcx Pat<'tcx>) {
        if let PatKind::Expr(held) = &pat.kind {
            let against = self.held_against(pat);
            let is_constant =
                against.is_some_and(|of| !self.code.constants(of).is_empty());
            if !is_constant {
                self.test(pat.span, self.text_of(held), None);
            }
        }
        intravisit::walk_pat(self, pat);
    }
}
