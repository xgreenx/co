//! What the attributes of an item say.

use proc_macro2::{
    TokenStream,
    TokenTree,
};
use std::collections::BTreeSet;
use syn::{
    Attribute,
    Meta,
};

/// The attributes of an item.
pub(crate) trait Attributes {
    /// The bare words inside the attributes called `name`, also where a `cfg_attr` sets them.
    fn words(&self, name: &str) -> BTreeSet<String>;
    /// Whether the item is compiled for tests alone.
    fn for_tests(&self) -> bool;
}

impl Attributes for [Attribute] {
    fn words(&self, name: &str) -> BTreeSet<String> {
        let mut words = BTreeSet::new();
        for attribute in self {
            let Meta::List(list) = &attribute.meta else {
                continue;
            };
            let conditional = attribute.path().is_ident("cfg_attr");
            if conditional || attribute.path().is_ident(name) {
                let within = conditional.then_some(name);
                list.tokens.clone().gather(within, &mut words);
            }
        }
        words
    }

    fn for_tests(&self) -> bool {
        let on = self.words("cfg");
        on.contains("test") && !on.contains("not")
            || self.iter().any(|one| {
                let last = one.path().segments.last();
                last.is_some_and(|last| last.ident == "test")
            })
    }
}

/// Reads the bare words of an attribute.
trait Gathers {
    /// Adds them to `words`; where `within` names an attribute, those alone that stand in its brackets.
    fn gather(self, within: Option<&str>, words: &mut BTreeSet<String>);
}

impl Gathers for TokenStream {
    fn gather(self, within: Option<&str>, words: &mut BTreeSet<String>) {
        let mut last = None;
        for token in self {
            match token {
                TokenTree::Ident(word) => {
                    let word = word.to_string();
                    if within.is_none() {
                        words.insert(word.clone());
                    }
                    last = Some(word);
                }
                TokenTree::Group(group) => {
                    let within = within.filter(|name| last.as_deref() != Some(*name));
                    group.stream().gather(within, words);
                }
                TokenTree::Punct(_) | TokenTree::Literal(_) => last = None,
            }
        }
    }
}
