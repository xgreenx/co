//! What one Rust file says about its functions and types, its tests left out.

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsStr;
use std::num::NonZero;
use std::path::{Path, PathBuf};
use std::{fs, io, thread};

use proc_macro2::TokenTree;
use syn::punctuated::Punctuated;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, Fields, FnArg, GenericArgument, Ident, ImplItem, ImplItemFn, ItemEnum, ItemFn, ItemImpl,
    ItemMacro, ItemMod, ItemStruct, ItemUse, Lit, Meta, Pat, PathArguments, PathSegment, Signature, Token, TraitItemFn,
    Type, UseTree,
};

/// Folders that hold no code a caller reaches, beside the hidden ones.
const ASIDE: [&str; 5] = ["target", "tests", "benches", "examples", "node_modules"];
/// How the names of files end that hold tests.
const TESTS: [&str; 3] = ["tests.rs", "_test.rs", "test_helpers.rs"];
/// Types that say nothing about which value they hold.
const PLAIN: [&str; 18] = [
    "str", "String", "bool", "char", "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128",
    "isize", "f32", "f64",
];
/// The plain types that are numbers.
const NUMBERS: [&str; 14] = [
    "u8", "u16", "u32", "u64", "u128", "usize", "i8", "i16", "i32", "i64", "i128", "isize", "f32", "f64",
];
/// Types whose one argument is the value they hold.
const HOLDERS: [&str; 5] = ["Option", "Arc", "Box", "Cow", "Rc"];
/// Traits by which a type is a text or is read from a plain value.
const OF_VALUES: [&str; 5] = ["AsRef", "Deref", "Display", "FromStr", "TryFrom"];

/// A function's parameter. One that the function leaves unused has a name that begins with `_`.
#[derive(Debug)]
pub(crate) struct Parameter {
    pub(crate) name: String,
    /// Its type as written, lifetimes left out; none for one that is no path, such as a tuple.
    pub(crate) written: Option<String>,
    /// The type of the value it holds.
    pub(crate) holds: Option<String>,
    /// The type it refers to, as the file writes it: of `&mut run::Held<'_>`, `run` and `Held`.
    pub(crate) refers: Option<Named>,
}

impl Parameter {
    /// Whether its type says nothing about the value.
    pub(crate) fn is_plain(&self) -> bool {
        self.holds.as_deref().is_some_and(|holds| PLAIN.contains(&holds))
    }

    /// Whether it is a number that has a name of its own: none that goes unused, and no `x` beside a `y`.
    pub(crate) fn is_named_number(&self) -> bool {
        let number = self
            .written
            .as_deref()
            .is_some_and(|written| NUMBERS.contains(&written));
        number && self.name.len() > 1 && !self.name.starts_with('_')
    }
}

/// A type by the name a file gives it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Named {
    /// The first part of its path: a crate, a module, `crate`; none for a name that stands alone.
    pub(crate) root: Option<String>,
    pub(crate) name: String,
}

/// A function that a caller can reach by its name: no method that a trait of elsewhere prescribes.
#[derive(Debug)]
pub(crate) struct Function {
    pub(crate) name: String,
    pub(crate) line: usize,
    /// It stands outside every type and trait.
    pub(crate) free: bool,
    pub(crate) parameters: Vec<Parameter>,
}

/// What one Rust file says about its functions and types, its tests left out.
#[derive(Debug, Default)]
pub struct RustFile {
    /// Where the file is, from the folder read.
    pub path: PathBuf,
    pub(crate) functions: Vec<Function>,
    /// The structs' fields: name and the type of the value held.
    pub(crate) fields: Vec<(String, String)>,
    /// The types that stand for one plain value: a wrapper of one, one read from or shown as a text, and one that a
    /// macro is given by name.
    pub(crate) values: BTreeSet<String>,
    /// The structs and enums it declares, each with whether it has several named fields.
    pub(crate) declares: BTreeMap<String, bool>,
    /// What it imports, by the name it has here.
    imports: BTreeMap<String, Named>,
    /// The modules it declares.
    modules: BTreeSet<String>,
}

impl RustFile {
    /// What `text`, the file at `path`, says; none when it is no whole Rust file, as one is while somebody writes it.
    pub fn of(path: PathBuf, text: &str) -> Option<RustFile> {
        let tree = syn::parse_file(text)
            .inspect_err(|error| tracing::debug!(path = %path.display(), %error, "no whole Rust file"))
            .ok()?;
        let mut source = RustFile {
            path,
            ..RustFile::default()
        };
        source.visit_file(&tree);
        Some(source)
    }

    /// Every Rust file under `folder` that callers can reach, by path.
    pub fn under(folder: &Path) -> io::Result<Vec<RustFile>> {
        let mut paths = Vec::new();
        RustFile::walk(folder, &mut paths)?;
        paths.sort();
        let threads = thread::available_parallelism().map_or(1, NonZero::get);
        let read = |path: &PathBuf| {
            let text = fs::read_to_string(path).ok()?;
            RustFile::of(path.strip_prefix(folder).ok()?.to_path_buf(), &text)
        };
        Ok(thread::scope(|scope| {
            // One thread for each share, all started before the first is awaited.
            let shares: Vec<_> = paths
                .chunks(paths.len().div_ceil(threads).max(1))
                .map(|share| scope.spawn(move || share.iter().filter_map(read).collect::<Vec<_>>()))
                .collect();
            shares
                .into_iter()
                .flat_map(|share| share.join().unwrap_or_default())
                .collect()
        }))
    }

    fn walk(folder: &Path, paths: &mut Vec<PathBuf>) -> io::Result<()> {
        for entry in fs::read_dir(folder)? {
            let entry = entry?;
            let (path, name) = (entry.path(), entry.file_name());
            let name = name.to_string_lossy();
            if entry.file_type()?.is_dir() {
                if !name.starts_with('.') && !ASIDE.contains(&&*name) {
                    RustFile::walk(&path, paths)?;
                }
            } else if path.extension() == Some(OsStr::new("rs"))
                && !TESTS.iter().any(|tests| name.ends_with(tests))
                && name != "test.rs"
            {
                paths.push(path);
            }
        }
        Ok(())
    }

    /// The type `written` in this file, with the first part of the path it is imported by; none there for one of the
    /// file's own crate.
    pub(crate) fn resolved(&self, written: &Named) -> Named {
        let named = match &written.root {
            None => self.imports.get(&written.name).unwrap_or(written),
            Some(_) => written,
        };
        let own = |root: &String| ["crate", "self", "super"].contains(&root.as_str()) || self.modules.contains(root);
        Named {
            root: named.root.clone().filter(|root| !own(root)),
            name: named.name.clone(),
        }
    }

    /// Keeps the names that `tree` imports from `root`.
    fn import(&mut self, root: Option<&str>, tree: &UseTree) {
        let named = |name: &Ident| Named {
            root: root.map(str::to_owned),
            name: name.to_string(),
        };
        match tree {
            UseTree::Path(path) => {
                let first = path.ident.to_string();
                self.import(Some(root.unwrap_or(&first)), &path.tree);
            }
            UseTree::Name(name) => {
                self.imports.insert(name.ident.to_string(), named(&name.ident));
            }
            UseTree::Rename(name) => {
                self.imports.insert(name.rename.to_string(), named(&name.ident));
            }
            UseTree::Group(group) => {
                for tree in &group.items {
                    self.import(root, tree);
                }
            }
            UseTree::Glob(_) => {}
        }
    }

    fn function(&mut self, signature: &Signature, free: bool) {
        let parameters = signature.inputs.iter().filter_map(|input| match input {
            FnArg::Typed(typed) => Some(Parameter {
                name: match &*typed.pat {
                    Pat::Ident(name) => name.ident.to_string(),
                    _ => "_".to_owned(),
                },
                written: typed.ty.written(),
                holds: typed.ty.holds(),
                refers: typed.ty.refers(),
            }),
            FnArg::Receiver(_) => None,
        });
        self.functions.push(Function {
            name: signature.ident.to_string(),
            line: signature.ident.span().start().line,
            free,
            parameters: parameters.collect(),
        });
    }
}

impl<'ast> Visit<'ast> for RustFile {
    fn visit_item_use(&mut self, item: &'ast ItemUse) {
        self.import(None, &item.tree);
    }

    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        self.modules.insert(module.ident.to_string());
        if !module.attrs.for_tests() {
            visit::visit_item_mod(self, module);
        }
    }

    fn visit_item_fn(&mut self, function: &'ast ItemFn) {
        if !function.attrs.for_tests() {
            self.function(&function.sig, true);
            visit::visit_item_fn(self, function);
        }
    }

    fn visit_trait_item_fn(&mut self, function: &'ast TraitItemFn) {
        self.function(&function.sig, false);
        visit::visit_trait_item_fn(self, function);
    }

    fn visit_impl_item_fn(&mut self, function: &'ast ImplItemFn) {
        if !function.attrs.for_tests() {
            visit::visit_impl_item_fn(self, function);
        }
    }

    fn visit_item_impl(&mut self, block: &'ast ItemImpl) {
        if block.attrs.for_tests() {
            return;
        }
        if let Some((of, _)) = &block.trait_ {
            let by_value = of.segments.last().is_some_and(|of| {
                OF_VALUES.contains(&&*of.ident.to_string())
                    || (of.ident == "From"
                        && of
                            .argument()
                            .and_then(Type::holds)
                            .is_some_and(|from| PLAIN.contains(&&*from)))
            });
            self.values.extend(block.self_ty.holds().filter(|_| by_value));
        } else {
            for item in &block.items {
                if let ImplItem::Fn(function) = item
                    && !function.attrs.for_tests()
                {
                    self.function(&function.sig, false);
                }
            }
        }
        visit::visit_item_impl(self, block);
    }

    fn visit_item_enum(&mut self, item: &'ast ItemEnum) {
        self.declares.insert(item.ident.to_string(), false);
    }

    fn visit_item_struct(&mut self, item: &'ast ItemStruct) {
        let several = matches!(&item.fields, Fields::Named(fields) if fields.named.len() > 1);
        self.declares.insert(item.ident.to_string(), several);
        match &item.fields {
            Fields::Named(fields) => {
                let held = |field: &syn::Field| Some((field.ident.as_ref()?.to_string(), field.ty.holds()?));
                self.fields.extend(fields.named.iter().filter_map(held));
            }
            Fields::Unnamed(fields) => {
                let one = fields.unnamed.first().filter(|_| fields.unnamed.len() == 1);
                if one
                    .and_then(|field| field.ty.holds())
                    .is_some_and(|holds| PLAIN.contains(&&*holds))
                {
                    self.values.insert(item.ident.to_string());
                }
            }
            Fields::Unit => {}
        }
    }

    fn visit_item_macro(&mut self, item: &'ast ItemMacro) {
        let named = item.mac.tokens.clone().into_iter().filter_map(|token| match token {
            TokenTree::Ident(name) => Some(name.to_string()),
            _ => None,
        });
        self.values
            .extend(named.filter(|name| name.starts_with(char::is_uppercase) && !PLAIN.contains(&&**name)));
    }
}

/// What the attributes of an item say.
trait Attributes {
    /// Whether only tests see the item.
    fn for_tests(&self) -> bool;
}

impl Attributes for Vec<Attribute> {
    fn for_tests(&self) -> bool {
        self.iter().any(|attribute| {
            attribute
                .path()
                .segments
                .last()
                .is_some_and(|last| last.ident == "test")
                || (attribute.path().is_ident("cfg")
                    && attribute.parse_args::<Meta>().is_ok_and(|given| given.is_test()))
        })
    }
}

/// What a condition of `cfg` says.
trait Condition {
    /// Whether it holds in a build for tests alone. A feature with `test` in its name is one of tests.
    fn is_test(&self) -> bool;
}

impl Condition for Meta {
    fn is_test(&self) -> bool {
        match self {
            Meta::Path(path) => path.is_ident("test"),
            Meta::NameValue(set) => {
                matches!(&set.value, Expr::Lit(of) if matches!(&of.lit, Lit::Str(name) if name.value().contains("test")))
            }
            Meta::List(list) => {
                let given = list.parse_args_with(Punctuated::<Meta, Token![,]>::parse_terminated);
                given.is_ok_and(|given| match list.path.is_ident("all") {
                    true => given.iter().any(Condition::is_test),
                    false => list.path.is_ident("any") && given.iter().all(Condition::is_test),
                })
            }
        }
    }
}

/// What a type of a signature or a field says about its value.
trait Typed {
    /// The type of the value it holds: references, slices and the types that only hold another left out.
    fn holds(&self) -> Option<String>;
    /// The type as written, lifetimes left out: two values swap only where it is the same.
    fn written(&self) -> Option<String>;
    /// The type that a reference is to; none for any other.
    fn refers(&self) -> Option<Named>;
}

impl Typed for Type {
    fn holds(&self) -> Option<String> {
        match self {
            Type::Reference(to) => to.elem.holds(),
            Type::Slice(of) => of.elem.holds().filter(|of| of == "u8"),
            Type::Array(of) => of.elem.holds().filter(|of| of == "u8"),
            Type::Path(path) => {
                let last = path.path.segments.last()?;
                let name = last.ident.to_string();
                match &last.arguments {
                    PathArguments::None => Some(name),
                    _ if HOLDERS.contains(&&*name) => last.argument()?.holds(),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    fn written(&self) -> Option<String> {
        match self {
            Type::Reference(to) => {
                let kind = if to.mutability.is_some() { "&mut " } else { "&" };
                Some(format!("{kind}{}", to.elem.written()?))
            }
            Type::Slice(of) => Some(format!("[{}]", of.elem.written()?)),
            Type::Path(path) => {
                let last = path.path.segments.last()?;
                match &last.arguments {
                    PathArguments::None => Some(last.ident.to_string()),
                    _ => Some(format!("{}<{}>", last.ident, last.argument()?.written()?)),
                }
            }
            _ => None,
        }
    }

    fn refers(&self) -> Option<Named> {
        let Type::Reference(to) = self else { return None };
        let Type::Path(path) = &*to.elem else { return None };
        let parts = &path.path.segments;
        Some(Named {
            root: parts
                .first()
                .filter(|_| parts.len() > 1)
                .map(|first| first.ident.to_string()),
            name: parts.last()?.ident.to_string(),
        })
    }
}

/// A type's name with what stands between its angle brackets.
trait Generic {
    /// Its one type argument.
    fn argument(&self) -> Option<&Type>;
}

impl Generic for PathSegment {
    fn argument(&self) -> Option<&Type> {
        let PathArguments::AngleBracketed(given) = &self.arguments else {
            return None;
        };
        let mut types = given.args.iter().filter_map(|argument| match argument {
            GenericArgument::Type(of) => Some(of),
            _ => None,
        });
        types.next().filter(|_| types.next().is_none())
    }
}
