//! What a SCIP symbol says of a name: the modules and types around it, and what it is.

use crate::index::What;

/// A name as an index writes it: `<scheme> <manager> <package> <version> <path>`, such as
/// `rust-analyzer cargo co-watch 0.1.0 duty/impl#[Drill][Duty]pass().`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Symbol<'s> {
    /// The package that holds it.
    pub(crate) package: &'s str,
    /// The parts of its path, the outermost first.
    parts: Vec<Part<'s>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Part<'s> {
    kind: PartKind,
    name: &'s str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum PartKind {
    Module,
    Type,
    Method,
    Macro,
    Term,
    /// What an `impl` is for, and its trait.
    Of,
    Other,
}

impl<'s> Symbol<'s> {
    /// The symbol `text`; none for a name inside one function.
    pub(crate) fn read(text: &'s str) -> Option<Symbol<'s>> {
        let mut words = text.splitn(5, ' ').skip(2);
        let package = words.next()?;
        let mut path = words.nth(1)?;
        let mut parts = Vec::new();
        while let Some(first) = path.chars().next() {
            let opened = first == '[' || first == '(';
            path = if opened { path.get(1..)? } else { path };
            let (name, rest) = match path.strip_prefix('`') {
                Some(quoted) => quoted.split_once('`')?,
                None => path.split_at(path.find(|c| "/#.:!()[]".contains(c))?),
            };
            let ends = [
                ("().", PartKind::Method),
                ("!", PartKind::Macro),
                ("/", PartKind::Module),
                ("#", PartKind::Type),
                (".", PartKind::Term),
            ];
            let (kind, rest) = if opened {
                (PartKind::Of, rest.get(1..)?)
            } else if let Some(found) = ends
                .iter()
                .find_map(|(end, kind)| Some((*kind, rest.strip_prefix(end)?)))
            {
                found
            } else if let Some(numbered) = rest.strip_prefix("(+") {
                (PartKind::Method, numbered.split_once(").")?.1)
            } else {
                (PartKind::Other, rest.get(1..)?)
            };
            parts.push(Part { kind, name });
            path = rest;
        }
        (!parts.is_empty()).then_some(Symbol { package, parts })
    }

    fn last(&self) -> Option<Part<'s>> {
        self.parts.last().copied()
    }

    /// Its own name, without what stands around it.
    pub(crate) fn name(&self) -> &'s str {
        self.last().map_or("", |part| part.name)
    }

    /// Whether it is code that runs: a function, a macro, or a constant, whose value a function reads. A field is none, and what a
    /// trait names is none but its functions.
    pub(crate) fn runs(&self) -> bool {
        match self.parts.as_slice() {
            [
                ..,
                Part {
                    kind: PartKind::Method | PartKind::Macro,
                    ..
                },
            ] => true,
            [
                ..,
                Part { kind: around, .. },
                Part {
                    kind: PartKind::Term,
                    ..
                },
            ] => *around != PartKind::Type,
            [
                Part {
                    kind: PartKind::Term,
                    ..
                },
            ] => true,
            _ => false,
        }
    }

    /// Whether it is a type or a trait that stands by itself: a variant belongs to its enum, and what an `impl` calls a
    /// type to that.
    pub(crate) fn is_whole_type(&self) -> bool {
        let around = self.parts.iter().rev().nth(1);
        self.is_type()
            && around
                .is_none_or(|part| !matches!(part.kind, PartKind::Type | PartKind::Of))
    }

    /// Whether it is a module.
    pub(crate) fn is_module(&self) -> bool {
        self.last()
            .is_some_and(|part| part.kind == PartKind::Module)
    }

    /// Whether it is a function.
    pub(crate) fn is_function(&self) -> bool {
        self.last()
            .is_some_and(|part| part.kind == PartKind::Method)
    }

    /// What it is to those who name it: a field is a value, and what is neither that nor a type runs.
    pub(crate) fn what(&self) -> What {
        match self.last().map(|part| part.kind) {
            Some(PartKind::Type) => What::Type,
            Some(PartKind::Term) => What::Value,
            Some(
                PartKind::Module
                | PartKind::Method
                | PartKind::Macro
                | PartKind::Of
                | PartKind::Other,
            )
            | None => What::Function,
        }
    }

    /// Whether it is a type, a trait or a variant.
    pub(crate) fn is_type(&self) -> bool {
        self.last().is_some_and(|part| part.kind == PartKind::Type)
    }

    /// What the `impl` around it is for, and its trait, each by its bare name.
    pub(crate) fn implements(&self) -> Option<(&'s str, Option<&'s str>)> {
        let mut around = self.parts.iter().filter(|part| part.kind == PartKind::Of);
        let of = bare(around.next()?.name);
        Some((of, around.next().map(|part| bare(part.name))))
    }

    /// The modules around it, the outermost first.
    pub(crate) fn modules(&self) -> Vec<&'s str> {
        let modules = self
            .parts
            .iter()
            .take_while(|part| part.kind == PartKind::Module);
        modules.map(|part| part.name).collect()
    }

    /// The type or trait it is defined in, outside an `impl`.
    pub(crate) fn within(&self) -> Option<&'s str> {
        match self.parts.as_slice() {
            [
                ..,
                Part {
                    kind: PartKind::Type,
                    name,
                },
                _,
            ] => Some(name),
            _ => None,
        }
    }

    /// How a reader writes it, below its crate: `duty::Drill::pass`.
    pub(crate) fn shown(&self) -> String {
        let mut shown: Vec<&str> = Vec::new();
        let mut implements = false;
        for part in &self.parts {
            match part.kind {
                PartKind::Type if part.name == "impl" => {}
                PartKind::Of if implements => {}
                PartKind::Of => {
                    implements = true;
                    shown.push(bare(part.name));
                }
                _ => shown.push(part.name),
            }
        }
        shown.join("::")
    }
}

/// The name of a type without its borrow, its path and what it is generic over.
pub(crate) fn bare(name: &str) -> &str {
    let name = name.trim_start_matches('&').trim_start_matches("mut ");
    let name = name.split('<').next().unwrap_or(name);
    name.rsplit("::").next().unwrap_or(name)
}
