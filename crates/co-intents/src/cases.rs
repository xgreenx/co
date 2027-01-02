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
        self,
        Passes,
        fits,
    },
    program::{
        By,
        Code,
        Program,
        Spot,
        Used,
    },
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    mem,
};

/// The cases of what the language has of its own.
pub(crate) const KNOWN: [&str; 6] = ["Err", "None", "Ok", "Some", "false", "true"];

/// A case of an answer, from the outside in: `Ok(true)` is `Ok` and then `true`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Case(pub(crate) Vec<String>);

/// The case of an `Option` that `Result::ok` makes of one of a `Result`, and the other way round by `Option::ok_or`.
pub(crate) fn swapped(case: &str) -> &str {
    match case {
        "Ok" => "Some",
        "Some" => "Ok",
        "Err" => "None",
        "None" => "Err",
        other => other,
    }
}

impl Case {
    /// The same of what `Result::ok` or `Option::ok_or` was given.
    pub(crate) fn swapped(&self) -> Self {
        let mut names = self.0.clone();
        if let Some(first) = names.first_mut() {
            *first = swapped(first).to_owned();
        }
        Self(names)
    }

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
            && way.iter().zip(&self.0).all(|(named, asked)| named == asked)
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

/// What else may lie where an answer lies.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Lies {
    Alone,
    /// Another case than the one that is asked for, which the code names.
    BesideOther,
    /// Something else took its place, or may have been put there through a borrow.
    Untold,
}

/// Something that holds the answer or a part of it.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Holds<'f> {
    local: usize,
    /// The cases that lead to it.
    way: Vec<&'f str>,
    /// Whether what lies in its case is the answer's too.
    whole: bool,
    /// Whether it is the opposite.
    turned: bool,
    /// The two cases that a `bool` tells apart, by `false` and by `true`, where it is not the answer's own.
    tells: [&'static str; 2],
    /// The cases of the type that a `?` was given, behind this many others: it has names of its own for them.
    asks: Option<(usize, [&'static str; 2])>,
    /// Whether an `Option` was made of the answer's `Result`, or the other way round.
    swapped: bool,
}

impl Holds<'_> {
    /// What the answer itself calls a case that lies behind `before` others; none where that is not told.
    fn own<'n>(&self, before: usize, named: &'n str) -> Option<&'n str> {
        let asks = self.asks.filter(|(at, _)| *at == before);
        let named = match named {
            "Continue" => asks?.1[0],
            "Break" => asks?.1[1],
            named => named,
        };
        Some(match self.swapped && before == 0 {
            true => swapped(named),
            false => named,
        })
    }
}

/// The cases of a `bool`.
const BOOL: [&str; 2] = ["false", "true"];

/// The branches by the case of one answer.
struct Branches<'c> {
    case: &'c Case,
    edges: BTreeMap<(usize, usize), Edge>,
}

impl Branches<'_> {
    /// Takes in that the code goes on from `block` to `next` only where the answer is this case.
    fn proves(&mut self, block: usize, next: usize, proven: &str, holds: &Holds<'_>) {
        let (at, asked) = (holds.way.len(), &self.case.0);
        let edge = match holds.own(at, proven) == Some(asked[at].as_str()) {
            true if at + 1 < asked.len() => return,
            true => Edge::Right,
            false => Edge::Wrong,
        };
        self.edges.insert((block, next), edge);
    }

    /// Takes in what each way out of the branch at the end of `block` says of the case.
    fn take(
        &mut self,
        code: &Code<'_>,
        block: usize,
        names: &[(&str, &str)],
        holds: &Holds<'_>,
    ) {
        let (case, way) = (self.case, &holds.way);
        let End::Switch { values, other, .. } = &code.blocks()[block].end else {
            return;
        };
        let (asked, is_last) = (&case.0[way.len()], way.len() + 1 == case.0.len());
        let is_asked = |name: &str| holds.own(way.len(), name) == Some(asked);
        // Something else is asked there.
        if !names.iter().any(|(_, name)| is_asked(name)) {
            return;
        }
        let mut to: BTreeMap<usize, BTreeSet<Says>> = BTreeMap::new();
        for (number, name) in names {
            let target = values.iter().find(|(one, _)| one == number);
            let target = target.map_or(*other, |(_, target)| *target);
            let says = match (is_asked(name), is_last) {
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
            self.edges.insert((block, target), edge);
        }
    }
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
        let End::Call(call) = &self.blocks()[block].end else {
            return Decided::default();
        };
        if !call.result.steps.is_empty() {
            return Decided::default();
        }
        let first = |local| Holds {
            local,
            way: Vec::new(),
            whole: true,
            turned: false,
            tells: BOOL,
            asks: None,
            swapped: false,
        };
        let answers = self.answers_of(block);
        let answers = answers.unwrap_or_else(|| vec![call.result.local]);
        let mut todo: Vec<_> = answers.into_iter().map(first).collect();
        let mut seen: BTreeSet<_> = todo.iter().cloned().collect();
        let mut lies = Lies::Alone;
        let mut branches = Branches {
            case,
            edges: BTreeMap::new(),
        };
        while let Some(holds) = todo.pop() {
            if case.leads(&holds.way) {
                lies = lies.max(self.lies_in(&holds, &case.0[holds.way.len()]));
            }
            for used in self.uses(holds.local) {
                let Some(way) = self.way_into(used.place(self), &holds) else {
                    continue;
                };
                let here = Holds {
                    way,
                    ..holds.clone()
                };
                let on = match used.by {
                    By::Arg(_) => {
                        let at = self.end_of(body, used.block);
                        self.handed_on(program, at, used.by, &here)
                    }
                    By::Value(_) => self.written_on(used, &here),
                    By::Switch => None,
                };
                todo.extend(on.filter(|on| seen.insert(on.clone())));
                self.branches_by(program, used, &here, &mut branches);
            }
        }
        let mut edges = branches.edges;
        for edge in edges.values_mut() {
            if lies == Lies::Untold || (lies == Lies::BesideOther && *edge == Edge::Wrong)
            {
                *edge = Edge::Mixed;
            }
        }
        let kept =
            self.keeps_case(block, &edges)
                .map(|(block, at)| Spot { body, block, at });
        Decided { edges, kept }
    }

    /// What holds the case once the call at `spot` was given `holds`.
    fn handed_on(
        &self,
        program: &Program<'f>,
        spot: Spot,
        by: By,
        holds: &Holds<'f>,
    ) -> Option<Holds<'f>> {
        let (End::Call(call), By::Arg(at)) = (&self.blocks()[spot.block].end, by) else {
            return None;
        };
        let on = Holds {
            local: call.result.local,
            ..holds.clone()
        };
        let of_first = at == 0 && holds.way.is_empty();
        if !call.result.steps.is_empty() {
            return None;
        }
        if of_first && let Some(tells) = names::tells(call.to) {
            return (holds.tells == BOOL).then_some(Holds { tells, ..on });
        }
        if at == 0
            && let Some(proven) = names::proves(call.to)
        {
            let named = holds.own(holds.way.len(), proven)?;
            let way = [holds.way.as_slice(), &[named]].concat();
            return Some(Holds { way, ..on });
        }
        let asks = names::asks(call.real).map(|cases| (holds.way.len(), cases));
        let turns = names::swaps(call.to);
        if turns && !holds.way.is_empty() {
            return None;
        }
        let on = Holds {
            asks: asks.or(holds.asks),
            swapped: holds.swapped != turns,
            ..on
        };
        let passes = match (Passes::of(call.to), at) {
            (Passes::Not, _) => program.passes(spot.body, call, at),
            (passes, 0) => passes,
            _ => Passes::Not,
        };
        match passes {
            Passes::Whole => Some(on),
            // What lies in the case may be something else there.
            Passes::Case => holds.way.is_empty().then_some(Holds { whole: false, ..on }),
            Passes::Not => None,
        }
    }

    /// What holds the case once it was written on.
    fn written_on(&self, used: &Used, holds: &Holds<'f>) -> Option<Holds<'f>> {
        let write = &self.blocks()[used.block].writes[used.at];
        let on = Holds {
            local: write.to.local,
            ..holds.clone()
        };
        let passes = write.to.steps.is_empty();
        match &write.makes {
            Makes::Same | Makes::Borrow => passes.then_some(on),
            Makes::Not => {
                let turned = !holds.turned;
                passes.then_some(Holds { turned, ..on })
            }
            Makes::Made(_)
            | Makes::Closure(_)
            | Makes::Tuple
            | Makes::VariantOf(_)
            | Makes::Compared { .. }
            | Makes::Computed
            | Makes::Untold => None,
        }
    }

    /// Takes in where the code branches by what `holds` holds.
    fn branches_by(
        &self,
        program: &Program<'f>,
        used: &Used,
        holds: &Holds<'f>,
        branches: &mut Branches<'_>,
    ) {
        let is_answers = holds.whole || holds.way.is_empty();
        if !is_answers || !branches.case.leads(&holds.way) {
            return;
        }
        let block = &self.blocks()[used.block];
        match used.by {
            By::Value(_) => {
                let write = &block.writes[used.at];
                let (Makes::VariantOf(of), []) =
                    (&write.makes, write.to.steps.as_slice())
                else {
                    return;
                };
                let of = program.type_of(of);
                let names = of.map_or(&[][..], |of| &of.variants);
                let names = names.iter().map(|one| (one.number, one.name));
                let names: Vec<_> = names.collect();
                let asked = self.uses(write.to.local).iter();
                for asked in asked.filter(|asked| matches!(asked.by, By::Switch)) {
                    branches.take(self, asked.block, &names, holds);
                }
            }
            By::Switch if self.locals()[holds.local].tells => {
                let [mut no, mut yes] = holds.tells;
                if holds.turned {
                    mem::swap(&mut no, &mut yes);
                }
                branches.take(self, used.block, &[("0", no), ("1", yes)], holds);
            }
            By::Arg(0) => {
                let End::Call(call) = &block.end else { return };
                if let (Some(proven), Some(next)) = (names::proves(call.to), call.next) {
                    branches.proves(used.block, next, proven, holds);
                }
            }
            By::Switch | By::Arg(_) => {}
        }
    }

    /// Whether something else than an answer may lie in the local that it is put into.
    fn lies_in(&self, holds: &Holds<'_>, asked: &str) -> Lies {
        let (local, before) = (holds.local, holds.way.len());
        let given = self.given_at(local);
        let others = given.iter().filter(|(block, at)| {
            let write = self.blocks()[*block].writes.get(*at);
            write.is_some_and(|write| match &write.makes {
                Makes::Made(path) => {
                    write.to.steps.is_empty()
                        && holds.own(before, names::last(path)) != Some(asked)
                }
                _ => false,
            })
        });
        match given.len() {
            _ if self.may_be_changed(local) => Lies::Untold,
            0 | 1 => Lies::Alone,
            all if others.count() + 1 == all => Lies::BesideOther,
            _ => Lies::Untold,
        }
    }

    /// Whether what lies in a local may be changed through a borrow.
    pub(crate) fn may_be_changed(&self, local: usize) -> bool {
        self.lent().iter().any(|lent| lent.place.local == local)
            || (self.may_be_borrowed(local) && !self.perhaps(local).is_empty())
    }

    /// Whether a borrow may lead to a local, told by its own uses alone: what may be changed through a borrow is looked for in
    /// the whole body.
    fn may_be_borrowed(&self, local: usize) -> bool {
        let is_given = (1..=self.facts.args).contains(&local);
        is_given
            || self.uses(local).iter().any(|used| {
                matches!(used.by, By::Value(_))
                    && self.blocks()[used.block].writes[used.at].makes == Makes::Borrow
            })
    }

    /// The cases that lead to a part of an answer; none where the part is no case's.
    fn way_into(
        &self,
        place: &Place<&'f str>,
        holds: &Holds<'f>,
    ) -> Option<Vec<&'f str>> {
        let mut way = holds.way.clone();
        let mut of_case = false;
        for step in &place.steps {
            match step {
                Step::Behind => {}
                Step::Variant(name) => {
                    way.push(holds.own(way.len(), name)?);
                    of_case = true;
                }
                Step::Field(path) if of_case && fits("0", path) => of_case = false,
                Step::Field(_) | Step::Part(_) | Step::Element => return None,
            }
        }
        (!of_case).then_some(way)
    }

    /// Where the ways of a case and of the others, from the call at the end of `block` on, leave something else in a value
    /// by which the code branches once they have met. One that puts nothing there leaves what lay there before the call, and
    /// a value that is not fixed is taken for another one than any that is put elsewhere.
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
        let mut put: BTreeMap<usize, [BTreeSet<Put<'_>>; 2]> = BTreeMap::new();
        let mut before: BTreeMap<usize, BTreeSet<Put<'_>>> = BTreeMap::new();
        let mut first = BTreeMap::new();
        let writes = self.writes().map(|(block, at, write)| {
            let what = match (&write.makes, write.of.as_slice()) {
                (Makes::Same, [Value::Fixed(text)]) => Put::Fixed(text),
                (Makes::Made(path), _) => Put::Fixed(path),
                _ => Put::At(block, at),
            };
            (block, at, &write.to, what)
        });
        let answers = self.calls().map(|(block, call)| {
            let at = self.blocks()[block].writes.len();
            (block, at, &call.result, Put::At(block, at))
        });
        for (block, at, to, what) in writes.chain(answers) {
            let local = to.local;
            if !to.steps.is_empty() || !self.locals()[local].tells {
                continue;
            }
            if !right[block] && !wrong[block] {
                before.entry(local).or_default().insert(what);
                continue;
            }
            for (side, reached) in [&right, &wrong].into_iter().enumerate() {
                if reached[block] {
                    put.entry(local).or_default()[side].insert(what);
                    first.entry(local).or_insert((block, at));
                }
            }
        }
        let differ = put.iter().filter(|(local, [mine, theirs])| {
            let (written, other) = match (mine.is_empty(), theirs.is_empty()) {
                (false, false) => return mine != theirs,
                (false, true) => (mine, before.get(local)),
                (true, _) => (theirs, before.get(local)),
            };
            other != Some(written)
        });
        let met: Vec<bool> = right.iter().zip(&wrong).map(|(a, b)| *a && *b).collect();
        let mut differ = differ.filter(|(local, _)| self.is_asked(**local, &met));
        differ
            .next()
            .and_then(|(local, _)| first.get(local).copied())
    }

    /// Whether the code branches by a local in one of the blocks `at`.
    fn is_asked(&self, local: usize, at: &[bool]) -> bool {
        let mut seen = BTreeSet::new();
        let mut todo = vec![local];
        while let Some(local) = todo.pop() {
            if !seen.insert(local) {
                continue;
            }
            for used in self.uses(local) {
                match used.by {
                    By::Switch if at[used.block] => return true,
                    By::Switch => continue,
                    By::Arg(_) => continue,
                    By::Value(_) => {}
                }
                let write = &self.blocks()[used.block].writes[used.at];
                let passes = match &write.makes {
                    Makes::Same | Makes::Borrow | Makes::VariantOf(_) | Makes::Not => {
                        true
                    }
                    Makes::Made(_)
                    | Makes::Closure(_)
                    | Makes::Tuple
                    | Makes::Compared { .. }
                    | Makes::Computed
                    | Makes::Untold => false,
                };
                todo.extend(
                    (passes && write.to.steps.is_empty()).then_some(write.to.local),
                );
            }
        }
        false
    }
}

/// What is put into a local.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Put<'c> {
    /// This value.
    Fixed(&'c str),
    /// What the write at this place of a block puts there, or the call at its end.
    At(usize, usize),
}

/// What one case says of the way that the branch takes for it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Says {
    Right,
    Wrong,
    Later,
}
