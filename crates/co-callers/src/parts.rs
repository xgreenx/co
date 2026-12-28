//! A Rust file by its parts, read without a compiler: what two states of it do not share.

use proc_macro2::{
    Ident,
    Span,
    TokenStream,
    TokenTree,
};
use quote::ToTokens;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ops::RangeInclusive,
};
use syn::{
    Attribute,
    ImplItem,
    ImplItemFn,
    Item,
    ItemFn,
    ItemImpl,
    ItemMacro,
    ItemMod,
    ItemTrait,
    ItemUse,
    TraitItem,
    TraitItemFn,
    UseTree,
    Visibility,
    spanned::Spanned as _,
};

/// The name of all that a `use` with a star brings in.
pub(crate) const ALL: &str = "*";

/// The parts of a file.
#[derive(Debug, Default)]
pub(crate) struct Parts {
    /// Each by what it is; several where a `cfg` picks one of them.
    parts: BTreeMap<Key, Vec<Part>>,
    /// What its `use` lines bring in.
    pub(crate) imports: BTreeSet<Import>,
}

/// A name that a file uses for something that stands elsewhere.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Import {
    /// The module inside the file where the `use` stands.
    pub(crate) module: String,
    /// The name; `_` where it is given none.
    pub(crate) name: String,
    pub(crate) path: String,
    /// What stands before the `use`.
    attributes: String,
    /// Whether other files may take it from this one.
    pub(crate) public: bool,
}

/// What a part is, whatever its text says.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Key {
    /// The modules inside the file that hold it.
    pub(crate) module: String,
    /// The head of the `impl` or the trait that holds it.
    head: String,
    /// Its name; none for what has none.
    pub(crate) name: String,
    pub(crate) kind: Kind,
}

/// The kinds of parts.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Kind {
    /// A function, a constant, a type, a trait, a macro, or an item of a trait.
    Item,
    /// An item of an `impl` of one of these types.
    Own(BTreeSet<String>),
    /// An item of an `impl` of a trait, or the whole of one that holds none.
    Stands {
        /// The last name of the trait.
        of: String,
        /// The names in the type that has it and in what the trait is given.
        types: BTreeSet<String>,
    },
    /// The call of a macro that makes items.
    Call,
    /// A module, by its attributes: its items are parts of their own.
    Module,
    /// What holds for more than its own lines.
    Rest,
}

/// A part's text and place.
#[derive(Debug)]
struct Part {
    /// Its tokens: neither how they are laid out nor what a comment says, but for one that code may read.
    text: String,
    lines: RangeInclusive<u32>,
    /// Whether a test program starts it.
    is_test: bool,
}

/// A part that two states of a file do not share.
#[derive(Debug)]
pub(crate) struct Differs<'p> {
    pub(crate) key: &'p Key,
    /// Its places before; none where it is new.
    pub(crate) was: Vec<RangeInclusive<u32>>,
    pub(crate) now: Now,
}

/// A part after the change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Now {
    /// It is gone.
    Gone,
    /// It stands there.
    There,
    /// It is a test, and was none.
    Test,
}

/// Attributes.
trait Attributes {
    /// Whether one of them hands a function to the test program.
    fn make_a_test(&self) -> bool;
}

impl Attributes for [Attribute] {
    fn make_a_test(&self) -> bool {
        self.iter().any(|one| {
            let last = one.path().segments.last();
            last.is_some_and(|last| last.ident.to_string().contains("test"))
        })
    }
}

/// The names in code.
trait Idents {
    fn idents(self) -> BTreeSet<String>;
}

impl Idents for TokenStream {
    fn idents(self) -> BTreeSet<String> {
        let (mut found, mut open) = (BTreeSet::new(), vec![self]);
        while let Some(tokens) = open.pop() {
            for token in tokens {
                match token {
                    TokenTree::Ident(name) => {
                        found.insert(name.to_string());
                    }
                    TokenTree::Group(group) => open.push(group.stream()),
                    TokenTree::Punct(_) | TokenTree::Literal(_) => {}
                }
            }
        }
        found
    }
}

/// A function that may have a comment.
trait Commented: Clone + ToTokens {
    fn attributes(&mut self) -> &mut Vec<Attribute>;

    /// Its tokens without that: nothing reads what it says.
    fn uncommented(&self) -> TokenStream {
        let mut own = self.clone();
        own.attributes().retain(|one| !one.path().is_ident("doc"));
        own.to_token_stream()
    }
}

impl Commented for ItemFn {
    fn attributes(&mut self) -> &mut Vec<Attribute> {
        &mut self.attrs
    }
}

impl Commented for ImplItemFn {
    fn attributes(&mut self) -> &mut Vec<Attribute> {
        &mut self.attrs
    }
}

impl Commented for TraitItemFn {
    fn attributes(&mut self) -> &mut Vec<Attribute> {
        &mut self.attrs
    }
}

/// Where a part stands.
#[derive(Clone, Copy)]
struct Within<'w> {
    module: &'w str,
    /// The head of the `impl` or the trait that holds it.
    head: &'w str,
}

impl Within<'_> {
    fn key(&self, name: &dyn ToString, kind: Kind) -> Key {
        Key {
            module: self.module.to_owned(),
            head: self.head.to_owned(),
            name: name.to_string(),
            kind,
        }
    }
}

impl Parts {
    /// Those of `text`; none where it does not read.
    pub(crate) fn of(text: &str) -> Option<Parts> {
        let file = text.is_shallow().then(|| syn::parse_file(text).ok())??;
        let mut parts = Parts::default();
        for one in file.attrs.iter().filter(|one| !one.path().is_ident("doc")) {
            let text = one.to_token_stream();
            let within = Within {
                module: "",
                head: "",
            };
            parts.add(within.key(&text, Kind::Rest), &text, one.span());
        }
        // Modules in modules, without a level of the call stack for each.
        let mut open = vec![(String::new(), file.items)];
        while let Some((module, items)) = open.pop() {
            for item in items {
                parts.take(&module, &item);
                if let Item::Mod(ItemMod {
                    content: Some((_, items)),
                    ident,
                    ..
                }) = item
                {
                    let inside = match module.as_str() {
                        "" => ident.to_string(),
                        module => format!("{module}::{ident}"),
                    };
                    open.push((inside, items));
                }
            }
        }
        Some(parts)
    }

    /// What `now` does not share with it.
    pub(crate) fn against<'p>(&'p self, now: &'p Parts) -> Vec<Differs<'p>> {
        let keys: BTreeSet<&Key> = self.parts.keys().chain(now.parts.keys()).collect();
        let differs = keys.into_iter().filter_map(|key| {
            let [was, is] = [self, now].map(|parts| {
                let of_key = parts.parts.get(key);
                of_key.map_or(&[][..], Vec::as_slice)
            });
            let texts = |parts: &[Part]| -> BTreeSet<String> {
                parts.iter().map(|part| part.text.clone()).collect()
            };
            if texts(was) == texts(is) {
                return None;
            }
            let is_test = |parts: &[Part]| parts.iter().any(|part| part.is_test);
            Some(Differs {
                key,
                was: was.iter().map(|part| part.lines.clone()).collect(),
                now: match is.is_empty() {
                    true => Now::Gone,
                    false if is_test(is) && !is_test(was) => Now::Test,
                    false => Now::There,
                },
            })
        });
        differs.collect()
    }

    fn add(&mut self, key: Key, text: &TokenStream, at: Span) {
        self.add_test(key, text, at, false);
    }

    fn add_test(&mut self, key: Key, text: &TokenStream, at: Span, is_test: bool) {
        let line = |line: usize| u32::try_from(line).unwrap_or(u32::MAX);
        self.parts.entry(key).or_default().push(Part {
            text: text.to_string(),
            lines: line(at.start().line)..=line(at.end().line),
            is_test,
        });
    }

    fn take(&mut self, module: &str, item: &Item) {
        let within = Within { module, head: "" };
        let name: &dyn ToString = match item {
            Item::Use(item) => return self.take_use(module, item),
            Item::Impl(item) => return self.take_impl(module, item),
            Item::Trait(item) => return self.take_trait(module, item),
            Item::Fn(own) => {
                let key = within.key(&own.sig.ident, Kind::Item);
                let is_test = own.attrs.make_a_test();
                return self.add_test(key, &own.uncommented(), own.span(), is_test);
            }
            Item::Mod(own) => {
                // Who may see it changes nothing that runs.
                let attributes = own.attrs.iter().map(ToTokens::to_token_stream);
                let key = within.key(&own.ident, Kind::Module);
                return self.add(key, &attributes.collect(), own.span());
            }
            Item::Macro(ItemMacro {
                ident: None, mac, ..
            }) => {
                let key = within.key(&mac.path.to_token_stream(), Kind::Call);
                return self.add(key, &item.to_token_stream(), item.span());
            }
            Item::Macro(ItemMacro {
                ident: Some(name), ..
            }) => name,
            Item::Const(own) => &own.ident,
            Item::Static(own) => &own.ident,
            Item::Struct(own) => &own.ident,
            Item::Enum(own) => &own.ident,
            Item::Union(own) => &own.ident,
            Item::Type(own) => &own.ident,
            other => {
                let text = other.to_token_stream();
                return self.add(within.key(&text, Kind::Rest), &text, other.span());
            }
        };
        self.add(
            within.key(name, Kind::Item),
            &item.to_token_stream(),
            item.span(),
        );
    }

    fn take_use(&mut self, module: &str, item: &ItemUse) {
        let attributes = item.attrs.iter().map(ToTokens::to_token_stream);
        let attributes: TokenStream = attributes.collect();
        let public = !matches!(item.vis, Visibility::Inherited);
        let mut open = vec![(String::new(), &item.tree)];
        while let Some((above, tree)) = open.pop() {
            let below = |name: &Ident| match above.as_str() {
                "" => name.to_string(),
                above => format!("{above}::{name}"),
            };
            // `fmt::{self}` brings in `fmt`.
            let path = |name: &Ident| match name == "self" {
                true => above.clone(),
                false => below(name),
            };
            let (name, path) = match tree {
                UseTree::Path(path) => {
                    open.push((below(&path.ident), &path.tree));
                    continue;
                }
                UseTree::Group(group) => {
                    open.extend(group.items.iter().map(|one| (above.clone(), one)));
                    continue;
                }
                UseTree::Glob(_) => (ALL.to_owned(), above),
                UseTree::Name(name) => {
                    let path = path(&name.ident);
                    let last = path.rsplit("::").next().unwrap_or(&path);
                    (last.to_owned(), path)
                }
                UseTree::Rename(name) => (name.rename.to_string(), path(&name.ident)),
            };
            self.imports.insert(Import {
                module: module.to_owned(),
                name,
                path,
                attributes: attributes.to_string(),
                public,
            });
        }
    }

    fn take_impl(&mut self, module: &str, item: &ItemImpl) {
        let head = ItemImpl {
            items: Vec::new(),
            ..item.clone()
        };
        let within = Within {
            module,
            head: &head.to_token_stream().to_string(),
        };
        let mut types = item.self_ty.to_token_stream().idents();
        let kind = match &item.trait_ {
            None => Kind::Own(types),
            Some((_, path, _)) => {
                let last = path.segments.last();
                let given = last.map(|last| last.arguments.to_token_stream());
                types.extend(given.unwrap_or_default().idents());
                Kind::Stands {
                    of: last.map_or_else(String::new, |last| last.ident.to_string()),
                    types,
                }
            }
        };
        if item.items.is_empty() {
            let text = item.to_token_stream();
            return self.add(within.key(&"", kind), &text, item.span());
        }
        for part in &item.items {
            let (name, text) = match part {
                ImplItem::Fn(own) => (own.sig.ident.to_string(), own.uncommented()),
                ImplItem::Const(own) => (own.ident.to_string(), own.to_token_stream()),
                ImplItem::Type(own) => (own.ident.to_string(), own.to_token_stream()),
                other => (String::new(), other.to_token_stream()),
            };
            self.add(within.key(&name, kind.clone()), &text, part.span());
        }
    }

    fn take_trait(&mut self, module: &str, item: &ItemTrait) {
        let head = ItemTrait {
            items: Vec::new(),
            ..item.clone()
        };
        let within = Within { module, head: "" };
        // The line of its name: its items stand on others.
        self.add(
            within.key(&item.ident, Kind::Item),
            &head.to_token_stream(),
            item.ident.span(),
        );
        let within = Within {
            module,
            head: &item.ident.to_string(),
        };
        for part in &item.items {
            let (name, text) = match part {
                TraitItem::Fn(own) => (own.sig.ident.to_string(), own.uncommented()),
                TraitItem::Const(own) => (own.ident.to_string(), own.to_token_stream()),
                TraitItem::Type(own) => (own.ident.to_string(), own.to_token_stream()),
                other => (String::new(), other.to_token_stream()),
            };
            self.add(within.key(&name, Kind::Item), &text, part.span());
        }
    }
}

/// How deep a text may be nested for the parser, which takes a part of the stack for each level.
const DEEPEST: u32 = 128;

/// A text of code.
trait Shallow {
    /// Whether its brackets, those in its texts counted too, stand no deeper than the parser may go.
    fn is_shallow(&self) -> bool;
}

impl Shallow for str {
    fn is_shallow(&self) -> bool {
        let mut depth = 0_u32;
        self.bytes().all(|byte| {
            match byte {
                b'(' | b'[' | b'{' | b'<' => depth += 1,
                b')' | b']' | b'}' | b'>' => depth = depth.saturating_sub(1),
                _ => {}
            }
            depth <= DEEPEST
        })
    }
}
