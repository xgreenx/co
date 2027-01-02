//! What a crate's files hold as they are written: each item, also one that the compiler left out, how deep the blocks
//! stand, and the words of the code.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    hash::{
        DefaultHasher,
        Hash as _,
        Hasher as _,
    },
    mem,
};

use co_facts::{
    Find,
    LeftOut,
    Piece,
    Run,
    Said,
    Written as Value,
};
use rustc_ast::{
    HasAttrs as _,
    ast::{
        Arm,
        AssocItem,
        AssocItemKind,
        AttrVec,
        Attribute,
        Block,
        Expr,
        ExprField,
        ExprKind,
        Item,
        ItemKind,
        LitKind,
        MacCall,
        MetaItemInner,
        Stmt,
        StmtKind,
        UnOp,
    },
    token::TokenKind as Kind,
    tokenstream::TokenTree,
    visit::{
        self,
        AssocCtxt,
        FnKind,
        Visitor,
    },
};
use rustc_hir::{
    def::DefKind,
    def_id::{
        CRATE_DEF_ID,
        LocalModId,
    },
};
use rustc_lexer::{
    FrontmatterAllowed,
    TokenKind,
};
use rustc_middle::ty::TyCtxt;
use rustc_parse::lexer::StripTokens;
use rustc_session::Session;
use rustc_span::{
    Ident,
    SourceFile,
    Span,
    sym,
};

use crate::{
    facts::Lines as _,
    says::Worded as _,
};

/// The attributes that the compiler and `tracing` read. Any other hands the function, or the module around it, to a
/// framework or to a macro, which wants it free.
const KNOWN: [&str; 16] = [
    "allow",
    "cfg",
    "cfg_attr",
    "cold",
    "deny",
    "deprecated",
    "doc",
    "expect",
    "inline",
    "instrument",
    "macro_use",
    "must_use",
    "path",
    "rustfmt",
    "track_caller",
    "warn",
];
/// The levels past which a block is asked about, each with its lint. The block of the function is the first.
const DEEP: [(&str, usize); 2] = [("nested-deep", 4), ("nested-too-deep", 5)];

/// The most letters of a constant's value that the facts keep: a table may have millions.
const LONGEST: usize = 200;

/// The files of a crate as they are written.
pub(crate) trait Reading<'tcx> {
    /// What they hold.
    fn written(self) -> Written<'tcx>;
}

impl<'tcx> Reading<'tcx> for TyCtxt<'tcx> {
    fn written(self) -> Written<'tcx> {
        let modules = self
            .hir_crate_items(())
            .definitions()
            .filter(|id| self.def_kind(*id) == DefKind::Mod);
        let map = self.sess.source_map();
        let mut written = Written::of(self.sess);
        let mut read = BTreeSet::new();
        for module in modules.chain([CRATE_DEF_ID]) {
            let (module, _) = self.hir_get_module(LocalModId::new_unchecked(module));
            let file = map.lookup_source_file(module.spans.inner_span.lo());
            if read.insert(file.start_pos) {
                written
                    .files
                    .push(file.name.prefer_local_unconditionally().to_string());
                written.read(&file);
            }
        }
        written
    }
}

/// What the files read so far hold.
pub(crate) struct Written<'tcx> {
    sess: &'tcx Session,
    /// The type or trait around, with `::` behind it.
    within: String,
    /// The function around.
    function: Option<String>,
    /// How many blocks of the function stand around, its own among them.
    level: usize,
    /// The first block of the function past the bound of each lint of [`DEEP`], by file and line, and how many more there are.
    deep: [Option<(String, u32, usize)>; DEEP.len()],
    /// Whether a module around is handed to a macro.
    is_handed: bool,
    /// Whether what stands around is there for tests alone.
    for_tests: bool,
    /// The items.
    items: BTreeSet<LeftOut>,
    /// The functions that an attribute hands to a framework or a macro, by file and line, each with its texts: those of its
    /// attributes too, which no compiled function holds.
    pub(crate) handed: BTreeMap<(String, u32), Vec<Said>>,
    /// The names that a macro outside a function gets, as in `entrypoint!(process)`: it wants such a function free.
    pub(crate) named: BTreeSet<String>,
    /// The words of the code that a `cfg` leaves out of this build, but for what is there for tests alone and the names that
    /// it gives its own functions and constants.
    pub(crate) off: BTreeSet<String>,
    /// The blocks that stand too deep.
    pub(crate) finds: Vec<Find>,
    /// The code in pieces.
    pub(crate) runs: Vec<Run>,
    /// The constants whose values are written out, but for those of tests.
    pub(crate) values: Vec<Value>,
    /// They, by their names.
    pub(crate) files: Vec<String>,
}

/// A statement or an item, as [`Written::run`] takes it in.
struct Whole {
    /// All of it.
    span: Span,
    /// The methods in it whose signatures a trait gives: all of each, and its body.
    given: Vec<(Span, Span)>,
}

impl Whole {
    /// One whose author chose all of it.
    fn of(span: Span) -> Whole {
        Whole {
            span,
            given: Vec::new(),
        }
    }

    /// `item` of an `impl` of a trait.
    fn of_trait(item: &AssocItem) -> Whole {
        let body = match &item.kind {
            AssocItemKind::Fn(method) => method.body.as_ref(),
            _ => None,
        };
        Whole {
            span: item.span,
            given: body
                .into_iter()
                .map(|body| (item.span, body.span))
                .collect(),
        }
    }

    /// `item` of a file.
    fn of_file(item: &Item) -> Whole {
        let methods = match &item.kind {
            ItemKind::Impl(of) if of.of_trait.is_some() => of.items.as_slice(),
            _ => &[],
        };
        let methods = methods.iter().map(|method| Whole::of_trait(method));
        Whole {
            span: item.span,
            given: methods.flat_map(|method| method.given).collect(),
        }
    }
}

impl<'tcx> Written<'tcx> {
    /// Nothing is read so far.
    pub(crate) fn of(sess: &'tcx Session) -> Written<'tcx> {
        Written {
            sess,
            within: String::new(),
            function: None,
            level: 0,
            deep: Default::default(),
            is_handed: false,
            for_tests: false,
            items: BTreeSet::new(),
            handed: BTreeMap::new(),
            named: BTreeSet::new(),
            off: BTreeSet::new(),
            finds: Vec::new(),
            runs: Vec::new(),
            values: Vec::new(),
            files: Vec::new(),
        }
    }

    /// The items whose names stand at none of the places `known`, a file and a line each.
    pub(crate) fn left_out(&self, known: &BTreeSet<(&str, u32)>) -> Vec<LeftOut> {
        let items = self.items.iter();
        items
            .filter(|item| !known.contains(&(item.file.as_str(), item.line)))
            .cloned()
            .collect()
    }

    /// Takes in what `file` holds, and says whether it is code. One that is no whole file of it, such as a piece that a build
    /// script wrote, holds nothing to tell of.
    pub(crate) fn read(&mut self, file: &SourceFile) -> bool {
        let Some(text) = &file.src else {
            return false;
        };
        let parser = rustc_parse::new_parser_from_source_str(
            &self.sess.psess,
            file.name.clone(),
            text.to_string(),
            StripTokens::ShebangAndFrontmatter,
        );
        // The parser goes on behind an error that it tells, and leaves out what stands there.
        let before = self.sess.dcx().err_count();
        let mut parser = match parser {
            Ok(parser) => parser,
            Err(errors) => {
                errors.into_iter().for_each(|error| error.cancel());
                return false;
            }
        };
        match parser.parse_crate_mod() {
            Err(error) => {
                error.cancel();
                false
            }
            Ok(_) if self.sess.dcx().err_count() > before => false,
            Ok(code) => {
                self.run(
                    code.items
                        .iter()
                        .filter(|item| !matches!(item.kind, ItemKind::Use(..)))
                        .map(|item| Whole::of_file(item)),
                );
                visit::walk_crate(self, &code);
                true
            }
        }
    }

    fn add(&mut self, name: Ident, span: Span, attributes: &AttrVec) {
        let (file, line, _) = self.sess.lines(name.span);
        let (_, first, last) = self.sess.lines(span);
        let first = attributes
            .iter()
            .map(|one| self.sess.lines(one.span).1)
            .fold(first, u32::min);
        if self.is_handed
            || !attributes.iter().all(|one| {
                one.path().iter().any(|word| KNOWN.contains(&word.as_str()))
                    || one.is_doc_comment()
            })
        {
            let map = self.sess.source_map();
            let own = attributes.iter().filter(|one| !one.is_doc_comment());
            let own = own.map(|one| one.span).chain([span]);
            let texts = own.filter_map(|span| map.span_to_snippet(span).ok());
            self.handed.insert(
                (file.clone(), line),
                texts.flat_map(|text| text.said()).collect(),
            );
        }
        // What stands inside of a function is part of that one.
        if self.function.is_some() {
            return;
        }
        self.items.insert(LeftOut {
            file,
            line,
            first,
            last,
            name: format!("{}{name}", self.within),
            test: self.for_tests || attributes.for_tests(),
        });
    }

    /// Takes in the constant `name` with its `value`, where that is written out and no test's.
    fn value(&mut self, name: Ident, value: Option<&Expr>, attributes: &[Attribute]) {
        let written = value.and_then(Spelled::of).map(Spelled::kept);
        let Some(Spelled { value, has_text }) =
            written.filter(|_| !self.for_tests && !attributes.for_tests())
        else {
            return;
        };
        let (file, line, _) = self.sess.lines(name.span);
        self.values.push(Value {
            file,
            line,
            name: format!("{}{name}", self.within),
            value,
            has_text,
        });
    }

    /// Reads what belongs to the type or trait `name`.
    fn within(&mut self, name: String, reads: impl FnOnce(&mut Self)) {
        let around = mem::replace(&mut self.within, name + "::");
        reads(self);
        self.within = around;
    }

    /// Takes in the words of what stands at `span` below `attributes`, where one of them leaves it out.
    fn leave_out(&mut self, attributes: &[Attribute], span: Span) {
        let is_off = attributes.iter().any(|one| {
            let given = one.meta_item_list().unwrap_or_default();
            one.has_name(sym::cfg)
                && given.first().is_some_and(|given| !given.holds(self.sess))
        });
        if !is_off || self.for_tests || attributes.for_tests() {
            return;
        }
        let map = self.sess.source_map();
        let text = map.span_to_snippet(span).unwrap_or_default();
        let (mut at, mut is_given) = (0, false);
        for token in rustc_lexer::tokenize(&text, FrontmatterAllowed::No) {
            let word = text.get(at..at + token.len as usize).unwrap_or_default();
            at += token.len as usize;
            if matches!(token.kind, TokenKind::Ident | TokenKind::RawIdent) {
                if !is_given {
                    self.off.insert(word.trim_start_matches("r#").to_owned());
                }
                is_given = ["fn", "const", "static"].contains(&word);
            } else if !matches!(token.kind, TokenKind::Whitespace) {
                is_given = false;
            }
        }
    }

    /// Reads one function or constant, and finds how deep its blocks stand.
    fn measured(&mut self, reads: impl FnOnce(&mut Self)) {
        let around = (mem::take(&mut self.level), mem::take(&mut self.deep));
        reads(self);
        let deep = mem::replace(&mut self.deep, around.1);
        self.level = around.0;
        let of = self.function.as_deref().unwrap_or("a constant");
        for ((lint, bound), deep) in DEEP.into_iter().zip(deep) {
            let Some((file, line, more)) = deep else {
                continue;
            };
            let more = match more {
                0 => String::new(),
                1 => ", and so does another".to_owned(),
                more => format!(", and so do {more} more"),
            };
            self.finds.push(Find {
                file,
                line,
                lint: lint.to_owned(),
                key: of.to_owned(),
                says: format!(
                    "a block in `{of}` stands more than {bound} levels deep{more}"
                ),
            });
        }
    }

    /// Takes in the pieces of one list.
    fn run(&mut self, wholes: impl Iterator<Item = Whole>) {
        let mut file = String::new();
        let pieces: Vec<Piece> = wholes
            .filter_map(|Whole { span, given }| {
                let text = self.sess.source_map().span_to_snippet(span).ok()?;
                let (of, first, last) = self.sess.lines(span);
                file = of;
                let heads = given.iter().map(|(whole, body)| {
                    let (_, first, last) = self.sess.lines(*whole);
                    let (_, begins, _) = self.sess.lines(*body);
                    (begins + 1).saturating_sub(first).min(last - first)
                });
                let head = heads.sum();
                let from = |at: Span| (at.lo() - span.lo()).0 as usize;
                let is_given = |at: usize| {
                    let mut given = given.iter();
                    given.any(|(whole, body)| (from(*whole)..from(*body)).contains(&at))
                };
                let mut hasher = DefaultHasher::new();
                let mut words = 0;
                let mut at = 0;
                for token in rustc_lexer::tokenize(&text, FrontmatterAllowed::No) {
                    let is_own = !is_given(at);
                    let word = text.get(at..at + token.len as usize).unwrap_or_default();
                    at += token.len as usize;
                    // A formatter adds a comma behind the last of a list that it breaks into lines.
                    if !matches!(
                        token.kind,
                        TokenKind::Whitespace
                            | TokenKind::LineComment { .. }
                            | TokenKind::BlockComment { .. }
                            | TokenKind::Comma
                    ) {
                        word.hash(&mut hasher);
                        words += u32::from(is_own);
                    }
                }
                Some(Piece {
                    first,
                    last,
                    head,
                    words,
                    mark: hasher.finish(),
                })
            })
            .collect();
        if !pieces.is_empty() {
            self.runs.push(Run { file, pieces });
        }
    }
}

impl<'ast> Visitor<'ast> for Written<'_> {
    fn visit_item(&mut self, item: &'ast Item) {
        self.leave_out(&item.attrs, item.span);
        match &item.kind {
            ItemKind::Fn(..)
            | ItemKind::Const(..)
            | ItemKind::Static(..)
            | ItemKind::Struct(..)
            | ItemKind::Enum(..)
            | ItemKind::Union(..)
            | ItemKind::TyAlias(..) => {
                // `const _` has no name to be known by.
                if let Some(name) =
                    item.kind.ident().filter(|name| name.name.as_str() != "_")
                {
                    self.add(name, item.span, &item.attrs);
                    let value = match &item.kind {
                        ItemKind::Const(of) => of.body.as_deref(),
                        ItemKind::Static(of) => of.expr.as_deref(),
                        _ => None,
                    };
                    self.value(name, value, &item.attrs);
                }
                self.measured(|written| visit::walk_item(written, item));
            }
            ItemKind::Trait(of) => {
                if let Some(name) = item.kind.ident() {
                    self.add(name, item.span, &item.attrs);
                    self.run(of.items.iter().map(|item| Whole::of(item.span)));
                    self.within(name.to_string(), |written| {
                        visit::walk_item(written, item)
                    });
                }
            }
            ItemKind::Impl(of) => {
                let name = self
                    .sess
                    .source_map()
                    .span_to_snippet(of.self_ty.span)
                    .unwrap_or_default();
                let is_of_trait = of.of_trait.is_some();
                self.run(of.items.iter().map(|item| match is_of_trait {
                    true => Whole::of_trait(item),
                    false => Whole::of(item.span),
                }));
                let around = self.for_tests;
                self.for_tests |= item.attrs.for_tests();
                self.within(name, |written| visit::walk_item(written, item));
                self.for_tests = around;
            }
            ItemKind::Mod(..) => {
                let around = (self.is_handed, self.for_tests);
                self.for_tests |= item.attrs.for_tests();
                self.is_handed |= item.attrs.iter().any(|one| {
                    !one.is_doc_comment()
                        && !one.path().iter().any(|word| KNOWN.contains(&word.as_str()))
                });
                visit::walk_item(self, item);
                (self.is_handed, self.for_tests) = around;
            }
            ItemKind::MacCall(call) if self.function.is_none() => self.name(call),
            _ => visit::walk_item(self, item),
        }
    }

    fn visit_stmt(&mut self, statement: &'ast Stmt) {
        // An item tells of itself.
        if !matches!(statement.kind, StmtKind::Item(..)) {
            self.leave_out(statement.attrs(), statement.span);
        }
        visit::walk_stmt(self, statement);
    }

    fn visit_expr(&mut self, expr: &'ast Expr) {
        self.leave_out(&expr.attrs, expr.span);
        visit::walk_expr(self, expr);
    }

    fn visit_arm(&mut self, arm: &'ast Arm) {
        self.leave_out(&arm.attrs, arm.span);
        visit::walk_arm(self, arm);
    }

    fn visit_expr_field(&mut self, field: &'ast ExprField) {
        self.leave_out(&field.attrs, field.span);
        visit::walk_expr_field(self, field);
    }

    fn visit_assoc_item(&mut self, item: &'ast AssocItem, context: AssocCtxt) {
        self.leave_out(&item.attrs, item.span);
        if matches!(item.kind, AssocItemKind::Fn(..) | AssocItemKind::Const(..))
            && let Some(name) = item.kind.ident()
        {
            self.add(name, item.span, &item.attrs);
            // A trait names those of its implementations, each of which says its own by it.
            if let AssocItemKind::Const(of) = &item.kind
                && !matches!(context, AssocCtxt::Impl { of_trait: true })
            {
                self.value(name, of.body.as_deref(), &item.attrs);
            }
        }
        self.measured(|written| visit::walk_assoc_item(written, item, context));
    }

    fn visit_fn(
        &mut self,
        kind: FnKind<'ast>,
        _: &AttrVec,
        _: Span,
        _: rustc_ast::NodeId,
    ) {
        let name = match &kind {
            FnKind::Fn(_, _, function) => Some(function.ident.to_string()),
            FnKind::Closure(..) => None,
        };
        // A closure is part of the function around it.
        let Some(name) = name else {
            return visit::walk_fn(self, kind);
        };
        let around = self.function.replace(name);
        self.measured(|written| visit::walk_fn(written, kind));
        self.function = around;
    }

    fn visit_block(&mut self, block: &'ast Block) {
        let statements = block
            .stmts
            .iter()
            .filter(|one| !matches!(one.kind, StmtKind::Empty));
        self.run(statements.map(|one| Whole::of(one.span)));
        self.level += 1;
        for ((_, bound), deep) in DEEP.iter().zip(&mut self.deep) {
            // Of blocks in one another past the bound the outermost counts.
            if self.level == bound + 1 {
                match deep {
                    Some((.., more)) => *more += 1,
                    None => {
                        let (file, line, _) = self.sess.lines(block.span);
                        *deep = Some((file, line, 0));
                    }
                }
            }
        }
        visit::walk_block(self, block);
        self.level -= 1;
    }
}

impl Written<'_> {
    /// Takes in the names that a macro's call gets, where it gets nothing but names.
    fn name(&mut self, call: &MacCall) {
        let mut names = Vec::new();
        let mut last = None;
        for token in call.args.tokens.iter() {
            let TokenTree::Token(token, _) = token else {
                return;
            };
            match (token.ident(), &token.kind) {
                (Some((name, _)), _) => last = Some(name.to_string()),
                (None, Kind::PathSep) => {}
                (None, Kind::Comma) => names.extend(last.take()),
                (None, _) => return,
            }
        }
        self.named.extend(names.into_iter().chain(last));
    }
}

/// A value as it is written out.
struct Spelled {
    value: String,
    /// Whether a text stands in it.
    has_text: bool,
}

impl Spelled {
    /// That of `expr`: a text, a number, a sum of numbers, or a list of such. None where it names anything.
    fn of(expr: &Expr) -> Option<Spelled> {
        match &expr.kind {
            ExprKind::Lit(token) => {
                let has_text = match LitKind::from_token_lit(*token).ok()? {
                    LitKind::Str(..) | LitKind::ByteStr(..) | LitKind::CStr(..) => true,
                    LitKind::Int(..) | LitKind::Float(..) => false,
                    _ => return None,
                };
                let value = token.to_string();
                Some(Spelled {
                    value: match has_text {
                        true => value,
                        false => value.replace('_', ""),
                    },
                    has_text,
                })
            }
            ExprKind::AddrOf(_, _, inner) => Spelled::of(inner),
            ExprKind::Paren(inner) => {
                Spelled::of(inner).map(|inner| inner.within("(", ")"))
            }
            ExprKind::Unary(UnOp::Neg, inner) => {
                Spelled::of(inner).map(|inner| inner.within("-", ""))
            }
            ExprKind::Binary(how, left, right) => {
                let (left, right) = (Spelled::of(left)?, Spelled::of(right)?);
                Some(Spelled {
                    value: format!(
                        "{} {} {}",
                        left.value,
                        how.node.as_str(),
                        right.value
                    ),
                    has_text: left.has_text || right.has_text,
                })
            }
            ExprKind::Array(all) => Spelled::all(all).map(|all| all.within("[", "]")),
            ExprKind::Tup(all) => Spelled::all(all).map(|all| all.within("(", ")")),
            _ => None,
        }
    }

    /// Those of a list, a comma between each two.
    fn all<'e>(all: impl IntoIterator<Item = &'e Box<Expr>>) -> Option<Spelled> {
        let all: Vec<Spelled> = all
            .into_iter()
            .map(|one| Spelled::of(one))
            .collect::<Option<_>>()?;
        let values: Vec<&str> = all.iter().map(|one| one.value.as_str()).collect();
        Some(Spelled {
            value: values.join(", "),
            has_text: all.iter().any(|one| one.has_text),
        })
    }

    /// The same where it is short; of a long one how it begins and a mark of all of it, by which two are the same.
    fn kept(self) -> Spelled {
        let Some((end, _)) = self.value.char_indices().nth(LONGEST) else {
            return self;
        };
        let mut mark = DefaultHasher::new();
        self.value.hash(&mut mark);
        Spelled {
            value: format!("{}… {:016x}", &self.value[..end], mark.finish()),
            ..self
        }
    }

    /// The same between two signs.
    fn within(self, first: &str, last: &str) -> Spelled {
        Spelled {
            value: format!("{first}{}{last}", self.value),
            ..self
        }
    }
}

/// Attributes as they keep code from a program.
trait Keeps {
    /// Whether what they stand above is compiled for tests alone.
    fn for_tests(&self) -> bool;
}

impl Keeps for [Attribute] {
    fn for_tests(&self) -> bool {
        self.iter().any(|one| {
            let given = one.meta_item_list().unwrap_or_default();
            one.has_name(sym::test)
                || one.has_name(sym::cfg)
                    && given.first().is_some_and(MetaItemInner::needs_test)
        })
    }
}

/// A condition of `cfg`.
trait Condition {
    /// Whether it holds in a test alone.
    fn needs_test(&self) -> bool;

    /// Whether it holds in the build of `sess`. One that is not known does.
    fn holds(&self, sess: &Session) -> bool;
}

impl Condition for MetaItemInner {
    fn needs_test(&self) -> bool {
        let inner = self.meta_item_list().unwrap_or_default();
        self.is_word() && self.has_name(sym::test)
            || self.has_name(sym::all) && inner.iter().any(Condition::needs_test)
            || self.has_name(sym::any)
                && !inner.is_empty()
                && inner.iter().all(Condition::needs_test)
    }

    fn holds(&self, sess: &Session) -> bool {
        if let Some(is) = self.boolean_literal() {
            return is;
        }
        let set = |value| {
            let name = self.name();
            name.is_none_or(|name| sess.config.contains(&(name, value)))
        };
        let mut inner = self.meta_item_list().unwrap_or_default().iter();
        match (self.name(), self.value_str()) {
            (Some(sym::all), _) => inner.all(|one| one.holds(sess)),
            (Some(sym::any), _) => inner.any(|one| one.holds(sess)),
            (Some(sym::not), _) => !inner.any(|one| one.holds(sess)),
            (_, Some(value)) => set(Some(value)),
            _ => !self.is_word() || set(None),
        }
    }
}
