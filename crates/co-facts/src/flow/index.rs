//! Where a crate's code calls, hands on, makes and sets what.

use super::{
    Body,
    End,
    Inside,
    Makes,
    Name,
    Spot,
    Step,
    Value,
};
use serde::{
    Deserialize,
    Serialize,
};
use std::collections::{
    BTreeMap,
    BTreeSet,
};

/// A list for each of some names, by their order.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lists<V>(Vec<(Name, Vec<V>)>);

impl<V> Lists<V> {
    /// The list of `name`; an empty one where it has none.
    pub fn of(&self, name: Name) -> &[V] {
        self.0
            .binary_search_by_key(&name, |(name, _)| *name)
            .ok()
            .and_then(|at| self.0.get(at))
            .map_or(&[], |(_, list)| list)
    }

    /// The names that have one.
    pub fn names(&self) -> impl Iterator<Item = Name> {
        self.0.iter().map(|(name, _)| *name)
    }
}

impl<V> From<BTreeMap<Name, Vec<V>>> for Lists<V> {
    fn from(lists: BTreeMap<Name, Vec<V>>) -> Self {
        Self(lists.into_iter().collect())
    }
}

/// The places of a crate by what they name. A body's number is its own in the crate.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    /// The bodies with a path.
    pub bodies: Lists<usize>,
    /// The bodies that stand for a trait's function.
    pub implementing: Lists<usize>,
    /// Where a function is called, by the name in the code and by the one that runs.
    pub callers: Lists<Spot>,
    /// Where a value's end runs a function `Drop::drop`.
    pub ends: Lists<Spot>,
    /// Where another crate's function is given a value of a type.
    pub taken: Lists<Spot>,
    /// Where a function is handed on as a value, or a constant or a static that is not fixed is read.
    pub handed: Lists<Spot>,
    /// Where a struct or a variant is made.
    pub makers: Lists<Spot>,
    /// Where a field is given something by itself.
    pub setters: Lists<Spot>,
    /// Where a field is lent to be changed.
    pub lenders: Lists<Spot>,
    /// Where a closure is made.
    pub closures: Lists<Spot>,
    /// Where the variant of an enum's value is asked for.
    pub asked: Lists<Spot>,
    /// The fields that are read somewhere.
    pub read: Vec<Name>,
    /// The calls that run a function which they do not name, or hand on what may run one.
    pub running: Vec<Spot>,
}

impl Index {
    pub(crate) fn new(bodies: &[(Body<Name>, Inside<Name>)]) -> Self {
        let mut found = Found::default();
        for (number, (body, inside)) in bodies.iter().enumerate() {
            found.bodies.entry(body.path).or_default().push(number);
            if let Some(of) = body.implements {
                found.implementing.entry(of).or_default().push(number);
            }
            found.take(number, inside);
        }
        Self {
            bodies: found.bodies.into(),
            implementing: found.implementing.into(),
            callers: found.callers.into(),
            ends: found.ends.into(),
            taken: found.taken.into(),
            handed: found.handed.into(),
            makers: found.makers.into(),
            setters: found.setters.into(),
            lenders: found.lenders.into(),
            closures: found.closures.into(),
            asked: found.asked.into(),
            read: found.read.into_iter().collect(),
            running: found.running,
        }
    }
}

type Spots = BTreeMap<Name, Vec<Spot>>;

/// An index on its way.
#[derive(Default)]
struct Found {
    bodies: BTreeMap<Name, Vec<usize>>,
    implementing: BTreeMap<Name, Vec<usize>>,
    callers: Spots,
    ends: Spots,
    taken: Spots,
    handed: Spots,
    makers: Spots,
    setters: Spots,
    lenders: Spots,
    closures: Spots,
    asked: Spots,
    read: BTreeSet<Name>,
    running: Vec<Spot>,
}

impl Found {
    fn take(&mut self, body: usize, inside: &Inside<Name>) {
        for (block, one) in inside.blocks.iter().enumerate() {
            let spot = |at| Spot { body, block, at };
            for (at, write) in one.writes.iter().enumerate() {
                let made = match &write.makes {
                    Makes::Made(path) => Some((&mut self.makers, path)),
                    Makes::Closure(path) => Some((&mut self.closures, path)),
                    Makes::VariantOf(path) => Some((&mut self.asked, path)),
                    _ => None,
                };
                if let Some((list, path)) = made {
                    list.entry(*path).or_default().push(spot(at));
                }
                if let Some(field) = write.to.field() {
                    self.setters.entry(*field).or_default().push(spot(at));
                }
                let local = inside.locals.get(write.to.local);
                let lends = write.makes == Makes::Borrow
                    && local.is_some_and(|local| local.may_change);
                if let [Value::Place(of)] = write.of.as_slice()
                    && lends
                    && let Some(field) = of.field()
                {
                    self.lenders.entry(*field).or_default().push(spot(at));
                }
                self.values(&write.of, spot(at));
            }
            if let End::Drop { runs, .. } = &one.end {
                for path in runs {
                    let list = self.ends.entry(*path).or_default();
                    list.push(spot(one.writes.len()));
                }
            }
            if let End::Call(call) = &one.end {
                let end = spot(one.writes.len());
                self.callers.entry(call.to).or_default().push(end);
                if call.real != call.to {
                    self.callers.entry(call.real).or_default().push(end);
                }
                if let Some(field) = call.result.field() {
                    self.setters.entry(*field).or_default().push(end);
                }
                for of in &call.types {
                    self.taken.entry(*of).or_default().push(end);
                }
                if call.by.is_some() || (0..call.args.len()).any(|at| call.may_run(at)) {
                    self.running.push(end);
                }
                self.values(call.by.as_slice(), end);
                self.values(&call.args, end);
            }
        }
    }

    fn values(&mut self, values: &[Value<Name>], spot: Spot) {
        for value in values {
            match value {
                Value::Function(path) => {
                    self.handed.entry(*path).or_default().push(spot);
                }
                Value::Place(place) => {
                    self.read
                        .extend(place.steps.iter().filter_map(|step| match step {
                            Step::Field(path) => Some(*path),
                            Step::Behind
                            | Step::Variant(_)
                            | Step::Part(_)
                            | Step::Element => None,
                        }));
                }
                Value::Untold(of) => {
                    for path in of {
                        self.handed.entry(*path).or_default().push(spot);
                    }
                }
                Value::Fixed(_) => {}
            }
        }
    }
}
