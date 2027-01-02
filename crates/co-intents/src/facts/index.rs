//! Where a crate's code calls, hands on, makes and sets what.

use super::{
    Body,
    Call,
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
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    slice,
};

/// A list for each of some names, by their order.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Lists<V>(Vec<(Name, Vec<V>)>);

impl<V> Lists<V> {
    pub(crate) fn of(&self, name: Name) -> &[V] {
        self.0
            .binary_search_by_key(&name, |(name, _)| *name)
            .ok()
            .and_then(|at| self.0.get(at))
            .map_or(&[], |(_, list)| list)
    }

    pub(crate) fn names(&self) -> impl Iterator<Item = Name> {
        self.0.iter().map(|(name, _)| *name)
    }
}

impl<V> From<BTreeMap<Name, Vec<V>>> for Lists<V> {
    fn from(lists: BTreeMap<Name, Vec<V>>) -> Self {
        Self(lists.into_iter().collect())
    }
}

/// The places of a crate by what they name. A body's number is its own in the crate.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Index {
    /// The bodies with a path.
    pub(crate) bodies: Lists<usize>,
    /// The bodies that stand for a trait's function.
    pub(crate) implementing: Lists<usize>,
    /// Where a function is called, by the name in the code and by the one that runs.
    pub(crate) callers: Lists<Spot>,
    /// Where a trait's function is called so that only the running program knows which type's runs.
    pub(crate) dynamic: Lists<Spot>,
    /// Where a value's end runs a function `Drop::drop`.
    pub(crate) ends: Lists<Spot>,
    /// Where another crate's function is given a value of a type.
    pub(crate) taken: Lists<Spot>,
    /// Where a function is handed on as a value, or a constant or a static that is not fixed is read.
    pub(crate) handed: Lists<Spot>,
    /// Where a struct or a variant is made.
    pub(crate) makers: Lists<Spot>,
    /// Where a field is given something by itself.
    pub(crate) setters: Lists<Spot>,
    /// Where a field is lent to be changed.
    pub(crate) lenders: Lists<Spot>,
    /// Where a closure is made.
    pub(crate) closures: Lists<Spot>,
    /// Where the variant of an enum's value is asked for.
    pub(crate) asked: Lists<Spot>,
    /// Where a field is read.
    pub(crate) read: Lists<Spot>,
    /// The constants and statics that the code names.
    pub(crate) constants: Vec<Name>,
    /// The calls that run a function which they do not name, or hand on what may run one, but for those in `plain`.
    pub(crate) running: Vec<Spot>,
    /// Those that hand on nothing but functions by their names and closures that the body makes for them alone.
    pub(crate) plain: Vec<Spot>,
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
            dynamic: found.dynamic.into(),
            ends: found.ends.into(),
            taken: found.taken.into(),
            handed: found.handed.into(),
            makers: found.makers.into(),
            setters: found.setters.into(),
            lenders: found.lenders.into(),
            closures: found.closures.into(),
            asked: found.asked.into(),
            read: found.read.into(),
            constants: found.constants.into_iter().collect(),
            running: found.running,
            plain: found.plain,
        }
    }

    /// The names that a list of places has, each once. What `dynamic` names is in `callers` too.
    pub(crate) fn names(&self) -> BTreeSet<Name> {
        // A list that is left out here is found by no name, so a new one has to say whether it is.
        let Self {
            bodies: _,
            implementing,
            callers,
            dynamic: _,
            ends,
            taken,
            handed,
            makers,
            setters,
            lenders,
            closures,
            asked,
            read,
            constants: _,
            running: _,
            plain: _,
        } = self;
        let spots = [
            callers, ends, taken, handed, makers, setters, lenders, closures, asked, read,
        ];
        let spots = spots.into_iter().flat_map(Lists::names);
        spots.chain(implementing.names()).collect()
    }
}

type Spots = BTreeMap<Name, Vec<Spot>>;

/// An index on its way.
#[derive(Default)]
struct Found {
    bodies: BTreeMap<Name, Vec<usize>>,
    implementing: BTreeMap<Name, Vec<usize>>,
    callers: Spots,
    dynamic: Spots,
    ends: Spots,
    taken: Spots,
    handed: Spots,
    makers: Spots,
    setters: Spots,
    lenders: Spots,
    closures: Spots,
    asked: Spots,
    read: Spots,
    constants: BTreeSet<Name>,
    running: Vec<Spot>,
    plain: Vec<Spot>,
}

impl Inside<Name> {
    /// The locals of a body that are given a closure and read once: what lies in one is that closure and what it took.
    fn closures_alone(&self) -> BTreeSet<usize> {
        let writes = || self.blocks.iter().flat_map(|block| &block.writes);
        let calls = || {
            self.blocks.iter().filter_map(|block| match &block.end {
                End::Call(call) => Some(call),
                _ => None,
            })
        };
        let given = writes().map(|write| &write.to);
        let given = given.chain(calls().map(|call| &call.result));
        let values = writes().flat_map(|write| &write.of);
        let values =
            values.chain(calls().flat_map(|call| call.args.iter().chain(&call.by)));
        let read = values.filter_map(|value| match value {
            Value::Place(place) => Some(place),
            _ => None,
        });
        let mut times = BTreeMap::new();
        for place in given.chain(read) {
            *times.entry(place.local).or_insert(0) += 1;
        }
        let closures = writes().filter(|write| matches!(write.makes, Makes::Closure(_)));
        let whole = closures.filter(|write| write.to.steps.is_empty());
        let locals = whole.map(|write| write.to.local);
        locals.filter(|local| times[local] == 2).collect()
    }
}

impl Call<Name> {
    /// Whether it hands on nothing that may run but functions by their names and what lies in these locals.
    fn is_plain(&self, closures: &BTreeSet<usize>) -> bool {
        let mut args = self.args.iter().enumerate();
        self.by.is_none()
            && args.all(|(at, arg)| match arg {
                _ if !self.may_run(at) => true,
                Value::Place(place) => {
                    place.steps.is_empty() && closures.contains(&place.local)
                }
                Value::Function(_) | Value::Fixed(_) | Value::Named(_) => true,
                Value::Untold(_) => false,
            })
    }
}

impl Found {
    fn take(&mut self, body: usize, inside: &Inside<Name>) {
        let closures = inside.closures_alone();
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
            if let End::Switch { on, .. } = &one.end {
                self.values(slice::from_ref(on), spot(one.writes.len()));
            }
            if let End::Call(call) = &one.end {
                let end = spot(one.writes.len());
                self.callers.entry(call.to).or_default().push(end);
                if call.dynamic {
                    self.dynamic.entry(call.to).or_default().push(end);
                }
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
                    let list = match call.is_plain(&closures) {
                        true => &mut self.plain,
                        false => &mut self.running,
                    };
                    list.push(end);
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
                    let fields = place.steps.iter().filter_map(|step| match step {
                        Step::Field(path) => Some(*path),
                        _ => None,
                    });
                    for path in fields {
                        self.read.entry(path).or_default().push(spot);
                    }
                }
                Value::Named(path) => {
                    self.constants.insert(*path);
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
