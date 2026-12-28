//! What a crate's files hold as they are written: each item, also one that the compiler left out, how deep the blocks
//! stand, and the words of the code.

use std::{
    collections::BTreeSet,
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
};
use rustc_ast::{
    ast::{
        AssocItem,
        AssocItemKind,
        AttrVec,
        Attribute,
        Block,
        Item,
        ItemKind,
        MacCall,
        MetaItemInner,
        StmtKind,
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

use crate::facts::Lines as _;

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
/// The levels past which a block is asked about, each with its lint.
const DEEP: [(&str, usize); 2] = [("nested-deep", 5), ("nested-too-deep", 6)];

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
    /// How deep the walk stands.
    level: usize,
    /// Whether a module around is handed to a macro.
    is_handed: bool,
    /// Whether what stands around is there for tests alone.
    for_tests: bool,
    /// The items.
    items: BTreeSet<LeftOut>,
    /// The places of the functions that an attribute hands to a framework or a macro, by file and line.
    pub(crate) handed: BTreeSet<(String, u32)>,
    /// The names that a macro outside a function gets, as in `entrypoint!(process)`: it wants such a function free.
    pub(crate) named: BTreeSet<String>,
    /// The blocks that stand too deep.
    pub(crate) finds: Vec<Find>,
    /// The code in pieces.
    pub(crate) runs: Vec<Run>,
    /// They, by their names.
    pub(crate) files: Vec<String>,
}

impl<'tcx> Written<'tcx> {
    /// Nothing is read so far.
    pub(crate) fn of(sess: &'tcx Session) -> Written<'tcx> {
        Written {
            sess,
            within: String::new(),
            function: None,
            level: 0,
            is_handed: false,
            for_tests: false,
            items: BTreeSet::new(),
            handed: BTreeSet::new(),
            named: BTreeSet::new(),
            finds: Vec::new(),
            runs: Vec::new(),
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
                        .map(|item| item.span),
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
            self.handed.insert((file.clone(), line));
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

    /// Reads what belongs to the type or trait `name`.
    fn within(&mut self, name: String, reads: impl FnOnce(&mut Self)) {
        let around = mem::replace(&mut self.within, name + "::");
        self.deeper(reads);
        self.within = around;
    }

    /// Reads what stands one level deeper.
    fn deeper(&mut self, reads: impl FnOnce(&mut Self)) {
        self.level += 1;
        reads(self);
        self.level -= 1;
    }

    /// Takes in the pieces of one list.
    fn run(&mut self, spans: impl Iterator<Item = Span>) {
        let mut file = String::new();
        let pieces: Vec<Piece> = spans
            .filter_map(|span| {
                let text = self.sess.source_map().span_to_snippet(span).ok()?;
                let (of, first, last) = self.sess.lines(span);
                file = of;
                let mut hasher = DefaultHasher::new();
                let mut words = 0;
                let mut at = 0;
                for token in rustc_lexer::tokenize(&text, FrontmatterAllowed::No) {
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
                        words += 1;
                    }
                }
                Some(Piece {
                    first,
                    last,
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
                }
                visit::walk_item(self, item);
            }
            ItemKind::Trait(of) => {
                if let Some(name) = item.kind.ident() {
                    self.add(name, item.span, &item.attrs);
                    self.run(of.items.iter().map(|item| item.span));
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
                self.run(of.items.iter().map(|item| item.span));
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
                self.deeper(|written| visit::walk_item(written, item));
                (self.is_handed, self.for_tests) = around;
            }
            ItemKind::MacCall(call) if self.function.is_none() => self.name(call),
            _ => visit::walk_item(self, item),
        }
    }

    fn visit_assoc_item(&mut self, item: &'ast AssocItem, context: AssocCtxt) {
        if matches!(item.kind, AssocItemKind::Fn(..) | AssocItemKind::Const(..))
            && let Some(name) = item.kind.ident()
        {
            self.add(name, item.span, &item.attrs);
        }
        visit::walk_assoc_item(self, item, context);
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
        let around = self.function.clone();
        self.function = name.or(around.clone());
        visit::walk_fn(self, kind);
        self.function = around;
    }

    fn visit_block(&mut self, block: &'ast Block) {
        let statements = block
            .stmts
            .iter()
            .filter(|one| !matches!(one.kind, StmtKind::Empty));
        self.run(statements.map(|one| one.span));
        self.deeper(|written| {
            for (lint, bound) in DEEP {
                // Of blocks in one another past the bound the outermost is named.
                if written.level == bound + 1 {
                    let of = written.function.as_deref().unwrap_or("a constant");
                    let (file, line, _) = written.sess.lines(block.span);
                    written.finds.push(Find {
                        file,
                        line,
                        lint: lint.to_owned(),
                        key: of.to_owned(),
                        says: format!(
                            "a block in `{of}` stands more than {bound} levels deep"
                        ),
                    });
                }
            }
            visit::walk_block(written, block);
        });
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
}
