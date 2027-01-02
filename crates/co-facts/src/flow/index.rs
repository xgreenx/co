//! Where a crate's code calls, hands on, makes and sets what.

use super::{
    Body,
    Call,
    End,
    Inside,
    Makes,
    Misfit,
    Name,
    Spot,
    Step,
    Value,
    purse,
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
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(bound(deserialize = "V: Deserialize<'de>"))]
pub struct Lists<V>(#[serde(deserialize_with = "purse::list")] Vec<List<V>>);

/// The list of one name.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(bound(deserialize = "V: Deserialize<'de>"))]
struct List<V> {
    name: Name,
    #[serde(deserialize_with = "purse::list")]
    of: Vec<V>,
}

impl<V> Lists<V> {
    /// The list of `name`; an empty one where it has none.
    pub fn of(&self, name: Name) -> &[V] {
        self.0
            .binary_search_by_key(&name, |list| list.name)
            .ok()
            .and_then(|at| self.0.get(at))
            .map_or(&[], |list| &list.of)
    }

    /// The names that have one.
    pub fn names(&self) -> impl Iterator<Item = Name> + '_ {
        self.0.iter().map(|list| list.name)
    }
}

impl<V> From<BTreeMap<Name, Vec<V>>> for Lists<V> {
    fn from(lists: BTreeMap<Name, Vec<V>>) -> Self {
        let lists = lists.into_iter().map(|(name, of)| List { name, of });
        Self(lists.collect())
    }
}

/// A [`Spot`] of one crate, whose body has its own number there. It takes half the room, since every check holds all of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Own {
    body: u32,
    block: u32,
    at: u32,
}

impl Own {
    /// The spot, where the crate's first body has the number `first`.
    pub fn among(self, first: usize) -> Spot {
        Spot {
            body: first + self.body as usize,
            block: self.block as usize,
            at: self.at as usize,
        }
    }
}

impl From<Spot> for Own {
    fn from(spot: Spot) -> Self {
        // No list of bodies, blocks or writes that fits the memory is as long.
        let small = |number| u32::try_from(number).unwrap_or(u32::MAX);
        Self {
            body: small(spot.body),
            block: small(spot.block),
            at: small(spot.at),
        }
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
    pub callers: Lists<Own>,
    /// Where a trait's function is called so that only the running program knows which type's runs.
    pub dynamic: Lists<Own>,
    /// Where a value's end runs a function `Drop::drop`.
    pub ends: Lists<Own>,
    /// Where another crate's function is given a value of a type.
    pub taken: Lists<Own>,
    /// Where a function is handed on as a value, or a constant or a static that is not fixed is read.
    pub handed: Lists<Own>,
    /// Where a struct or a variant is made.
    pub makers: Lists<Own>,
    /// Where a field is given something by itself.
    pub setters: Lists<Own>,
    /// Where a field is lent to be changed.
    pub lenders: Lists<Own>,
    /// Where a closure is made.
    pub closures: Lists<Own>,
    /// Where the variant of an enum's value is asked for.
    pub asked: Lists<Own>,
    /// Where a field is read.
    pub read: Lists<Own>,
    /// The constants and statics that the code names.
    #[serde(deserialize_with = "purse::list")]
    pub constants: Vec<Name>,
    /// The calls that run a function which they do not name, or hand on what may run one, but for those in `plain`.
    #[serde(deserialize_with = "purse::list")]
    pub running: Vec<Own>,
    /// Those that hand on nothing but functions by their names and closures that the body makes for them alone.
    #[serde(deserialize_with = "purse::list")]
    pub plain: Vec<Own>,
    /// Where the language itself may end the program, and why.
    #[serde(deserialize_with = "purse::list")]
    pub crashes: Vec<(Misfit, Own)>,
}

impl Index {
    /// The names that a list of places has, each once. What `dynamic` names is in `callers` too.
    pub fn names(&self) -> BTreeSet<Name> {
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
            crashes: _,
        } = self;
        let spots = [
            callers, ends, taken, handed, makers, setters, lenders, closures, asked, read,
        ];
        let spots = spots.into_iter().flat_map(Lists::names);
        spots.chain(implementing.names()).collect()
    }
}

type Spots = BTreeMap<Name, Vec<Own>>;

/// An index on its way.
#[derive(Default)]
pub(crate) struct Found {
    /// How many bodies were taken.
    taken_in: usize,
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
    running: Vec<Own>,
    plain: Vec<Own>,
    crashes: Vec<(Misfit, Own)>,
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
        let read = values.filter_map(Value::place);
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

impl From<Found> for Index {
    fn from(found: Found) -> Self {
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
            crashes: found.crashes,
        }
    }
}

impl Found {
    /// Takes in the next body of the crate with its code.
    pub(crate) fn add(&mut self, body: &Body<Name>, inside: &Inside<Name>) {
        let number = self.taken_in;
        self.taken_in += 1;
        self.bodies.entry(body.path).or_default().push(number);
        if let Some(of) = body.implements {
            self.implementing.entry(of).or_default().push(number);
        }
        self.take(number, inside);
    }

    fn take(&mut self, body: usize, inside: &Inside<Name>) {
        let crashes = inside.crashes.iter().filter_map(|crash| {
            let at = inside.blocks.get(crash.block)?.writes.len();
            let block = crash.block;
            Some((crash.by, Spot { body, block, at }.into()))
        });
        self.crashes.extend(crashes);
        let closures = inside.closures_alone();
        for (block, one) in inside.blocks.iter().enumerate() {
            let spot = |at| Own::from(Spot { body, block, at });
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

    fn values(&mut self, values: &[Value<Name>], spot: Own) {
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
