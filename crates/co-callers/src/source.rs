//! The items of a crate's source, as they stand there: what each is, on which lines, and what the names around it mean.

use crate::Place;
use proc_macro2::{
    Span,
    TokenStream,
    TokenTree,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ops::RangeInclusive,
    slice,
};
use syn::{
    Attribute,
    Ident,
    ImplItem,
    Item,
    Meta,
    Pat,
    Path,
    Token,
    TraitItem,
    Type,
    UseTree,
    parse::ParseStream,
    punctuated::Punctuated,
    spanned::Spanned,
    visit::{
        self,
        Visit,
    },
};

use crate::texts::Texts;

/// A program, library or test program of a package.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Target {
    /// The package.
    pub(crate) package: String,
    /// The crate's name, as code writes it.
    pub(crate) name: String,
    /// Its first file, by its path in the repository.
    pub(crate) root: String,
    /// Whether other crates can name its items.
    pub(crate) library: bool,
}

/// An item of the source.
#[derive(Debug)]
pub(crate) struct Defined {
    /// Its symbol, in the form of [`crate::symbol::Symbol`].
    pub(crate) symbol: String,
    /// The line that holds its name.
    pub(crate) at: Place,
    /// All its lines, from its comment's.
    pub(crate) lines: RangeInclusive<u32>,
    /// Whether it is code that the compiler lowers.
    pub(crate) body: bool,
}

/// A path that the source writes where the compiler's list says nothing: in a field, a variant, the head of an `impl`
/// or a pattern.
#[derive(Debug)]
pub(crate) struct Written {
    /// The module it stands in.
    pub(crate) module: Vec<String>,
    /// Its parts.
    pub(crate) path: Vec<String>,
    /// Whether it calls a macro.
    pub(crate) called: bool,
    /// Where.
    pub(crate) at: Place,
}

/// What a name in a module means.
#[derive(Debug)]
pub(crate) enum Meant {
    /// A module inside it.
    Module,
    /// An item of its own, by its symbol.
    Item(String),
    /// What a `use` or a type's other name leads to.
    Other(Vec<String>),
}

/// A module.
#[derive(Debug, Default)]
pub(crate) struct Module {
    /// Each name in it. A type and a function may share one.
    pub(crate) names: BTreeMap<String, Vec<Meant>>,
    /// The paths whose names all stand in it, by `use …::*`.
    pub(crate) globs: Vec<Vec<String>>,
}

/// An `impl`.
#[derive(Debug)]
pub(crate) struct Impl {
    /// The module it stands in.
    pub(crate) module: Vec<String>,
    /// The path of its type; none for one that is no path, such as a slice.
    pub(crate) of: Option<Vec<String>>,
    /// The trait's bare name, and the bare name of each type that it is generic over; empty for a parameter of the `impl`
    /// and for a type without a path.
    pub(crate) implemented: Option<(String, Vec<String>)>,
    /// The symbol of each function and constant in it, by its name.
    pub(crate) items: BTreeMap<String, String>,
}

/// A macro's call outside a function, which may define items.
#[derive(Debug)]
pub(crate) struct Made {
    /// The module it stands in.
    pub(crate) module: Vec<String>,
    /// The words in it.
    pub(crate) words: BTreeSet<String>,
    /// Where it begins.
    pub(crate) at: Place,
    /// Its lines.
    pub(crate) lines: RangeInclusive<u32>,
    /// The macro's own name.
    pub(crate) by: String,
    /// The types that its text defines.
    pub(crate) types: Vec<Place>,
}

/// The source of a target.
#[derive(Debug, Default)]
pub(crate) struct Source {
    /// Its items.
    pub(crate) defined: Vec<Defined>,
    /// Its modules, by their path below the crate.
    pub(crate) modules: BTreeMap<Vec<String>, Module>,
    /// Its `impl`s.
    pub(crate) impls: Vec<Impl>,
    /// The paths it writes.
    pub(crate) written: Vec<Written>,
    /// What the macros that it defines derive, by the macro's name.
    pub(crate) derived: BTreeMap<String, Vec<String>>,
    /// The macros it calls between its items.
    pub(crate) made: Vec<Made>,
    /// The files that are not there or do not parse, each with why.
    pub(crate) unread: Vec<(String, String)>,
    /// The files it is made of.
    pub(crate) files: BTreeSet<String>,
}

impl Source {
    /// That of `target`, from its first file on, where `texts` are the repository's files.
    pub(crate) fn of(target: &Target, texts: &Texts) -> Source {
        let mut source = Source::default();
        source.modules.insert(Vec::new(), Module::default());
        let folder = folder(&target.root).to_owned();
        Walk {
            source: &mut source,
            texts,
            before: format!("rust-analyzer cargo {} {} ", target.package, target.name),
            file: target.root.clone(),
            folder,
            module: Vec::new(),
        }
        .file();
        source
    }
}

/// The folder that holds `file`.
fn folder(file: &str) -> &str {
    file.rsplit_once('/').map_or("", |(folder, _)| folder)
}

/// A file or module being read.
struct Walk<'w> {
    source: &'w mut Source,
    texts: &'w Texts,
    /// What each symbol begins with.
    before: String,
    file: String,
    /// Where the files of the modules in it stand.
    folder: String,
    module: Vec<String>,
}

impl Walk<'_> {
    /// Reads the whole file; one that is not there belongs to code that is off.
    fn file(&mut self) {
        let Some(text) = self.texts.get(&self.file) else {
            return;
        };
        if !self.source.files.insert(self.file.clone()) {
            return;
        }
        match syn::parse_file(text) {
            Ok(file) => self.items(&file.items),
            Err(error) => {
                let why = format!("line {}: {error}", error.span().start().line);
                self.source.unread.push((self.file.clone(), why));
            }
        }
    }

    fn items(&mut self, items: &[Item]) {
        for item in items {
            self.item(item);
        }
    }

    fn at(&self, span: Span) -> Place {
        Place {
            file: self.file.clone(),
            line: line(span.start().line),
        }
    }

    /// The symbol of `name`, which ends with what kind of name it is.
    fn symbol(&self, name: &str) -> String {
        let modules: String = self
            .module
            .iter()
            .map(|module| format!("{module}/"))
            .collect();
        format!("{}{modules}{name}", self.before)
    }

    /// Takes in the item `symbol`.
    fn define(
        &mut self,
        symbol: String,
        ident: &Ident,
        whole: &impl Spanned,
        body: bool,
    ) {
        let whole = whole.span();
        self.source.defined.push(Defined {
            symbol,
            at: self.at(ident.span()),
            lines: line(whole.start().line)..=line(whole.end().line),
            body,
        });
    }

    fn names(&mut self) -> &mut Module {
        self.source.modules.entry(self.module.clone()).or_default()
    }

    fn mean(&mut self, name: &Ident, meant: Meant) {
        self.names()
            .names
            .entry(name.to_string())
            .or_default()
            .push(meant);
    }

    /// An item that stands in the module by its own name.
    fn own(
        &mut self,
        ident: &Ident,
        ends: &str,
        whole: &impl Spanned,
        body: bool,
    ) -> String {
        let symbol = self.symbol(&format!("{ident}{ends}"));
        self.define(symbol.clone(), ident, whole, body);
        self.mean(ident, Meant::Item(symbol.clone()));
        symbol
    }

    /// Notes each path that `part` writes.
    fn write(&mut self, part: impl FnOnce(&mut Paths)) {
        let mut paths = Paths::default();
        part(&mut paths);
        for (path, line) in paths.0 {
            self.source.written.push(Written {
                module: self.module.clone(),
                path,
                called: false,
                at: Place {
                    file: self.file.clone(),
                    line,
                },
            });
        }
    }

    fn item(&mut self, item: &Item) {
        match item {
            Item::Fn(function) => {
                self.own(&function.sig.ident, "().", function, true);
                self.write(|paths| paths.visit_block(&function.block));
            }
            Item::Const(constant) => {
                self.own(&constant.ident, ".", constant, true);
            }
            Item::Static(held) => {
                self.own(&held.ident, ".", held, true);
            }
            Item::Struct(whole) => {
                self.own(&whole.ident, "#", whole, false);
                self.derives(&whole.attrs);
                self.write(|paths| paths.visit_fields(&whole.fields));
            }
            Item::Union(whole) => {
                self.own(&whole.ident, "#", whole, false);
                self.write(|paths| paths.visit_fields_named(&whole.fields));
            }
            Item::Enum(whole) => {
                let symbol = self.own(&whole.ident, "#", whole, false);
                self.derives(&whole.attrs);
                for variant in &whole.variants {
                    self.define(
                        format!("{symbol}{}#", variant.ident),
                        &variant.ident,
                        variant,
                        false,
                    );
                    self.write(|paths| paths.visit_fields(&variant.fields));
                }
            }
            Item::Type(other) => {
                self.own(&other.ident, "#", other, false);
                if let Some(path) = other.ty.spelled_path() {
                    self.mean(&other.ident, Meant::Other(path));
                }
                self.write(|paths| paths.visit_type(&other.ty));
            }
            Item::Trait(whole) => self.whole_trait(whole),
            Item::Impl(whole) => self.whole_impl(whole),
            Item::Use(used) => self.used(&used.tree, &mut Vec::new()),
            Item::Mod(module) => self.inner(module),
            Item::Macro(called) => match &called.ident {
                Some(name) => {
                    self.own(name, "!", called, false);
                    let mut derived = Vec::new();
                    derives_in(called.mac.tokens.clone(), &mut derived);
                    self.source.derived.insert(name.to_string(), derived);
                }
                None => {
                    let mut words = BTreeSet::new();
                    collect(called.mac.tokens.clone(), &mut words);
                    self.source.written.push(Written {
                        module: self.module.clone(),
                        path: parts(&called.mac.path),
                        called: true,
                        at: self.at(called.mac.path.span()),
                    });
                    // Its text may be items as they are, to which the macro adds something.
                    let known = self.source.defined.len();
                    if let Ok(file) = called.mac.parse_body::<syn::File>() {
                        self.items(&file.items);
                    }
                    let types = self.source.defined.iter().skip(known);
                    let types = types
                        .filter(|one| one.symbol.ends_with('#'))
                        .map(|one| one.at.clone());
                    let types = types.collect();
                    self.source.made.push(Made {
                        types,
                        by: parts(&called.mac.path).pop().unwrap_or_default(),
                        module: self.module.clone(),
                        words,
                        at: self.at(called.mac.path.span()),
                        lines: line(called.span().start().line)
                            ..=line(called.span().end().line),
                    });
                }
            },
            _ => {}
        }
    }

    fn whole_trait(&mut self, whole: &syn::ItemTrait) {
        let symbol = self.own(&whole.ident, "#", whole, false);
        let mut items = BTreeMap::new();
        for item in &whole.items {
            let (ident, ends, body) = match item {
                TraitItem::Fn(function) => {
                    (&function.sig.ident, "().", function.default.is_some())
                }
                TraitItem::Const(constant) => {
                    (&constant.ident, ".", constant.default.is_some())
                }
                _ => continue,
            };
            let symbol = format!("{symbol}{ident}{ends}");
            self.define(symbol.clone(), ident, item, body);
            items.insert(ident.to_string(), symbol);
        }
        // Who names a function by the trait means the trait's own one.
        self.source.impls.push(Impl {
            module: self.module.clone(),
            of: Some(vec!["self".to_owned(), whole.ident.to_string()]),
            implemented: None,
            items,
        });
    }

    fn whole_impl(&mut self, whole: &syn::ItemImpl) {
        let written = |tokens: &str| {
            let text = tokens.split_whitespace().collect::<String>();
            let plain = text
                .chars()
                .all(|letter| letter.is_alphanumeric() || letter == '_');
            if plain { text } else { format!("`{text}`") }
        };
        let of = written(&text(&whole.self_ty));
        let mut head = self.symbol(&format!("impl#[{of}]"));
        if let Some((implemented, _)) = &whole.trait_ {
            head.push_str(&format!("[{}]", written(&text(implemented))));
        }
        let mut items = BTreeMap::new();
        let known = self.source.written.len();
        for item in &whole.items {
            let (ident, ends, body) = match item {
                ImplItem::Fn(function) => (&function.sig.ident, "().", true),
                ImplItem::Const(constant) => (&constant.ident, ".", true),
                ImplItem::Type(kind) => (&kind.ident, "#", false),
                _ => continue,
            };
            let symbol = format!("{head}{ident}{ends}");
            self.define(symbol.clone(), ident, item, body);
            match item {
                ImplItem::Fn(function) => {
                    self.write(|paths| paths.visit_block(&function.block))
                }
                ImplItem::Type(kind) => self.write(|paths| paths.visit_type(&kind.ty)),
                _ => {}
            }
            items.insert(ident.to_string(), symbol);
        }
        let of = whole.self_ty.spelled_path();
        for written in self.source.written.iter_mut().skip(known) {
            if let (Some("Self"), Some(of)) =
                (written.path.first().map(String::as_str), &of)
            {
                written.path.splice(..1, of.iter().cloned());
            }
        }
        self.source.impls.push(Impl {
            module: self.module.clone(),
            of,
            implemented: whole.trait_.as_ref().and_then(|(implemented, _)| {
                let last = implemented.segments.last()?;
                let syn::PathArguments::AngleBracketed(over) = &last.arguments else {
                    return Some((last.ident.to_string(), Vec::new()));
                };
                let own = |name: &String| {
                    whole.generics.type_params().any(|own| own.ident == *name)
                };
                let over = over.args.iter().filter_map(|over| match over {
                    syn::GenericArgument::Type(of) => {
                        let name = of.spelled_path().and_then(|mut path| path.pop());
                        Some(name.filter(|name| !own(name)).unwrap_or_default())
                    }
                    _ => None,
                });
                Some((last.ident.to_string(), over.collect()))
            }),
            items,
        });
    }

    /// Notes clap's traits among those that `attrs` derive.
    fn derives(&mut self, attrs: &[Attribute]) {
        for attr in attrs.iter().filter(|attr| attr.path().is_ident("derive")) {
            let derived =
                attr.parse_args_with(Punctuated::<Path, Token![,]>::parse_terminated);
            for path in derived.into_iter().flatten() {
                self.source.written.push(Written {
                    module: self.module.clone(),
                    at: self.at(path.span()),
                    path: ["derive".to_owned()]
                        .into_iter()
                        .chain(parts(&path))
                        .collect(),
                    called: false,
                });
            }
        }
    }

    /// Takes in the names that a `use` brings.
    fn used(&mut self, tree: &UseTree, before: &mut Vec<String>) {
        match tree {
            UseTree::Path(path) => {
                before.push(path.ident.to_string());
                self.used(&path.tree, before);
                before.pop();
            }
            UseTree::Name(name) if name.ident == "self" => {
                if let Some(last) = before.last() {
                    let last = Ident::new(last, name.ident.span());
                    self.mean(&last, Meant::Other(before.clone()));
                }
            }
            UseTree::Name(name) => {
                let path = [&before[..], &[name.ident.to_string()]].concat();
                self.mean(&name.ident, Meant::Other(path));
            }
            UseTree::Rename(name) => {
                let own = (name.ident != "self").then(|| name.ident.to_string());
                let path = before.iter().cloned().chain(own).collect();
                self.mean(&name.rename, Meant::Other(path));
            }
            UseTree::Glob(_) => {
                let path = before.clone();
                self.names().globs.push(path);
            }
            UseTree::Group(group) => {
                for tree in &group.items {
                    self.used(tree, before);
                }
            }
        }
    }

    /// Reads a module, here or in the file of its own.
    fn inner(&mut self, module: &syn::ItemMod) {
        let name = module.ident.to_string();
        self.mean(&module.ident, Meant::Module);
        let mut inner = Walk {
            texts: self.texts,
            before: self.before.clone(),
            file: self.file.clone(),
            folder: self.folder.clone(),
            module: [&self.module[..], slice::from_ref(&name)].concat(),
            source: &mut *self.source,
        };
        inner.names();
        let below = |folder: &str, name: &str| match folder {
            "" => name.to_owned(),
            folder => format!("{folder}/{name}"),
        };
        let own = below(&self.folder, name.trim_start_matches("r#"));
        if let Some((_, items)) = &module.content {
            inner.folder = own;
            return inner.items(items);
        }
        let told = module.attrs.iter().find_map(Attribute::told_path);
        let files = match &told {
            Some(told) => vec![below(folder(&self.file), told)],
            None => vec![format!("{own}.rs"), format!("{own}/mod.rs")],
        };
        match files.iter().find(|file| self.texts.contains_key(*file)) {
            Some(file) => {
                // The modules in a file that is named so stand beside it.
                inner.folder = match told {
                    Some(_) => folder(file).to_owned(),
                    None => own,
                };
                inner.file.clone_from(file);
                inner.file();
            }
            None => {
                let why = format!("no file is there for `mod {name}` in `{}`", self.file);
                self.source
                    .unread
                    .extend(files.into_iter().next().map(|file| (file, why)));
            }
        }
    }
}

/// An attribute that may say where a module stands.
trait ToldPath {
    /// The file that `#[path = "…"]` names.
    fn told_path(&self) -> Option<String>;
}

impl ToldPath for Attribute {
    fn told_path(&self) -> Option<String> {
        match &self.meta {
            Meta::NameValue(told) if told.path.is_ident("path") => match &told.value {
                syn::Expr::Lit(syn::ExprLit {
                    lit: syn::Lit::Str(text),
                    ..
                }) => Some(text.value()),
                _ => None,
            },
            _ => None,
        }
    }
}

/// The text of a piece of code.
fn text(part: &impl quote::ToTokens) -> String {
    part.to_token_stream().to_string()
}

fn line(line: usize) -> u32 {
    u32::try_from(line).unwrap_or(u32::MAX)
}

/// The names in `path`.
fn parts(path: &Path) -> Vec<String> {
    path.segments
        .iter()
        .map(|part| part.ident.to_string())
        .collect()
}

/// A type that may be written as a path.
trait SpelledPath {
    /// Its path, behind its borrows; none for one that is no path.
    fn spelled_path(&self) -> Option<Vec<String>>;
}

impl SpelledPath for Type {
    fn spelled_path(&self) -> Option<Vec<String>> {
        match self {
            Type::Path(path) => Some(parts(&path.path)),
            Type::Reference(to) => to.elem.spelled_path(),
            Type::Paren(inner) => inner.elem.spelled_path(),
            Type::Group(inner) => inner.elem.spelled_path(),
            _ => None,
        }
    }
}

/// The words in `tokens`, those in brackets too.
fn collect(tokens: TokenStream, words: &mut BTreeSet<String>) {
    for token in tokens {
        match token {
            TokenTree::Ident(word) => {
                words.insert(word.to_string());
            }
            TokenTree::Group(group) => collect(group.stream(), words),
            _ => {}
        }
    }
}

/// The traits that each `derive(…)` in `tokens` names.
fn derives_in(tokens: TokenStream, derived: &mut Vec<String>) {
    let mut derives = false;
    for token in tokens {
        if let TokenTree::Group(group) = &token {
            if derives {
                let mut words = BTreeSet::new();
                collect(group.stream(), &mut words);
                derived.extend(words);
            } else {
                derives_in(group.stream(), derived);
            }
        }
        derives = matches!(&token, TokenTree::Ident(word) if word == "derive");
    }
}

/// The paths in a piece of code, each with its line: of a type each one, of a body those of its patterns, since the
/// compiler puts a constant's value there.
#[derive(Default)]
struct Paths(Vec<(Vec<String>, u32)>);

impl Paths {
    fn take(&mut self, path: &Path) {
        self.0.push((parts(path), line(path.span().start().line)));
    }
}

impl<'a> Visit<'a> for Paths {
    fn visit_type(&mut self, of: &'a Type) {
        if let Type::Path(path) = of {
            self.take(&path.path);
        }
        visit::visit_type(self, of);
    }

    fn visit_type_param_bound(&mut self, bound: &'a syn::TypeParamBound) {
        if let syn::TypeParamBound::Trait(bound) = bound {
            self.take(&bound.path);
        }
        visit::visit_type_param_bound(self, bound);
    }

    fn visit_block(&mut self, block: &'a syn::Block) {
        let mut patterns = Patterns(self);
        patterns.visit_block(block);
    }

    // The attributes of a field name nothing that runs.
    fn visit_attribute(&mut self, _: &'a Attribute) {}
}

/// The paths that stand as a pattern.
struct Patterns<'p>(&'p mut Paths);

impl<'a> Visit<'a> for Patterns<'_> {
    fn visit_pat(&mut self, pattern: &'a Pat) {
        match pattern {
            Pat::Path(path) => self.0.take(&path.path),
            Pat::Range(range) => {
                for end in [&range.start, &range.end].into_iter().flatten() {
                    if let syn::Expr::Path(path) = &**end {
                        self.0.take(&path.path);
                    }
                }
            }
            // A bare name is a new one, or a constant.
            Pat::Ident(name)
                if name.subpat.is_none()
                    && name.by_ref.is_none()
                    && name.mutability.is_none() =>
            {
                self.0.take(&Path::from(name.ident.clone()));
            }
            _ => {}
        }
        visit::visit_pat(self, pattern);
    }

    /// `matches!(…)` holds a pattern, and so may what stands in another macro, such as `assert!`.
    fn visit_macro(&mut self, called: &'a syn::Macro) {
        if called.path.is_ident("matches") {
            let pattern = called.parse_body_with(|input: ParseStream<'_>| {
                input.parse::<syn::Expr>()?;
                input.parse::<Token![,]>()?;
                let pattern = Pat::parse_multi_with_leading_vert(input)?;
                input.parse::<TokenStream>()?;
                Ok(pattern)
            });
            if let Ok(pattern) = pattern {
                Patterns(self.0).visit_pat(&pattern);
            }
        } else if let Ok(held) =
            called.parse_body_with(Punctuated::<syn::Expr, Token![,]>::parse_terminated)
        {
            for held in &held {
                Patterns(self.0).visit_expr(held);
            }
        }
    }
}
