//! The free functions of a file whose first parameter is an object.

use crate::taken::Taken;
use std::fmt;
use syn::spanned::Spanned as _;
use syn::visit::{self, Visit};
use syn::{Attribute, FnArg, GenericParam, ItemFn, ItemMod, Pat, Signature};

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

/// How the line begins that lets a function stay free, in a comment right above it; the reason follows.
const STAYS: &str = "// stays free:";

/// A free function that belongs on the type of its first parameter.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Free {
    /// Its line in the file, from 1.
    pub line: usize,
    /// Its name.
    pub name: String,
    /// The type that it belongs on.
    pub on: String,
    /// Why it stays free all the same, as the comment above it says.
    pub stays: Option<String>,
}

impl fmt::Display for Free {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.line, self.says())
    }
}

/// A file that does not read as Rust.
#[derive(Debug, thiserror::Error)]
#[error("line {line}: {source}")]
pub struct NotRust {
    pub(crate) line: usize,
    source: syn::Error,
}

impl From<syn::Error> for NotRust {
    fn from(source: syn::Error) -> NotRust {
        NotRust {
            line: source.span().start().line,
            source,
        }
    }
}

impl Free {
    /// What is said of it.
    pub(crate) fn says(&self) -> String {
        let Free { name, on, stays, .. } = self;
        match stays {
            Some(why) => format!("fn {name} stays free: {why}"),
            None => format!("fn {name} belongs on {on}"),
        }
    }

    /// Those of the file `text`, tests and functions inside functions too, by line.
    pub fn of(text: &str) -> Result<Vec<Free>, NotRust> {
        let mut functions = Functions {
            lines: text.lines().collect(),
            free: Vec::new(),
        };
        functions.visit_file(&syn::parse_file(text)?);
        Ok(functions.free)
    }

    /// The function of `signature`, if its first parameter is an object.
    fn from(signature: &Signature) -> Option<Free> {
        let FnArg::Typed(first) = signature.inputs.first()? else {
            return None;
        };
        // An extractor taken apart is a web framework's handler, and an unnamed parameter answers a signature that
        // another function asks for.
        if !matches!(&*first.pat, Pat::Ident(_)) {
            return None;
        }
        let generics = signature.generics.params.iter().filter_map(|param| match param {
            GenericParam::Type(param) => Some(&param.ident),
            _ => None,
        });
        let taken = Taken::of(&first.ty, &generics.collect::<Vec<_>>())?;
        // One that takes a value and gives another makes it from the first.
        (taken.lent || !Taken::made(&signature.output)).then(|| Free {
            line: signature.ident.span().start().line,
            name: signature.ident.to_string(),
            on: taken.name,
            stays: None,
        })
    }
}

/// The free functions met so far, and the lines they stand in.
struct Functions<'t> {
    lines: Vec<&'t str>,
    free: Vec<Free>,
}

impl Functions<'_> {
    /// Why `function` stays free, as a comment right above it or among its attributes says; none without a reason.
    fn stays(&self, function: &ItemFn) -> Option<String> {
        let first = function.span().start().line.saturating_sub(1);
        let last = function.sig.ident.span().start().line;
        let among = self.lines.get(first..last)?.iter();
        let above = self.lines.get(..first)?.iter().rev();
        let above = above.take_while(|line| line.trim_start().starts_with("//"));
        let why = among
            .chain(above)
            .find_map(|line| line.trim_start().strip_prefix(STAYS))?
            .trim();
        (!why.is_empty()).then(|| why.to_owned())
    }
}

/// Whether each of `attributes` is one of [`KNOWN`].
fn known(attributes: &[Attribute]) -> bool {
    attributes.iter().all(|attribute| {
        let first = attribute.path().segments.first();
        let last = attribute.path().segments.last();
        let mut ends = [first, last].into_iter().flatten();
        ends.any(|segment| KNOWN.iter().any(|known| segment.ident == known))
    })
}

impl<'ast> Visit<'ast> for Functions<'_> {
    fn visit_item_mod(&mut self, module: &'ast ItemMod) {
        if known(&module.attrs) {
            visit::visit_item_mod(self, module);
        }
    }

    fn visit_item_fn(&mut self, function: &'ast ItemFn) {
        if known(&function.attrs)
            && let Some(free) = Free::from(&function.sig)
        {
            let stays = self.stays(function);
            self.free.push(Free { stays, ..free });
        }
        visit::visit_item_fn(self, function);
    }
}
