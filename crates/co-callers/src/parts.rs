//! A Rust file by its parts, read without a compiler: what two states of it do not share.

use proc_macro2::{
    Group,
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
    mem,
    ops::RangeInclusive,
    thread,
};
use syn::{
    Attribute,
    Block,
    ImplItem,
    ImplItemFn,
    Item,
    ItemFn,
    ItemImpl,
    ItemMacro,
    ItemMod,
    ItemTrait,
    ItemUse,
    Signature,
    TraitItem,
    TraitItemFn,
    UseTree,
    spanned::Spanned as _,
    visit::Visit,
};

/// The parts of a file.
#[derive(Debug, Default)]
pub(crate) struct Parts {
    /// Each by what it is; several where a `cfg` picks one of them.
    parts: BTreeMap<Key, Vec<Part>>,
    /// What its `use` lines bring in, a name each.
    pub(crate) imports: BTreeSet<Import>,
}

/// The lines of each function, type, constant and macro of a Rust file, in its order, with the comment and the attributes above.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RustItems(pub Vec<RangeInclusive<u32>>);

impl RustItems {
    /// Those of `text`; none where it does not read.
    pub fn of(text: &str) -> RustItems {
        let parts = Parts::of(text).unwrap_or_default();
        let items = parts.parts.into_iter();
        let items = items.filter(|(key, _)| key.kind == Kind::Item);
        let mut lines: Vec<RangeInclusive<u32>> = items
            .flat_map(|(_, parts)| parts.into_iter().map(|part| part.lines))
            .collect();
        lines.sort_by_key(|lines| (*lines.start(), *lines.end()));
        RustItems(lines)
    }
}

/// A name that a file uses for something that stands elsewhere.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Import {
    /// The module inside the file where the `use` stands, what stands before it, the path and the name.
    place: [String; 4],
    /// Whether it may stand for some builds alone: the compiler may not have met it.
    pub(crate) is_for_some: bool,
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
    /// An `impl` that holds nothing.
    Empty {
        /// Whether it may stand for some builds alone, by its attributes or by a module inside the file.
        is_for_some: bool,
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
    /// The same of a function without its body; none where that holds an item, or where its value may choose a type.
    head: Option<String>,
    /// The macros that it calls, each with what it is given: one of them may write an item.
    calls: BTreeSet<String>,
    /// Whether an attribute may write other code out of it.
    is_rewritten: bool,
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
    /// Whether it was a test in each of these places.
    pub(crate) was_test: bool,
    /// Its places after.
    pub(crate) is: Vec<RangeInclusive<u32>>,
    pub(crate) now: Now,
    /// Whether no code outside of it can mean something else by it: the bodies of functions differ alone, or it is a test,
    /// which nobody calls.
    pub(crate) is_alone: bool,
}

/// A part after the change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Now {
    /// It is gone.
    Gone,
    /// It stands there.
    There,
    /// It is a test.
    Test,
}

/// Attributes.
trait Attributes {
    /// Whether one of them hands a function to the test program.
    fn make_a_test(&self) -> bool;

    /// Whether one of them is a macro, which may write other code out of what it stands at.
    fn rewrite(&self) -> bool;

    /// Whether one of them may have the compiler leave out what it stands at.
    fn choose_builds(&self) -> bool;
}

impl Attributes for [Attribute] {
    fn make_a_test(&self) -> bool {
        self.iter().any(|one| {
            let last = one.path().segments.last();
            last.is_some_and(|last| last.ident.to_string().contains("test"))
        })
    }

    fn rewrite(&self) -> bool {
        self.iter().any(|one| {
            let first = one.path().segments.first();
            !first.is_some_and(|first| PLAIN.contains(&first.ident.to_string().as_str()))
        })
    }

    fn choose_builds(&self) -> bool {
        self.iter()
            .any(|one| one.path().is_ident("cfg") || one.path().is_ident("cfg_attr"))
    }
}

/// The attributes of the compiler and its tools that leave the code at which they stand as it is written.
const PLAIN: [&str; 22] = [
    "allow",
    "automatically_derived",
    "cfg",
    "clippy",
    "cold",
    "deny",
    "deprecated",
    "diagnostic",
    "doc",
    "expect",
    "export_name",
    "forbid",
    "ignore",
    "inline",
    "link_section",
    "must_use",
    "no_mangle",
    "rustfmt",
    "should_panic",
    "target_feature",
    "track_caller",
    "warn",
];
/// The macros of the standard library that write an expression and no item.
const EXPRESSIONS: [&str; 26] = [
    "assert",
    "assert_eq",
    "assert_ne",
    "column",
    "concat",
    "dbg",
    "debug_assert",
    "debug_assert_eq",
    "debug_assert_ne",
    "eprint",
    "eprintln",
    "file",
    "format",
    "format_args",
    "line",
    "matches",
    "panic",
    "print",
    "println",
    "stringify",
    "todo",
    "unimplemented",
    "unreachable",
    "vec",
    "write",
    "writeln",
];

/// Code as its words and marks.
trait Calls {
    /// The macros that it calls and that may write an item, each with what it is given: of those inside one another the
    /// outermost alone, whose text holds the others. It is the whole code where a macro of the standard library is given an
    /// `impl`.
    fn calls(self) -> BTreeSet<String>;

    /// What stands in brackets in it, but for what stands in brackets there, each with the macro that is given it.
    fn groups(self) -> Vec<(Option<String>, Group)>;

    /// Whether an `impl` stands in it outside of brackets.
    fn has_impl(&self) -> bool;
}

impl Calls for TokenStream {
    fn calls(self) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut open = vec![(false, self.clone())];
        while let Some((is_given, code)) = open.pop() {
            if is_given && code.has_impl() {
                return BTreeSet::from([self.to_string()]);
            }
            for (called, given) in code.groups() {
                let is_plain = |name: &String| EXPRESSIONS.contains(&name.as_str());
                match called {
                    Some(name) if !is_plain(&name) => {
                        found.insert(format!("{name}!{given}"));
                    }
                    called => open.push((is_given || called.is_some(), given.stream())),
                }
            }
        }
        found
    }

    fn groups(self) -> Vec<(Option<String>, Group)> {
        let mut groups = Vec::new();
        let mut name: Option<String> = None;
        let mut is_call = false;
        for token in self {
            match token {
                TokenTree::Group(given) => {
                    groups.push((name.take().filter(|_| is_call), given));
                }
                TokenTree::Punct(mark) if mark.as_char() == '!' && name.is_some() => {
                    is_call = true;
                    continue;
                }
                TokenTree::Ident(ident) => name = Some(ident.to_string()),
                TokenTree::Punct(_) | TokenTree::Literal(_) => name = None,
            }
            is_call = false;
        }
        groups
    }

    fn has_impl(&self) -> bool {
        let mut tokens = self.clone().into_iter();
        tokens.any(|token| matches!(token, TokenTree::Ident(ident) if ident == "impl"))
    }
}

/// A function, wherever it stands.
struct Function {
    attributes: Vec<Attribute>,
    /// What stands between them and its signature.
    before: TokenStream,
    signature: Signature,
    body: Option<Block>,
    at: Span,
}

impl Function {
    /// Its tokens with this `body`, without a comment: nothing reads what it says.
    fn uncommented(&self, body: Option<&Block>) -> TokenStream {
        let read = self.attributes.iter();
        let read = read.filter(|one| !one.path().is_ident("doc"));
        let mut tokens: TokenStream = read.map(ToTokens::to_token_stream).collect();
        tokens.extend(self.before.clone());
        self.signature.to_tokens(&mut tokens);
        body.to_tokens(&mut tokens);
        tokens
    }

    /// The same without its body; none where that holds an item, where there is none, or where its value may stand in a type.
    fn head(&self) -> Option<TokenStream> {
        if self.signature.constness.is_some() {
            return None;
        }
        let mut items = Items(false);
        items.visit_block(self.body.as_ref()?);
        (!items.0).then(|| self.uncommented(None))
    }
}

/// Whether there is an item in the code that it visits.
struct Items(bool);

impl Visit<'_> for Items {
    fn visit_item(&mut self, _: &Item) {
        self.0 = true;
    }
}

impl From<&ItemFn> for Function {
    fn from(own: &ItemFn) -> Function {
        Function {
            attributes: own.attrs.clone(),
            before: own.vis.to_token_stream(),
            signature: own.sig.clone(),
            body: Some((*own.block).clone()),
            at: own.span(),
        }
    }
}

impl From<&ImplItemFn> for Function {
    fn from(own: &ImplItemFn) -> Function {
        let mut before = own.vis.to_token_stream();
        own.defaultness.to_tokens(&mut before);
        Function {
            attributes: own.attrs.clone(),
            before,
            signature: own.sig.clone(),
            body: Some(own.block.clone()),
            at: own.span(),
        }
    }
}

impl From<&TraitItemFn> for Function {
    fn from(own: &TraitItemFn) -> Function {
        Function {
            attributes: own.attrs.clone(),
            before: TokenStream::new(),
            signature: own.sig.clone(),
            body: own.default.clone(),
            at: own.span(),
        }
    }
}

/// Where a part stands.
#[derive(Clone, Copy)]
struct Within<'w> {
    module: &'w str,
    /// The head of the `impl` or the trait that holds it.
    head: &'w str,
    /// Whether an attribute around it may write other code out of it.
    is_rewritten: bool,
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
    /// Those of `text`; none where it does not read or is too long. They are read on a stack that fits any text of its length,
    /// however deep it is nested: no caller could catch the end of one.
    pub(crate) fn of(text: &str) -> Option<Parts> {
        let stack = (text.signs() + 64).checked_mul(FOR_A_SIGN)?;
        if stack > LARGEST_STACK {
            return None;
        }
        thread::scope(|scope| {
            let reader = thread::Builder::new().stack_size(stack);
            let reader = reader.spawn_scoped(scope, || Parts::read(text)).ok()?;
            reader.join().ok()?
        })
    }

    fn read(text: &str) -> Option<Parts> {
        let file = syn::parse_file(text).ok()?;
        let mut parts = Parts::default();
        for one in file.attrs.iter().filter(|one| !one.path().is_ident("doc")) {
            let text = one.to_token_stream();
            let within = Within {
                module: "",
                head: "",
                is_rewritten: false,
            };
            parts.add(within.key(&text, Kind::Rest), &text, one.span());
        }
        // Modules in modules, without a level of the call stack for each.
        let mut open = vec![(String::new(), false, file.items)];
        while let Some((module, is_rewritten, items)) = open.pop() {
            if module.matches("::").count() > DEEPEST_MODULE {
                return None;
            }
            for item in items {
                parts.take(&module, is_rewritten, &item);
                if let Item::Mod(ItemMod {
                    content: Some((_, items)),
                    ident,
                    attrs,
                    ..
                }) = item
                {
                    let inside = match module.as_str() {
                        "" => ident.to_string(),
                        module => format!("{module}::{ident}"),
                    };
                    open.push((inside, is_rewritten || attrs.rewrite(), items));
                }
            }
        }
        if file.attrs.choose_builds() {
            let imports = mem::take(&mut parts.imports).into_iter();
            parts.imports = imports
                .map(|import| Import {
                    is_for_some: true,
                    ..import
                })
                .collect();
        }
        Some(parts)
    }

    /// The functions that a test program starts.
    pub(crate) fn tests(&self) -> impl Iterator<Item = &Key> {
        let tests = self
            .parts
            .iter()
            .filter(|(_, parts)| parts.iter().any(|part| part.is_test));
        tests.map(|(key, _)| key)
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
            let heads = |parts: &[Part]| -> Option<BTreeSet<String>> {
                parts.iter().map(|part| part.head.clone()).collect()
            };
            let calls = |parts: &[Part]| -> BTreeSet<String> {
                parts.iter().flat_map(|part| part.calls.clone()).collect()
            };
            let are_tests = |parts: &[Part]| {
                !parts.is_empty() && parts.iter().all(|part| part.is_test)
            };
            let is_rewritten = was.iter().chain(is).any(|part| part.is_rewritten);
            let is_alone = match (heads(was), heads(is)) {
                (Some(before), Some(after)) => {
                    let of_a_test = are_tests(was) && are_tests(is);
                    let in_bodies = before == after && !is_rewritten;
                    calls(is).is_subset(&calls(was)) && (of_a_test || in_bodies)
                }
                _ => false,
            };
            Some(Differs {
                key,
                was: was.iter().map(|part| part.lines.clone()).collect(),
                was_test: are_tests(was),
                is: is.iter().map(|part| part.lines.clone()).collect(),
                is_alone,
                now: match is.is_empty() {
                    true => Now::Gone,
                    false if is_test(is) => Now::Test,
                    false => Now::There,
                },
            })
        });
        differs.collect()
    }

    fn add(&mut self, key: Key, text: &TokenStream, at: Span) {
        let line = |line: usize| u32::try_from(line).unwrap_or(u32::MAX);
        self.parts.entry(key).or_default().push(Part {
            text: text.to_string(),
            head: None,
            calls: BTreeSet::new(),
            is_rewritten: true,
            lines: line(at.start().line)..=line(at.end().line),
            is_test: false,
        });
    }

    fn add_function(&mut self, within: Within<'_>, own: &Function, is_test: bool) {
        let key = within.key(&own.signature.ident, Kind::Item);
        let whole = own.uncommented(own.body.as_ref());
        self.add(key.clone(), &whole, own.at);
        if let Some(part) = self.parts.get_mut(&key).and_then(|own| own.last_mut()) {
            part.head = own.head().map(|head| head.to_string());
            part.calls = whole.calls();
            part.is_rewritten = within.is_rewritten || own.attributes.rewrite();
            part.is_test = is_test;
        }
    }

    fn take(&mut self, module: &str, is_rewritten: bool, item: &Item) {
        let within = Within {
            module,
            head: "",
            is_rewritten,
        };
        let name: &dyn ToString = match item {
            Item::Use(item) => return self.take_use(module, item),
            Item::Impl(item) => return self.take_impl(within, item),
            Item::Trait(item) => return self.take_trait(within, item),
            Item::Fn(own) => {
                return self.add_function(within, &own.into(), own.attrs.make_a_test());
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
        let before = format!("{attributes} {}", item.vis.to_token_stream());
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
                UseTree::Glob(_) => ("*".to_owned(), above),
                UseTree::Name(name) => (name.ident.to_string(), path(&name.ident)),
                UseTree::Rename(name) => (name.rename.to_string(), path(&name.ident)),
            };
            let module = module.to_owned();
            self.imports.insert(Import {
                is_for_some: !module.is_empty() || item.attrs.choose_builds(),
                place: [module, before.clone(), path, name],
            });
        }
    }

    fn take_impl(&mut self, around: Within<'_>, item: &ItemImpl) {
        let head = ItemImpl {
            items: Vec::new(),
            ..item.clone()
        };
        let within = Within {
            head: &head.to_token_stream().to_string(),
            is_rewritten: around.is_rewritten || item.attrs.rewrite(),
            ..around
        };
        if item.items.is_empty() {
            let text = item.to_token_stream();
            let is_for_some = !around.module.is_empty() || item.attrs.choose_builds();
            let kind = Kind::Empty { is_for_some };
            return self.add(within.key(&"", kind), &text, item.span());
        }
        for part in &item.items {
            let (name, text) = match part {
                ImplItem::Fn(own) => {
                    self.add_function(within, &own.into(), false);
                    continue;
                }
                ImplItem::Const(own) => (own.ident.to_string(), own.to_token_stream()),
                ImplItem::Type(own) => (own.ident.to_string(), own.to_token_stream()),
                other => (String::new(), other.to_token_stream()),
            };
            self.add(within.key(&name, Kind::Item), &text, part.span());
        }
    }

    fn take_trait(&mut self, around: Within<'_>, item: &ItemTrait) {
        let head = ItemTrait {
            items: Vec::new(),
            ..item.clone()
        };
        // The line of its name: its items stand on others.
        self.add(
            around.key(&item.ident, Kind::Item),
            &head.to_token_stream(),
            item.ident.span(),
        );
        let within = Within {
            head: &item.ident.to_string(),
            is_rewritten: around.is_rewritten || item.attrs.rewrite(),
            ..around
        };
        for part in &item.items {
            let (name, text) = match part {
                TraitItem::Fn(own) => {
                    self.add_function(within, &own.into(), false);
                    continue;
                }
                TraitItem::Const(own) => (own.ident.to_string(), own.to_token_stream()),
                TraitItem::Type(own) => (own.ident.to_string(), own.to_token_stream()),
                other => (String::new(), other.to_token_stream()),
            };
            self.add(within.key(&name, Kind::Item), &text, part.span());
        }
    }
}

/// How deep modules may stand in one another: the key of each part holds the names of all around it.
const DEEPEST_MODULE: usize = 100;
/// The stack that the parser takes at most for a sign of the text: one alone, such as a `!`, takes it a level down.
const FOR_A_SIGN: usize = 64 * 1024;
/// The largest stack that it gets, of which a text takes what its depth needs: enough for 130,000 signs.
const LARGEST_STACK: usize = 8 * 1024 * 1024 * 1024;

/// A text of code.
trait Signs {
    /// How many words and marks it has at most, those in its texts and comments counted too.
    fn signs(&self) -> usize;
}

impl Signs for str {
    fn signs(&self) -> usize {
        let is_word =
            |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii();
        let mut in_word = false;
        let begins = self.bytes().filter(|byte| {
            let was_in_word = mem::replace(&mut in_word, is_word(*byte));
            !byte.is_ascii_whitespace() && !(in_word && was_in_word)
        });
        begins.count()
    }
}
