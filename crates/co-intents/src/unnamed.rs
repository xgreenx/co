//! Calls that run a function which the code does not name there.

use crate::{
    facts::{
        Call,
        Kind,
        Local,
        Value,
    },
    names::fits,
    program::{
        Code,
        Held,
        Program,
    },
};
use std::{
    collections::BTreeSet,
    rc::Rc,
};

/// The functions of the language that run what they are called on.
const RUNS: [&str; 3] = [
    "ops::function::Fn::call",
    "ops::function::FnMut::call_mut",
    "ops::function::FnOnce::call_once",
];
/// What a thread local has, whose type does not tell that it holds the function which makes its value.
const LOCAL: &str = "thread::local::LocalKey::*";
/// What has a function from the start that nobody changes later: where a static is one, the static names it.
const LAZY: [&str; 2] = ["LazyLock::deref", "LazyLock::force"];

impl<'f> Program<'f> {
    /// Whether a call runs a function that it does not name.
    pub(crate) fn is_unnamed(&self, call: &Call<&str>) -> bool {
        call.to.is_empty()
            || fits(LOCAL, call.real)
            || (RUNS.iter().any(|one| fits(one, call.to))
                && self.bodies_of(call.real).is_empty())
    }

    /// Whether all bodies with this path are functions or closures: a constant or a static may hold others.
    fn is_function(&self, path: &str) -> bool {
        let bodies = self.bodies_of(path);
        let constant = |one: &usize| self.bodies[*one].facts.kind == Kind::Constant;
        !bodies.is_empty() && !bodies.iter().any(constant)
    }

    /// Whether a function or a closure runs one that it was handed or took from around it.
    fn asks(&self, path: &str) -> bool {
        let bodies = self.bodies_of(path).iter();
        let mut bodies = bodies.copied().filter(|_| self.is_function(path));
        bodies.any(|one| {
            let mut calls = self.bodies[one].calls();
            calls.any(|(_, call)| self.is_unnamed(call))
        })
    }

    /// What may run of that which a local holds: what a function of ours answers is one of those that lie in its answer.
    pub(crate) fn led(&self, held: Rc<Held<'f>>) -> Led<'f> {
        let mut led = Led::default();
        let mut seen = BTreeSet::new();
        let mut todo = vec![held];
        while let Some(held) = todo.pop() {
            let constant = |path: &&str| !self.is_function(path);
            led.untold |= held.untold || held.given || held.kept.iter().any(constant);
            led.runs.extend(&held.runs);
            for path in &held.answered {
                let bodies = self.bodies_of(path);
                led.untold |= bodies.is_empty();
                let new = bodies.iter().filter(|one| seen.insert(**one));
                todo.extend(new.map(|one| self.bodies[*one].held(0)));
            }
        }
        led
    }

    /// Whether what a local holds may be a function that `may` run one of some, or one that is not told.
    pub(crate) fn leads_on(
        &self,
        held: Rc<Held<'f>>,
        may: &impl Fn(&str) -> bool,
    ) -> bool {
        let led = self.led(held);
        led.untold || led.runs.iter().any(|path| may(path) || self.asks(path))
    }

    /// The bodies that may run a function which nothing in them names: one out of a field, a list or a value that is made at
    /// its first use, or behind `dyn`. What a body is given itself is left out: whoever calls it sees what that is.
    pub(crate) fn unnamed(&self) -> &BTreeSet<usize> {
        self.unnamed.get_or_init(|| {
            let all = self.bodies.iter().enumerate();
            let all = all.filter(|(_, code)| {
                let mut calls = code.calls();
                calls.any(|(_, call)| self.runs_unnamed(code, call))
            });
            all.map(|(number, _)| number).collect()
        })
    }

    fn runs_unnamed(&self, code: &Code<'f>, call: &Call<&'f str>) -> bool {
        let named = fits(LOCAL, call.real) || LAZY.iter().any(|one| fits(one, call.real));
        // Behind `dyn` a caller does not see what its trait's function is given as `self`.
        let is_self = |local: &Local<&str>| local.name == Some("self");
        let of_trait = code.facts.implements.is_some()
            && !code.is_closure()
            && code.locals().get(1).is_some_and(is_self);
        let unnamed = |value: &Value<&'f str>| match value {
            Value::Place(place) => {
                let mut here = Held::clone(&code.held(place.local));
                here.given &= of_trait;
                if named {
                    here.kept.clear();
                }
                place.field().is_some() || self.leads_on(Rc::new(here), &|_| false)
            }
            Value::Function(path) => self.asks(path),
            Value::Untold(of) => {
                let constant = |path: &&str| !self.is_function(path) || self.asks(path);
                of.is_empty() || (!named && of.iter().any(constant))
            }
            Value::Fixed(_) | Value::Named(_) => false,
        };
        let args = call.args.iter().enumerate();
        let local = fits(LOCAL, call.real);
        let mut args = args.filter(|(at, _)| local || call.may_run(*at));
        call.by.as_ref().is_some_and(unnamed) || args.any(|(_, arg)| unnamed(arg))
    }
}

/// The functions that a value leads to.
#[derive(Default)]
pub(crate) struct Led<'f> {
    pub(crate) runs: BTreeSet<&'f str>,
    /// Whether there may be others.
    untold: bool,
}

impl<T> Call<T> {
    /// Whether whoever has the argument with this number, from 0, may run something that lies in it.
    pub(crate) fn may_run(&self, at: usize) -> bool {
        self.run.contains(&at) || self.hidden.contains(&at)
    }
}
