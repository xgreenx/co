//! Loops that start a program, or ask a network or a database, once for each item.

use crate::{
    attributes::Attributes as _,
    change::Edited,
    find::Find,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    mem,
};
use syn::{
    Block,
    Expr,
    ExprAsync,
    ExprAwait,
    ExprCall,
    ExprForLoop,
    ExprMethodCall,
    ImplItemFn,
    Item,
    ItemFn,
    ItemMod,
    Pat,
    Signature,
    TraitItemFn,
    visit::{
        self,
        Visit,
    },
};

/// The calls that run a statement of a database, as sqlx names them.
const DATABASE: [&str; 5] = [
    "execute",
    "fetch_all",
    "fetch_many",
    "fetch_one",
    "fetch_optional",
];
/// The functions that are called for the program they start.
const PROGRAMS: [&str; 2] = ["gh", "git"];
/// What is waited for in the own process, or gives several answers side by side.
const OWN: [&str; 30] = [
    "acquire",
    "acquire_owned",
    "cancelled",
    "changed",
    "closed",
    "flush",
    "join",
    "join_all",
    "join_next",
    "lock",
    "lock_owned",
    "next",
    "notified",
    "read",
    "read_exact",
    "readable",
    "ready",
    "recv",
    "reserve",
    "shutdown",
    "sleep",
    "sleep_until",
    "tick",
    "timeout",
    "try_join_all",
    "wait",
    "writable",
    "write",
    "write_all",
    "yield_now",
];
/// The calls of an iterator that run a closure for each item.
const EACH: [&str; 6] = [
    "filter",
    "filter_map",
    "flat_map",
    "for_each",
    "map",
    "try_for_each",
];
/// The calls that make an iterator, so that a closure behind them runs more than once.
const ITERATES: [&str; 8] = [
    "drain",
    "into_iter",
    "iter",
    "iter_mut",
    "keys",
    "lines",
    "split_terminator",
    "values",
];
/// The calls that give several items at once: whoever loops over those asks for many already.
const TOGETHER: [&str; 4] = ["array_chunks", "chunks", "chunks_exact", "windows"];

impl Edited<'_> {
    /// The loops of the change, each at the first of its asks, whose body asks a program, a network or a database each time around. A loop over a range or
    /// over a list that stands in the code is none, nor is one that starts its asks side by side.
    pub(crate) fn asks_in_loops(&self) -> Result<Vec<Find>, String> {
        if self.is_test() {
            return Ok(Vec::new());
        }
        self.new_finds(|file| {
            let mut functions = Functions::default();
            functions.visit_file(file);
            let mut loops = Loops {
                asking: functions.asking(),
                functions,
                function: String::new(),
                finds: Vec::new(),
            };
            loops.visit_file(file);
            loops.finds
        })
    }
}

/// A call that a piece of code makes.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Asked {
    line: usize,
    /// The name of what is called.
    name: String,
}

/// The calls that a piece of code makes itself: not in what it starts to run beside it, nor in a loop inside it.
#[derive(Default)]
struct Calls {
    /// Those that ask a program, a network or a database.
    asks: BTreeSet<Asked>,
    /// Those of a function that the same file may hold.
    local: BTreeSet<Asked>,
    /// Those of `local` that are waited for.
    awaited: BTreeSet<Asked>,
}

impl<'ast> Visit<'ast> for Calls {
    fn visit_expr(&mut self, expr: &'ast Expr) {
        if let Some(asked) = expr.called() {
            let name = asked.name.as_str();
            let runs = matches!(expr, Expr::MethodCall(call)
                if DATABASE.contains(&name) && !call.args.is_empty());
            if runs || PROGRAMS.contains(&name) || expr.makes_command() {
                self.asks.insert(asked);
            } else if expr.is_local() {
                self.local.insert(asked);
            }
        }
        match expr.each_item() {
            // What a loop inside asks is that loop's.
            Some(inner) => self.visit_expr(inner.over),
            None => visit::visit_expr(self, expr),
        }
    }

    fn visit_expr_await(&mut self, wait: &'ast ExprAwait) {
        if let Some(asked) = wait.base.called() {
            let name = asked.name.as_str();
            if wait.base.is_local() {
                self.awaited.insert(asked);
            } else if !OWN.contains(&name) && !DATABASE.contains(&name) {
                self.asks.insert(asked);
            }
        }
        visit::visit_expr_await(self, wait);
    }

    fn visit_expr_call(&mut self, call: &'ast ExprCall) {
        if !call.func.is_spawn() {
            visit::visit_expr_call(self, call);
        }
    }

    fn visit_expr_method_call(&mut self, call: &'ast ExprMethodCall) {
        match call.method.to_string().starts_with("spawn") {
            true => self.visit_expr(&call.receiver),
            false => visit::visit_expr_method_call(self, call),
        }
    }

    fn visit_expr_async(&mut self, _: &'ast ExprAsync) {}

    fn visit_item(&mut self, _: &'ast Item) {}
}

/// A function by its name, and whether it is an async one, which asks only once it is waited for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Function {
    name: String,
    is_async: bool,
}

/// The functions of a file, each with its calls; those of one name and kind count as one.
#[derive(Default)]
struct Functions(BTreeMap<Function, Vec<Calls>>);

impl Functions {
    fn keep(&mut self, signature: &Signature, block: &Block) {
        let mut calls = Calls::default();
        calls.visit_block(block);
        let function = Function {
            name: signature.ident.to_string(),
            is_async: signature.asyncness.is_some(),
        };
        self.0.entry(function).or_default().push(calls);
    }

    /// Those that ask, themselves or through another one of the file.
    fn asking(&self) -> BTreeSet<Function> {
        let mut asking = BTreeSet::new();
        loop {
            let asks = |calls: &Calls| !self.asks_of(calls, &asking).is_empty();
            let more = self.0.iter().filter(|(function, calls)| {
                !asking.contains(*function) && calls.iter().any(asks)
            });
            let more: Vec<Function> =
                more.map(|(function, _)| function.clone()).collect();
            if more.is_empty() {
                return asking;
            }
            asking.extend(more);
        }
    }

    /// Those of `calls` that ask, where the functions `asking` of the file do. What is waited for asks too, unless the file
    /// shows that it does not.
    fn asks_of<'c>(
        &self,
        calls: &'c Calls,
        asking: &BTreeSet<Function>,
    ) -> BTreeSet<&'c Asked> {
        let one = |call: &Asked, is_async| Function {
            name: call.name.clone(),
            is_async,
        };
        let local = calls.local.iter();
        let local = local.filter(|call| asking.contains(&one(call, false)));
        let awaited = calls.awaited.iter().filter(|call| {
            let own = one(call, true);
            asking.contains(&own)
                || !self.0.contains_key(&own) && !OWN.contains(&call.name.as_str())
        });
        calls.asks.iter().chain(local).chain(awaited).collect()
    }
}

impl<'ast> Visit<'ast> for Functions {
    fn visit_item_fn(&mut self, item: &'ast ItemFn) {
        self.keep(&item.sig, &item.block);
        visit::visit_item_fn(self, item);
    }

    fn visit_impl_item_fn(&mut self, item: &'ast ImplItemFn) {
        self.keep(&item.sig, &item.block);
        visit::visit_impl_item_fn(self, item);
    }

    fn visit_trait_item_fn(&mut self, item: &'ast TraitItemFn) {
        if let Some(block) = &item.default {
            self.keep(&item.sig, block);
        }
        visit::visit_trait_item_fn(self, item);
    }
}

/// A walk through the loops of a file.
struct Loops {
    functions: Functions,
    /// Those of them that ask.
    asking: BTreeSet<Function>,
    /// The function it is in.
    function: String,
    finds: Vec<Find>,
}

impl Loops {
    /// Walks the function `name`.
    fn within(&mut self, name: String, walk: impl FnOnce(&mut Self)) {
        let around = mem::replace(&mut self.function, name);
        walk(self);
        self.function = around;
    }
}

impl<'ast> Visit<'ast> for Loops {
    fn visit_expr(&mut self, expr: &'ast Expr) {
        if let Some(EachItem { calls, .. }) = expr.each_item() {
            let function = &self.function;
            let asks = self.functions.asks_of(&calls, &self.asking);
            if let Some(Asked { line, name }) = asks.first() {
                self.finds.push(Find {
                    line: *line,
                    key: format!("{function}::{name}"),
                    says: format!(
                        "a loop in `{function}` calls `{name}` once for each item"
                    ),
                });
            }
        }
        visit::visit_expr(self, expr);
    }

    fn visit_item_mod(&mut self, item: &'ast ItemMod) {
        if !item.attrs.for_tests() {
            visit::visit_item_mod(self, item);
        }
    }

    fn visit_item_fn(&mut self, item: &'ast ItemFn) {
        if !item.attrs.for_tests() {
            self.within(item.sig.ident.to_string(), |walk| {
                visit::visit_item_fn(walk, item);
            });
        }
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

/// A loop over items.
struct EachItem<'e> {
    /// What it goes over.
    over: &'e Expr,
    /// The calls that it makes for each of them.
    calls: Calls,
}

/// An expression that may call something.
trait Called {
    /// The call that it is.
    fn called(&self) -> Option<Asked>;
    /// Whether what it calls may be a function of the same file: a bare name, or one of `self` or `Self`.
    fn is_local(&self) -> bool;
    /// Whether it makes a `Command`, which is there to be run.
    fn makes_command(&self) -> bool;
    /// Whether it names a function that runs what it is given beside the caller.
    fn is_spawn(&self) -> bool;
    /// The loop that it is, where nothing says that its items are few.
    fn each_item(&self) -> Option<EachItem<'_>>;
}

impl Called for Expr {
    fn called(&self) -> Option<Asked> {
        let name = match self {
            Expr::Call(call) => match &*call.func {
                Expr::Path(path) => &path.path.segments.last()?.ident,
                _ => return None,
            },
            Expr::MethodCall(call) => &call.method,
            _ => return None,
        };
        Some(Asked {
            line: name.span().start().line,
            name: name.to_string(),
        })
    }

    fn is_local(&self) -> bool {
        match self {
            Expr::Call(call) => matches!(&*call.func, Expr::Path(path)
                if path.path.get_ident().is_some()
                    || path.path.segments.first().is_some_and(|first| first.ident == "Self")),
            Expr::MethodCall(call) => {
                matches!(&*call.receiver, Expr::Path(path) if path.path.is_ident("self"))
            }
            _ => false,
        }
    }

    fn makes_command(&self) -> bool {
        let Expr::Call(call) = self else { return false };
        let Expr::Path(path) = &*call.func else {
            return false;
        };
        let mut names = path.path.segments.iter().rev();
        // A kind of an enum begins with a capital.
        let makes = names
            .next()
            .is_some_and(|name| name.ident.to_string().starts_with(char::is_lowercase));
        makes && names.next().is_some_and(|name| name.ident == "Command")
    }

    fn is_spawn(&self) -> bool {
        matches!(self, Expr::Path(path) if path.path.segments.last()
            .is_some_and(|last| last.ident.to_string().starts_with("spawn")))
    }

    fn each_item(&self) -> Option<EachItem<'_>> {
        let mut calls = Calls::default();
        let over = match self {
            Expr::ForLoop(ExprForLoop {
                pat, expr, body, ..
            }) if !matches!(**pat, Pat::Wild(_)) => {
                calls.visit_block(body);
                &**expr
            }
            Expr::MethodCall(call)
                if EACH.contains(&call.method.to_string().as_str())
                    && call.receiver.iterates() =>
            {
                let Some(Expr::Closure(closure)) = call.args.first() else {
                    return None;
                };
                calls.visit_expr(&closure.body);
                &*call.receiver
            }
            _ => return None,
        };
        (!over.gives_few()).then_some(EachItem { over, calls })
    }
}

/// What a loop may go over.
trait Items {
    /// Whether the code itself says how many there are, or they come many at once.
    fn gives_few(&self) -> bool;
    /// Whether it is an iterator.
    fn iterates(&self) -> bool;
}

impl Items for Expr {
    fn gives_few(&self) -> bool {
        match self {
            Expr::Range(_) | Expr::Array(_) | Expr::Repeat(_) | Expr::Tuple(_) => true,
            Expr::Reference(inner) => inner.expr.gives_few(),
            Expr::Paren(inner) => inner.expr.gives_few(),
            Expr::Group(inner) => inner.expr.gives_few(),
            // A constant.
            Expr::Path(path) => path.path.segments.last().is_some_and(|last| {
                let name = last.ident.to_string();
                name.len() > 1 && !name.contains(char::is_lowercase)
            }),
            Expr::MethodCall(call) => {
                TOGETHER.contains(&call.method.to_string().as_str())
                    || call.receiver.gives_few()
            }
            _ => false,
        }
    }

    fn iterates(&self) -> bool {
        let Expr::MethodCall(call) = self else {
            return false;
        };
        ITERATES.contains(&call.method.to_string().as_str()) || call.receiver.iterates()
    }
}
