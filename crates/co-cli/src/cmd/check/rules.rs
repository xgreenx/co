//! The rules for Rust code that no lint tells, read from a changed file's syntax. A hit on a line the change does not
//! add is not told, and none fails a check.

use std::collections::BTreeSet;
use std::fmt;
use std::mem;
use std::num::ParseIntError;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use proc_macro2::{Span, TokenStream, TokenTree};
use syn::spanned::Spanned as _;
use syn::visit::{self, Visit};
use syn::{
    Attribute, Expr, ExprArray, ExprLit, FnArg, Ident, ImplItemFn, ItemEnum, ItemFn, ItemImpl, ItemStruct, ItemTrait,
    ItemUnion, ItemUse, Lit, LitStr, Macro, Pat, PatType, Signature, TraitItemFn, Type, UseTree, VisRestricted,
};
use thiserror::Error;

/// The macros of `tracing` that log a line.
const LOGS: [&str; 5] = ["trace", "debug", "info", "warn", "error"];
/// How many parameters a function takes beside `self` before they make a struct.
const PARAMETERS: usize = 4;
/// How many parameters two free functions of a file share before they make a struct.
const SHARED: usize = 2;
/// A path that leaves a crate's folder, which holds its fixtures.
const CLIMB: &str = "../../..";
/// Git's commands that make a repository.
const NEW_REPOSITORY: [&str; 2] = ["init", "clone"];

/// The lines a change adds to a file.
#[derive(Debug)]
pub enum Added {
    /// Every line, as in a file git does not track.
    Every,
    /// Those in these ranges, counted from 1.
    Lines(Vec<Range<usize>>),
}

/// A hunk's header without the lines it adds.
#[derive(Debug, Error)]
#[error("git's hunk header {header:?} names no added lines")]
pub struct UnreadHunk {
    header: String,
    source: Option<ParseIntError>,
}

impl FromStr for Added {
    type Err = UnreadHunk;

    /// Reads `git diff -U0` of one file, in which only a hunk's header begins with `@@ `: `@@ -3,2 +3,4 @@`.
    fn from_str(diff: &str) -> Result<Added, UnreadHunk> {
        let hunk = |header: &str| {
            let unread = |source| UnreadHunk {
                header: header.to_owned(),
                source,
            };
            let added = header
                .split(' ')
                .find_map(|word| word.strip_prefix('+'))
                .ok_or_else(|| unread(None))?;
            let (first, count) = added.split_once(',').unwrap_or((added, "1"));
            let number = |digits: &str| digits.parse::<usize>().map_err(|e| unread(Some(e)));
            let first = number(first)?;
            Ok(first..first.saturating_add(number(count)?))
        };
        let headers = diff.lines().filter(|line| line.starts_with("@@ "));
        headers.map(hunk).collect::<Result<_, _>>().map(Added::Lines)
    }
}

impl Added {
    /// Whether it adds no line, as where a change only deletes.
    pub fn is_empty(&self) -> bool {
        match self {
            Added::Every => false,
            Added::Lines(ranges) => ranges.iter().all(Range::is_empty),
        }
    }

    /// Whether it adds the line of this number, counted from 1.
    pub fn holds(&self, line: usize) -> bool {
        match self {
            Added::Every => true,
            Added::Lines(ranges) => ranges.iter().any(|range| range.contains(&line)),
        }
    }
}

/// An added line that breaks a rule, and what the rule asks for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hint {
    file: PathBuf,
    line: usize,
    words: String,
}

impl fmt::Display for Hint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.file.display(), self.line, self.words)
    }
}

/// The rules over one workspace.
pub struct Rules {
    /// Its crates as `use` names them.
    crates: BTreeSet<String>,
}

impl Rules {
    /// The rules over the workspace whose crates have these names.
    pub fn of<'n>(crates: impl IntoIterator<Item = &'n str>) -> Rules {
        Rules {
            crates: crates.into_iter().map(|name| name.replace('-', "_")).collect(),
        }
    }

    /// The hints on the lines `added` to `file`, whose whole text is `text`, in the order of the lines. A file that is
    /// no Rust gets one hint, where its syntax breaks.
    pub fn read(&self, file: &Path, text: &str, added: &Added) -> Vec<Hint> {
        let hint = |(line, words)| Hint {
            file: file.to_path_buf(),
            line,
            words,
        };
        let syntax = match syn::parse_file(text) {
            Ok(syntax) => syntax,
            Err(e) => {
                return vec![hint((e.span().start().line, format!("no rule read this file: {e}")))];
            }
        };
        let mut own = Own {
            crates: &self.crates,
            types: BTreeSet::new(),
        };
        own.visit_file(&syntax);
        let mut reading = Reading {
            own: own.types,
            in_tests: file.components().any(|part| part.as_os_str() == "tests"),
            of_trait: false,
            free: Vec::new(),
            found: BTreeSet::new(),
        };
        reading.visit_file(&syntax);
        reading.share();
        let found = reading.found.into_iter().filter(|(line, _)| added.holds(*line));
        found.map(hint).collect()
    }
}

/// The types a file declares, or imports from the workspace.
struct Own<'c> {
    crates: &'c BTreeSet<String>,
    types: BTreeSet<String>,
}

impl Own<'_> {
    fn declares(&mut self, name: &Ident) {
        self.types.insert(name.to_string());
    }

    /// Takes each name `tree` imports.
    fn imports(&mut self, tree: &UseTree) {
        match tree {
            UseTree::Path(path) => self.imports(&path.tree),
            UseTree::Name(name) => self.declares(&name.ident),
            UseTree::Rename(name) => self.declares(&name.rename),
            UseTree::Group(group) => group.items.iter().for_each(|tree| self.imports(tree)),
            _ => {}
        }
    }

    /// Takes what `tree`, a whole import or one of its groups, imports from the workspace.
    fn roots(&mut self, tree: &UseTree) {
        match tree {
            UseTree::Path(path) => {
                let root = path.ident.to_string();
                if ["crate", "self", "super"].contains(&root.as_str()) || self.crates.contains(&root) {
                    self.imports(&path.tree);
                }
            }
            UseTree::Group(group) => group.items.iter().for_each(|tree| self.roots(tree)),
            _ => {}
        }
    }
}

impl<'f> Visit<'f> for Own<'_> {
    fn visit_item_struct(&mut self, item: &'f ItemStruct) {
        self.declares(&item.ident);
    }

    fn visit_item_enum(&mut self, item: &'f ItemEnum) {
        self.declares(&item.ident);
    }

    fn visit_item_union(&mut self, item: &'f ItemUnion) {
        self.declares(&item.ident);
    }

    fn visit_item_trait(&mut self, item: &'f ItemTrait) {
        self.declares(&item.ident);
        visit::visit_item_trait(self, item);
    }

    fn visit_item_use(&mut self, item: &'f ItemUse) {
        self.roots(&item.tree);
    }
}

/// A function's parameter, `self` left out.
struct Parameter<'f>(&'f PatType);

impl<'f> Parameter<'f> {
    /// Those of `signature` but the ones a framework takes apart in their pattern, `State(s): State<App>`.
    fn all(signature: &'f Signature) -> Vec<Parameter<'f>> {
        let typed = signature.inputs.iter().filter_map(|input| match input {
            FnArg::Receiver(_) => None,
            FnArg::Typed(typed) => Some(typed),
        });
        typed
            .filter(|typed| !matches!(*typed.pat, Pat::TupleStruct(_) | Pat::Struct(_)))
            .map(Parameter)
            .collect()
    }

    /// The name of the type it borrows.
    fn borrows(&self) -> Option<String> {
        let Type::Reference(reference) = &*self.0.ty else {
            return None;
        };
        let Type::Path(borrowed) = &*reference.elem else {
            return None;
        };
        Some(borrowed.path.segments.last()?.ident.to_string())
    }

    /// Its name and type as the file writes them.
    fn written(&self) -> Option<String> {
        let Pat::Ident(name) = &*self.0.pat else {
            return None;
        };
        let written = self.0.ty.span().source_text()?;
        let written = written.split_whitespace().collect::<Vec<_>>().join(" ");
        Some(format!("{}: {written}", name.ident))
    }
}

/// A free function: its line, its name, and its parameters as the file writes them.
struct Free {
    line: usize,
    name: String,
    parameters: BTreeSet<String>,
}

/// One file as the rules read it.
struct Reading {
    /// The workspace's types the file names.
    own: BTreeSet<String>,
    /// Whether it is a file of a crate's tests.
    in_tests: bool,
    /// Whether the methods at hand are a trait's, which fixes their names and parameters.
    of_trait: bool,
    free: Vec<Free>,
    /// Each hit's line and words, once.
    found: BTreeSet<(usize, String)>,
}

impl Reading {
    fn tell(&mut self, at: Span, words: impl Into<String>) {
        self.found.insert((at.start().line, words.into()));
    }

    /// Reads a function whose author chose its shape.
    fn function(&mut self, signature: &Signature) {
        let parameters = Parameter::all(signature);
        let name = &signature.ident;
        if parameters.len() > PARAMETERS {
            let words = format!(
                "fn {name} takes {} parameters: those that go together make a struct",
                parameters.len()
            );
            self.tell(name.span(), words);
        }
        if name == "parse"
            && parameters
                .first()
                .and_then(Parameter::borrows)
                .is_some_and(|text| text == "str")
        {
            self.tell(name.span(), format!("fn {name} reads a text: the type's `FromStr`"));
        }
    }

    /// Reads a function outside an `impl` and a trait.
    fn free_function(&mut self, signature: &Signature) {
        self.function(signature);
        let parameters = Parameter::all(signature);
        let name = &signature.ident;
        let owner = parameters
            .first()
            .and_then(Parameter::borrows)
            .filter(|owner| self.own.contains(owner));
        if let Some(owner) = owner {
            self.tell(
                name.span(),
                format!("fn {name} takes a `&{owner}` first: a method of `{owner}`"),
            );
        } else if name.to_string().ends_with("_of") && !parameters.is_empty() {
            self.tell(name.span(), format!("fn {name} converts: a method, or `From`"));
        }
        self.free.push(Free {
            line: name.span().start().line,
            name: name.to_string(),
            parameters: parameters.iter().filter_map(Parameter::written).collect(),
        });
    }

    /// Tells each free function that shares parameters with another, by the one it shares most with.
    fn share(&mut self) {
        for (n, function) in self.free.iter().enumerate() {
            let others = self.free.iter().enumerate().filter(|(other, _)| *other != n);
            let shared = others.map(|(_, other)| (function.parameters.intersection(&other.parameters), other));
            let most = shared
                .map(|(shared, other)| (shared.cloned().collect::<Vec<_>>(), other))
                .max_by_key(|(shared, _)| shared.len())
                .filter(|(shared, _)| shared.len() >= SHARED);
            if let Some((shared, other)) = most {
                let words = format!(
                    "fn {} shares `{}` with fn {}: a struct, and both its methods",
                    function.name,
                    shared.join(", "),
                    other.name
                );
                self.found.insert((function.line, words));
            }
        }
    }

    /// Tells a test's own `command` of git that makes a repository.
    fn git_command(&mut self, command: &str, at: Span) {
        if self.in_tests && NEW_REPOSITORY.contains(&command) {
            let words = format!("a test runs `git {command}`: a copy of a prepared repository");
            self.tell(at, words);
        }
    }

    /// Reads the texts among a macro's words, whose syntax only the macro knows.
    fn texts(&mut self, tokens: TokenStream) {
        for token in tokens {
            match token {
                TokenTree::Group(group) => self.texts(group.stream()),
                TokenTree::Literal(literal) => {
                    if let Lit::Str(text) = Lit::new(literal) {
                        self.visit_lit_str(&text);
                    }
                }
                _ => {}
            }
        }
    }
}

impl<'f> Visit<'f> for Reading {
    /// A derive's or serde's own words, which name types by their paths.
    fn visit_attribute(&mut self, _: &'f Attribute) {}

    fn visit_vis_restricted(&mut self, visibility: &'f VisRestricted) {
        if visibility.in_token.is_some() || visibility.path.is_ident("super") {
            self.tell(
                visibility.pub_token.span,
                "visible to a part of the crate: `pub` or `pub(crate)`",
            );
        }
    }

    fn visit_macro(&mut self, call: &'f Macro) {
        if let Some(name) = call.path.get_ident().filter(|name| LOGS.iter().any(|log| name == log)) {
            self.tell(
                name.span(),
                format!("{name}! logs without its path: `tracing::{name}!`"),
            );
        }
        if self.in_tests {
            self.texts(call.tokens.clone());
        }
        visit::visit_macro(self, call);
    }

    fn visit_lit_str(&mut self, text: &'f LitStr) {
        if self.in_tests && text.value().contains(CLIMB) {
            let words = "a test reads a file of the repository: a fixture, or a generator's `--check`";
            self.tell(text.span(), words);
        }
    }

    /// Arguments written as an array, `["init", "-q"]`, git's own name first or not.
    fn visit_expr_array(&mut self, array: &'f ExprArray) {
        let mut texts = array.elems.iter().map_while(|word| match word {
            Expr::Lit(ExprLit {
                lit: Lit::Str(text), ..
            }) => Some(text.value()),
            _ => None,
        });
        if let Some(command) = texts.find(|text| text != "git") {
            self.git_command(&command, array.span());
        }
        visit::visit_expr_array(self, array);
    }

    fn visit_path(&mut self, path: &'f syn::Path) {
        let names: Vec<String> = path.segments.iter().map(|segment| segment.ident.to_string()).collect();
        let lower = |name: &String| name.starts_with(|c: char| c.is_ascii_lowercase());
        let modules = names.iter().take_while(|name| lower(name)).count();
        // A constant is no type, `std::f64::consts::PI`, and logging names its crate.
        let named = names
            .get(modules)
            .filter(|name| name.contains(|c: char| c.is_ascii_lowercase()));
        if let Some(named) = named.filter(|_| modules >= 2 && names.first().is_some_and(|root| root != "tracing")) {
            let whole = names.iter().take(modules + 1).cloned().collect::<Vec<_>>().join("::");
            self.tell(path.span(), format!("`{whole}` by its whole path: import `{named}`"));
        }
        visit::visit_path(self, path);
    }

    fn visit_item_fn(&mut self, function: &'f ItemFn) {
        self.free_function(&function.sig);
        visit::visit_item_fn(self, function);
    }

    fn visit_item_impl(&mut self, item: &'f ItemImpl) {
        let outer = mem::replace(&mut self.of_trait, item.trait_.is_some());
        visit::visit_item_impl(self, item);
        self.of_trait = outer;
    }

    fn visit_impl_item_fn(&mut self, method: &'f ImplItemFn) {
        if !self.of_trait {
            self.function(&method.sig);
        }
        visit::visit_impl_item_fn(self, method);
    }

    fn visit_trait_item_fn(&mut self, method: &'f TraitItemFn) {
        self.function(&method.sig);
        visit::visit_trait_item_fn(self, method);
    }
}
