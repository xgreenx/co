//! Which case an answer gave: where the code branches by it, and which way is that of the case.

use crate::{
    facts::{
        End,
        Makes,
        Place,
        Step,
        Value,
    },
    names::{
        Passes,
        fits,
    },
    program::{
        By,
        Code,
        Program,
        Spot,
    },
};
use std::collections::{
    BTreeMap,
    BTreeSet,
};

/// The cases of what the language has of its own.
const KNOWN: [&str; 6] = ["Err", "None", "Ok", "Some", "false", "true"];

/// A case of an answer, from the outside in: `Ok(true)` is `Ok` and then `true`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Case(pub(crate) Vec<String>);

/// Whether a case that the code names is the one that is asked for; a `?` has names of its own for them.
fn is_case(named: &str, asked: &str) -> bool {
    named == asked
        || match named {
            "Continue" => matches!(asked, "Ok" | "Some"),
            "Break" => matches!(asked, "Err" | "None"),
            _ => false,
        }
}

impl Case {
    /// The first of its names that no enum has.
    pub(crate) fn unknown(&self, program: &Program<'_>) -> Option<&str> {
        let enums = program.enums();
        let mut names = self.0.iter().map(String::as_str);
        names.find(|name| {
            !KNOWN.contains(name)
                && !enums.iter().any(|of| {
                    let variants = program.type_of(of).map_or(&[][..], |of| &of.variants);
                    variants.iter().any(|one| one.name == *name)
                })
        })
    }

    /// Whether what lies behind `way` may still be this case.
    fn leads(&self, way: &[&str]) -> bool {
        way.len() < self.0.len()
            && way
                .iter()
                .zip(&self.0)
                .all(|(named, asked)| is_case(named, asked))
    }
}

/// What a way through a branch says of the case.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    Right,
    Wrong,
    /// It is the way of this case and of others, or of something that took the answer's place.
    Mixed,
}

/// Where the code branches by the case of one answer.
#[derive(Default)]
pub(crate) struct Decided {
    /// From which block to which.
    pub(crate) edges: BTreeMap<(usize, usize), Edge>,
    /// Where the case is kept in a value by which the code branches again.
    pub(crate) kept: Option<Spot>,
}

/// Something that holds the answer or a part of it.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Holds<'f> {
    local: usize,
    /// The cases that lead to it.
    way: Vec<&'f str>,
    /// Whether it is the opposite.
    turned: bool,
}

impl<'f> Code<'f> {
    /// Where this body branches by the case of what the call at the end of `block` answers.
    pub(crate) fn decided(
        &self,
        program: &Program<'f>,
        body: usize,
        block: usize,
        case: &Case,
    ) -> Decided {
        let mut edges: BTreeMap<(usize, usize), Edge> = BTreeMap::new();
        let End::Call(call) = &self.blocks()[block].end else {
            return Decided::default();
        };
        if !call.result.steps.is_empty() {
            return Decided::default();
        }
        let first = Holds {
            local: call.result.local,
            way: Vec::new(),
            turned: false,
        };
        let mut seen = BTreeSet::from([first.clone()]);
        let mut todo = vec![first];
        let mut changed = false;
        while let Some(holds) = todo.pop() {
            changed |= case.leads(&holds.way) && self.may_hold_another(holds.local);
            let mut next = Vec::new();
            for used in self.uses(holds.local) {
                let Some(way) = self.way_into(used.place(self), &holds.way) else {
                    continue;
                };
                let end = &self.blocks()[used.block];
                let on = |local| Holds {
                    local,
                    way: way.clone(),
                    turned: holds.turned,
                };
                match used.by {
                    By::Arg(0) => {
                        if let End::Call(call) = &end.end
                            && call.result.steps.is_empty()
                            && match Passes::of(call.to) {
                                Passes::Whole => true,
                                Passes::Case => case.0.len() == 1 && way.is_empty(),
                                Passes::Not => false,
                            }
                        {
                            next.push(on(call.result.local));
                        }
                    }
                    By::Arg(_) => {}
                    By::Value(_) => {
                        let write = &end.writes[used.at];
                        if !write.to.steps.is_empty() {
                            continue;
                        }
                        let to = write.to.local;
                        match &write.makes {
                            Makes::Same | Makes::Borrow => next.push(on(to)),
                            // Of what tells an end, only a `bool` is worked with, and one alone can only be turned.
                            Makes::Computed
                                if write.of.len() == 1 && self.locals()[to].tells =>
                            {
                                next.push(Holds {
                                    turned: !holds.turned,
                                    ..on(to)
                                });
                            }
                            Makes::VariantOf(of) if case.leads(&way) => {
                                let of = program.type_of(of);
                                let names = of.map_or(&[][..], |of| &of.variants);
                                let names: Vec<_> = names
                                    .iter()
                                    .map(|one| (one.number, one.name))
                                    .collect();
                                for used in self.uses(to) {
                                    if matches!(used.by, By::Switch) {
                                        self.branch(
                                            used.block, &names, case, &way, &mut edges,
                                        );
                                    }
                                }
                            }
                            _ => {}
                        }
                    }
                    By::Switch => {
                        if case.leads(&way) && self.locals()[holds.local].tells {
                            let names = match holds.turned {
                                true => [("0", "true"), ("1", "false")],
                                false => [("0", "false"), ("1", "true")],
                            };
                            self.branch(used.block, &names, case, &way, &mut edges);
                        }
                    }
                }
            }
            todo.extend(next.into_iter().filter(|one| seen.insert(one.clone())));
        }
        if changed {
            edges.values_mut().for_each(|edge| *edge = Edge::Mixed);
        }
        let kept =
            self.keeps_case(block, &edges)
                .map(|(block, at)| Spot { body, block, at });
        Decided { edges, kept }
    }

    /// Whether something else may take the place of what lies in a local: it is given something twice, or may be changed
    /// through a borrow.
    fn may_hold_another(&self, local: usize) -> bool {
        self.given_at(local).len() > 1
            || self.lent().iter().any(|lent| lent.place.local == local)
            || !self.perhaps(local).is_empty()
    }

    /// The cases that lead to a part of an answer; none where the part is no case's.
    fn way_into(&self, place: &Place<&'f str>, way: &[&'f str]) -> Option<Vec<&'f str>> {
        let mut way = way.to_vec();
        let mut of_case = false;
        for step in &place.steps {
            match step {
                Step::Behind => {}
                Step::Variant(name) => {
                    way.push(name);
                    of_case = true;
                }
                Step::Field(path) if of_case && fits("0", path) => of_case = false,
                Step::Field(_) | Step::Part(_) | Step::Element => return None,
            }
        }
        (!of_case).then_some(way)
    }

    /// Takes in what each way out of the branch at the end of `block` says of the case.
    fn branch(
        &self,
        block: usize,
        names: &[(&str, &str)],
        case: &Case,
        way: &[&str],
        edges: &mut BTreeMap<(usize, usize), Edge>,
    ) {
        let End::Switch { values, other, .. } = &self.blocks()[block].end else {
            return;
        };
        let (asked, is_last) = (&case.0[way.len()], way.len() + 1 == case.0.len());
        // Something else is asked there, such as a `Result` that was made of an `Option`.
        if !names.iter().any(|(_, name)| is_case(name, asked)) {
            return;
        }
        let mut to: BTreeMap<usize, BTreeSet<Says>> = BTreeMap::new();
        for (number, name) in names {
            let target = values.iter().find(|(one, _)| one == number);
            let target = target.map_or(*other, |(_, target)| *target);
            let says = match (is_case(name, asked), is_last) {
                (true, true) => Says::Right,
                // What lies in it decides.
                (true, false) => Says::Later,
                (false, _) => Says::Wrong,
            };
            to.entry(target).or_default().insert(says);
        }
        for (target, says) in to {
            let says: Vec<_> = says.into_iter().collect();
            let edge = match says.as_slice() {
                [Says::Right] => Edge::Right,
                [Says::Wrong] => Edge::Wrong,
                [Says::Later] => continue,
                _ => Edge::Mixed,
            };
            edges.insert((block, target), edge);
        }
    }

    /// Where the ways of a case and of the others, from the call at the end of `block` on, each put something else into a
    /// value by which the code branches later.
    fn keeps_case(
        &self,
        block: usize,
        edges: &BTreeMap<(usize, usize), Edge>,
    ) -> Option<(usize, usize)> {
        // In a loop the call is asked anew.
        let again = BTreeSet::from([block]);
        let to = |edge: Edge| {
            let to = edges.iter().filter(|(_, one)| **one == edge);
            let to: Vec<usize> = to.map(|((_, to), _)| *to).collect();
            self.reached(&to, &again)
        };
        let (right, wrong) = (to(Edge::Right), to(Edge::Wrong));
        let mut put: BTreeMap<usize, [BTreeSet<&str>; 2]> = BTreeMap::new();
        let mut first = BTreeMap::new();
        for (block, at, write) in self.writes() {
            let what = match (&write.makes, write.of.as_slice()) {
                (Makes::Same, [Value::Fixed(text)]) => text,
                (Makes::Made(path), _) => path,
                _ => continue,
            };
            if !write.to.steps.is_empty() || !self.locals()[write.to.local].tells {
                continue;
            }
            for (side, reached) in [&right, &wrong].into_iter().enumerate() {
                if reached[block] {
                    put.entry(write.to.local).or_default()[side].insert(what);
                    first.entry(write.to.local).or_insert((block, at));
                }
            }
        }
        let differ = put.iter().filter(|(_, [mine, theirs])| {
            !mine.is_empty() && !theirs.is_empty() && mine != theirs
        });
        let mut differ = differ.filter(|(local, _)| self.is_asked(**local));
        differ
            .next()
            .and_then(|(local, _)| first.get(local).copied())
    }

    /// Whether the code branches by a local.
    fn is_asked(&self, local: usize) -> bool {
        let mut seen = BTreeSet::new();
        let mut todo = vec![local];
        while let Some(local) = todo.pop() {
            if !seen.insert(local) {
                continue;
            }
            for used in self.uses(local) {
                match used.by {
                    By::Switch => return true,
                    By::Value(_) => {
                        let write = &self.blocks()[used.block].writes[used.at];
                        let passes = match &write.makes {
                            Makes::Same | Makes::Borrow | Makes::VariantOf(_) => true,
                            Makes::Computed => write.of.len() == 1,
                            _ => false,
                        };
                        if passes && write.to.steps.is_empty() {
                            todo.push(write.to.local);
                        }
                    }
                    By::Arg(_) => {}
                }
            }
        }
        false
    }
}

/// What one case says of the way that the branch takes for it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Says {
    Right,
    Wrong,
    Later,
}
