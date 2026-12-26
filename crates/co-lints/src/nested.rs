//! Code that is nested too deep, by the rule of clippy's `excessive_nesting`.

use crate::{
    change::Edited,
    find::Find,
};
use syn::{
    Block,
    ImplItemFn,
    ItemFn,
    ItemImpl,
    ItemMod,
    ItemTrait,
    TraitItemFn,
    spanned::Spanned as _,
    visit::{
        self,
        Visit,
    },
};

impl Edited<'_> {
    /// The blocks that the change brings more than `bound` levels deep. Each block is a level, and so is a trait, an `impl`
    /// or a module around it; of blocks in one another past the bound the outermost is named.
    pub(crate) fn nested_past(&self, bound: usize) -> Result<Vec<Find>, String> {
        self.new_finds(|file| {
            let mut nesting = Nesting {
                bound,
                level: 0,
                function: None,
                finds: Vec::new(),
            };
            nesting.visit_file(file);
            nesting.finds
        })
    }
}

/// A walk through a file.
struct Nesting {
    bound: usize,
    /// How deep the walk stands.
    level: usize,
    /// The function it is in.
    function: Option<String>,
    finds: Vec<Find>,
}

impl Nesting {
    /// Walks what stands one level deeper.
    fn deeper(&mut self, walk: impl FnOnce(&mut Self)) {
        self.level += 1;
        walk(self);
        self.level -= 1;
    }

    /// Walks the function `name`.
    fn within(&mut self, name: String, walk: impl FnOnce(&mut Self)) {
        let around = self.function.replace(name);
        walk(self);
        self.function = around;
    }
}

impl<'ast> Visit<'ast> for Nesting {
    fn visit_block(&mut self, block: &'ast Block) {
        self.deeper(|walk| {
            if walk.level <= walk.bound {
                return visit::visit_block(walk, block);
            }
            let of = walk.function.as_deref().unwrap_or("a constant");
            walk.finds.push(Find {
                line: block.span().start().line,
                key: of.to_owned(),
                says: format!(
                    "a block in `{of}` stands more than {} levels deep",
                    walk.bound
                ),
            });
        });
    }

    fn visit_item_mod(&mut self, item: &'ast ItemMod) {
        self.deeper(|walk| visit::visit_item_mod(walk, item));
    }

    fn visit_item_impl(&mut self, item: &'ast ItemImpl) {
        self.deeper(|walk| visit::visit_item_impl(walk, item));
    }

    fn visit_item_trait(&mut self, item: &'ast ItemTrait) {
        self.deeper(|walk| visit::visit_item_trait(walk, item));
    }

    fn visit_item_fn(&mut self, item: &'ast ItemFn) {
        self.within(item.sig.ident.to_string(), |walk| {
            visit::visit_item_fn(walk, item);
        });
    }

    fn visit_impl_item_fn(&mut self, item: &'ast ImplItemFn) {
        self.within(item.sig.ident.to_string(), |walk| {
            visit::visit_impl_item_fn(walk, item);
        });
    }

    fn visit_trait_item_fn(&mut self, item: &'ast TraitItemFn) {
        self.within(item.sig.ident.to_string(), |walk| {
            visit::visit_trait_item_fn(walk, item);
        });
    }
}
