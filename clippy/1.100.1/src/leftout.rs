//! The items that a crate's files hold and the compiler left out.

use std::collections::BTreeSet;

use co_facts::LeftOut;
use rustc_ast::{
    ast::{
        AssocItem,
        AssocItemKind,
        AttrVec,
        Item,
        ItemKind,
    },
    visit::{
        self,
        AssocCtxt,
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
use rustc_middle::ty::TyCtxt;
use rustc_parse::lexer::StripTokens;
use rustc_span::{
    Ident,
    SourceFile,
    Span,
};

use crate::facts::Reads as _;

/// The files of a crate as they are written.
pub(crate) trait Written {
    /// The items in its files whose names stand at none of the places `known`, a file and a line each.
    fn left_out(self, known: &BTreeSet<(&str, u32)>) -> Vec<LeftOut>;
}

impl Written for TyCtxt<'_> {
    fn left_out(self, known: &BTreeSet<(&str, u32)>) -> Vec<LeftOut> {
        let modules = self
            .hir_crate_items(())
            .definitions()
            .filter(|id| self.def_kind(*id) == DefKind::Mod);
        let map = self.sess.source_map();
        let mut found = Items {
            tcx: self,
            within: String::new(),
            items: BTreeSet::new(),
        };
        let mut read = BTreeSet::new();
        for module in modules.chain([CRATE_DEF_ID]) {
            let (module, _) = self.hir_get_module(LocalModId::new_unchecked(module));
            let file = map.lookup_source_file(module.spans.inner_span.lo());
            if read.insert(file.start_pos) {
                found.read(&file);
            }
        }
        let items = found.items.into_iter();
        items
            .filter(|item| !known.contains(&(item.file.as_str(), item.line)))
            .collect()
    }
}

/// The items of the files read so far.
struct Items<'tcx> {
    tcx: TyCtxt<'tcx>,
    /// The type or trait around, with `::` behind it.
    within: String,
    items: BTreeSet<LeftOut>,
}

impl Items<'_> {
    /// Takes in what `file` holds. One that is no whole file of code, such as a piece that a build script wrote, holds
    /// nothing to tell of.
    fn read(&mut self, file: &SourceFile) {
        let Some(text) = &file.src else {
            return;
        };
        let parser = rustc_parse::new_parser_from_source_str(
            &self.tcx.sess.psess,
            file.name.clone(),
            text.to_string(),
            StripTokens::ShebangAndFrontmatter,
        );
        let mut parser = match parser {
            Ok(parser) => parser,
            Err(errors) => return errors.into_iter().for_each(|error| error.cancel()),
        };
        match parser.parse_crate_mod() {
            Ok(code) => visit::walk_crate(self, &code),
            Err(error) => error.cancel(),
        }
    }

    fn add(&mut self, name: Ident, span: Span, attributes: &AttrVec) {
        let (file, line, _) = self.tcx.lines(name.span);
        let (_, first, last) = self.tcx.lines(span);
        let first = attributes
            .iter()
            .map(|one| self.tcx.lines(one.span).1)
            .fold(first, u32::min);
        self.items.insert(LeftOut {
            file,
            line,
            first,
            last,
            name: format!("{}{name}", self.within),
        });
    }

    /// Reads what belongs to the type or trait `name`.
    fn within(&mut self, name: String, reads: impl FnOnce(&mut Self)) {
        let around = std::mem::replace(&mut self.within, name + "::");
        reads(self);
        self.within = around;
    }
}

impl Visitor<'_> for Items<'_> {
    fn visit_item(&mut self, item: &Item) {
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
            }
            ItemKind::Trait(..) => {
                if let Some(name) = item.kind.ident() {
                    self.add(name, item.span, &item.attrs);
                    self.within(name.to_string(), |items| visit::walk_item(items, item));
                }
            }
            ItemKind::Impl(of) => {
                let name = self
                    .tcx
                    .sess
                    .source_map()
                    .span_to_snippet(of.self_ty.span)
                    .unwrap_or_default();
                self.within(name, |items| visit::walk_item(items, item));
            }
            ItemKind::Mod(..) => visit::walk_item(self, item),
            _ => {}
        }
    }

    fn visit_assoc_item(&mut self, item: &AssocItem, _: AssocCtxt) {
        if matches!(item.kind, AssocItemKind::Fn(..) | AssocItemKind::Const(..))
            && let Some(name) = item.kind.ident()
        {
            self.add(name, item.span, &item.attrs);
        }
    }
}
