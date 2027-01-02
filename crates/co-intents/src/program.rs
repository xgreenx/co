//! The functions of all crates that were read, and where each is called, handed on and made.

use crate::{
    facts::{
        Block,
        Body,
        Call,
        CrateFacts,
        End,
        Makes,
        Place,
        Step,
        Type,
        Value,
        Write,
    },
    names,
};
use std::{
    cell::OnceCell,
    collections::{
        BTreeSet,
        HashMap,
    },
};

/// A place in the code: a write of a block, or the block's end, which comes behind its writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) struct Spot {
    pub(crate) body: usize,
    pub(crate) block: usize,
    pub(crate) at: usize,
}

impl Place {
    /// Whether one of the places is a part of the other.
    pub(crate) fn meets(&self, other: &Self) -> bool {
        self.local == other.local
            && self
                .steps
                .iter()
                .zip(&other.steps)
                .all(|(one, two)| one == two)
    }

    /// The field that it is, or that it lies in.
    pub(crate) fn field(&self) -> Option<&str> {
        self.steps.iter().rev().find_map(|step| match step {
            Step::Field(path) => Some(path.as_str()),
            Step::Variant(_) | Step::Part(_) => None,
        })
    }
}

/// A body with the ways between its blocks.
pub(crate) struct Code<'f> {
    pub(crate) facts: &'f Body,
    /// The number of its crate.
    home: usize,
    before: OnceCell<Vec<Vec<usize>>>,
    lent: OnceCell<Vec<Lent<'f>>>,
    once: OnceCell<Vec<Option<(usize, usize)>>>,
}

/// What a call may change through its argument `arg`.
pub(crate) struct Lent<'f> {
    pub(crate) block: usize,
    pub(crate) call: &'f Call,
    pub(crate) arg: usize,
    pub(crate) place: &'f Place,
}

impl<'f> Code<'f> {
    pub(crate) fn blocks(&self) -> &'f [Block] {
        &self.facts.blocks
    }

    /// Where the code goes from the end of a block.
    pub(crate) fn next(&self, block: usize) -> Vec<usize> {
        match &self.blocks()[block].end {
            End::Call(call) => call.next.into_iter().collect(),
            End::Switch { values, other, .. } => {
                values.iter().map(|(_, to)| *to).chain([*other]).collect()
            }
            End::Go { next } => next.clone(),
            End::Return {} | End::Dead {} => Vec::new(),
        }
    }

    /// The blocks that go to `block`.
    pub(crate) fn before(&self, block: usize) -> &[usize] {
        &self.before.get_or_init(|| self.all_before())[block]
    }

    fn all_before(&self) -> Vec<Vec<usize>> {
        let mut before = vec![Vec::new(); self.blocks().len()];
        for from in 0..before.len() {
            let next: BTreeSet<usize> = self.next(from).into_iter().collect();
            for to in next {
                before[to].push(from);
            }
        }
        before
    }

    /// The blocks that run from the start of `from` on, `from` among them, where the way ends behind each of `stops`.
    pub(crate) fn reached(&self, from: &[usize], stops: &BTreeSet<usize>) -> Vec<bool> {
        let mut reached = vec![false; self.blocks().len()];
        let mut todo = from.to_vec();
        while let Some(block) = todo.pop() {
            if !reached[block] {
                reached[block] = true;
                if !stops.contains(&block) {
                    todo.extend(self.next(block));
                }
            }
        }
        reached
    }

    /// The blocks that may run once `block` has.
    pub(crate) fn behind(&self, block: usize) -> Vec<bool> {
        self.reached(&self.next(block), &BTreeSet::new())
    }

    /// Whether `block` may run a second time, other than to wait for an answer.
    pub(crate) fn repeats(&self, block: usize) -> bool {
        let behind = self.behind(block);
        behind[block]
            && !self.calls().any(|(at, call)| {
                behind[at]
                    && names::fits("Future::poll", &call.to)
                    && self.behind(at)[block]
            })
    }

    /// Its calls, each with its block.
    pub(crate) fn calls(&self) -> impl Iterator<Item = (usize, &'f Call)> {
        self.blocks()
            .iter()
            .enumerate()
            .filter_map(|(at, block)| match &block.end {
                End::Call(call) => Some((at, call)),
                _ => None,
            })
    }

    /// Its writes, each with its block and its place there.
    pub(crate) fn writes(&self) -> impl Iterator<Item = (usize, usize, &'f Write)> {
        self.blocks().iter().enumerate().flat_map(|(block, one)| {
            one.writes
                .iter()
                .enumerate()
                .map(move |(at, write)| (block, at, write))
        })
    }

    /// Whether it is a closure's.
    pub(crate) fn is_closure(&self) -> bool {
        self.facts.path != self.facts.item
    }

    /// The name of what it is given as `local`.
    pub(crate) fn given(&self, local: usize) -> String {
        self.facts
            .locals
            .get(local)
            .and_then(|local| local.0.clone())
            .unwrap_or_else(|| format!("its argument {local}"))
    }

    /// Behind which block and place there a local has the one value that it ever has; none where it is written more than
    /// once, in parts, or lent to be changed.
    pub(crate) fn written_once(&self, local: usize) -> Option<(usize, usize)> {
        self.once.get_or_init(|| self.all_once())[local]
    }

    fn all_once(&self) -> Vec<Option<(usize, usize)>> {
        let given = 1..=self.facts.args;
        let mut times: Vec<usize> = (0..self.facts.locals.len())
            .map(|local| usize::from(given.contains(&local)))
            .collect();
        let mut once = vec![Some((0, 0)); times.len()];
        let writes = self
            .writes()
            .map(|(block, at, write)| (&write.to, (block, at + 1)));
        let calls = self
            .calls()
            .filter_map(|(_, call)| Some((&call.result, (call.next?, 0))));
        for (to, behind) in writes.chain(calls) {
            times[to.local] += if to.steps.is_empty() { 1 } else { 2 };
            once[to.local] = Some(behind);
        }
        for lent in self.lent() {
            times[lent.place.local] += 2;
        }
        for (times, once) in times.iter().zip(&mut once) {
            if *times != 1 {
                *once = None;
            }
        }
        once
    }

    /// What its calls are lent to change.
    pub(crate) fn lent(&self) -> &[Lent<'f>] {
        self.lent.get_or_init(|| self.all_lent())
    }

    fn all_lent(&self) -> Vec<Lent<'f>> {
        let changes = |place: &Place| {
            place.steps.is_empty() && self.facts.locals[place.local].1.starts_with("&mut")
        };
        let mut borrowed: HashMap<usize, &'f Place> = HashMap::new();
        for (_, _, write) in self.writes() {
            if let (Makes::Borrow | Makes::Same, [Value::Place(from)]) =
                (&write.makes, write.of.as_slice())
                && changes(&write.to)
            {
                borrowed.entry(write.to.local).or_insert(from);
            }
        }
        let of = |arg: &'f Value| {
            let Value::Place(place) = arg else {
                return None;
            };
            let mut place = place;
            // Each borrow is written once, so a second look at one ends the way.
            for _ in 0..=borrowed.len() {
                if !changes(place) {
                    return Some(place);
                }
                match borrowed.get(&place.local) {
                    Some(from) => place = from,
                    None => return (place.local <= self.facts.args).then_some(place),
                }
            }
            None
        };
        let args = self.calls().flat_map(|(block, call)| {
            let args = call.args.iter().enumerate();
            args.map(move |(arg, value)| (block, call, arg, value))
        });
        let args = args.filter(
            |(_, _, _, value)| matches!(value, Value::Place(place) if changes(place)),
        );
        args.filter_map(|(block, call, arg, value)| {
            let place = of(value)?;
            Some(Lent {
                block,
                call,
                arg,
                place,
            })
        })
        .collect()
    }
}

/// What stands under each path, in the order of the facts.
struct Index<'f, V>(HashMap<&'f str, Vec<V>>);

impl<V> Default for Index<'_, V> {
    fn default() -> Self {
        Self(HashMap::new())
    }
}

impl<'f, V> Index<'f, V> {
    fn put(&mut self, path: &'f str, value: V) {
        self.0.entry(path).or_default().push(value);
    }

    fn at(&self, path: &str) -> &[V] {
        self.0.get(path).map_or(&[], Vec::as_slice)
    }
}

/// All crates that were read.
pub struct Program<'f> {
    crates: Vec<&'f str>,
    pub(crate) bodies: Vec<Code<'f>>,
    by_path: Index<'f, usize>,
    callers: Index<'f, Spot>,
    handed: Index<'f, Spot>,
    makers: Index<'f, Spot>,
    /// Where a field is given something by itself, and where it is lent to be changed.
    setters: Index<'f, Spot>,
    lenders: Index<'f, Spot>,
    closures: HashMap<(usize, &'f str), Vec<Spot>>,
    implementing: Index<'f, usize>,
    types: HashMap<&'f str, &'f Type>,
}

impl<'f> Program<'f> {
    /// The crates whose facts these are.
    pub fn new(facts: &'f [CrateFacts]) -> Self {
        let mut program = Self {
            crates: facts.iter().map(|one| one.name.as_str()).collect(),
            bodies: Vec::new(),
            by_path: Index::default(),
            callers: Index::default(),
            handed: Index::default(),
            makers: Index::default(),
            setters: Index::default(),
            lenders: Index::default(),
            closures: HashMap::new(),
            implementing: Index::default(),
            types: HashMap::new(),
        };
        program.crates.sort_unstable();
        program.crates.dedup();
        for (home, one) in facts.iter().enumerate() {
            program
                .types
                .extend(one.types.iter().map(|one| (one.path.as_str(), one)));
            for body in &one.bodies {
                program.take(home, body);
            }
        }
        program
    }

    fn take(&mut self, home: usize, body: &'f Body) {
        let number = self.bodies.len();
        self.by_path.put(&body.path, number);
        if let Some(of) = &body.implements {
            self.implementing.put(of, number);
        }
        for (block, one) in body.blocks.iter().enumerate() {
            let spot = |at| Spot {
                body: number,
                block,
                at,
            };
            for (at, write) in one.writes.iter().enumerate() {
                match &write.makes {
                    Makes::Made(path) => self.makers.put(path, spot(at)),
                    Makes::Closure(path) => {
                        let made = self.closures.entry((home, path)).or_default();
                        made.push(spot(at));
                    }
                    _ => {}
                }
                if let Some(field) = write.to.field() {
                    self.setters.put(field, spot(at));
                }
                let lends = write.makes == Makes::Borrow
                    && body.locals[write.to.local].1.starts_with("&mut");
                if let [Value::Place(of)] = write.of.as_slice()
                    && lends
                    && let Some(field) = of.field()
                {
                    self.lenders.put(field, spot(at));
                }
                self.hand(&write.of, spot(at));
            }
            if let End::Call(call) = &one.end {
                let end = spot(one.writes.len());
                self.callers.put(&call.to, end);
                if call.real != call.to {
                    self.callers.put(&call.real, end);
                }
                if let Some(field) = call.result.field() {
                    self.setters.put(field, end);
                }
                self.hand(&call.args, end);
            }
        }
        self.bodies.push(Code {
            facts: body,
            home,
            before: OnceCell::new(),
            lent: OnceCell::new(),
            once: OnceCell::new(),
        });
    }

    fn hand(&mut self, values: &'f [Value], spot: Spot) {
        for value in values {
            if let Value::Function(path) = value {
                self.handed.put(path, spot);
            }
        }
    }

    /// The names of the crates.
    pub fn crates(&self) -> &[&'f str] {
        &self.crates
    }

    /// The body that runs as `path` where `from` names it; none where several could.
    pub(crate) fn body(&self, from: usize, path: &str) -> Option<usize> {
        let all = self.bodies_of(path);
        let home = self.bodies[from].home;
        let mut here = all.iter().filter(|one| self.bodies[**one].home == home);
        match (here.next(), here.next(), all) {
            (Some(one), None, _) | (None, None, [one]) => Some(*one),
            _ => None,
        }
    }

    /// The bodies with this path: a library and its program may share one, and so do functions that a macro writes.
    pub(crate) fn bodies_of(&self, path: &str) -> &[usize] {
        self.by_path.at(path)
    }

    /// Where a function is called, by its own path or as the trait's function that it is.
    pub(crate) fn callers(&self, path: &str) -> &[Spot] {
        self.callers.at(path)
    }

    /// Where a body is run: its calls, also those by its trait, or where its closure is made; and why there may be more.
    pub(crate) fn runs_of(&self, body: usize) -> (BTreeSet<Spot>, Option<String>) {
        let facts = self.bodies[body].facts;
        if self.bodies[body].is_closure() {
            let made: BTreeSet<Spot> = self.maker(body).into_iter().collect();
            let unseen = made
                .is_empty()
                .then(|| "where its closure is made is not told");
            return (made, unseen.map(str::to_owned));
        }
        let mut runs: BTreeSet<Spot> =
            self.callers(&facts.path).iter().copied().collect();
        let mut handed = self.handed(&facts.path).first();
        if let Some(of) = &facts.implements {
            let dynamic =
                |spot: &&Spot| self.call(**spot).is_some_and(|call| call.dynamic);
            runs.extend(self.callers(of).iter().filter(dynamic));
            handed = handed.or_else(|| self.handed(of).first());
        }
        let name = names::short(&facts.path);
        let unseen = match handed {
            Some(spot) => Some(format!("{name} is handed on at {}", self.told(*spot))),
            None if facts.implements.is_some() && runs.is_empty() => Some(format!(
                "{name} is a trait's function, which other code runs"
            )),
            None => None,
        };
        (runs, unseen)
    }

    /// Where a function is handed on as a value.
    pub(crate) fn handed(&self, path: &str) -> &[Spot] {
        self.handed.at(path)
    }

    /// Where a struct or a variant is made.
    pub(crate) fn makers(&self, path: &str) -> &[Spot] {
        self.makers.at(path)
    }

    /// Where a field is given something by itself.
    pub(crate) fn setters(&self, field: &str) -> &[Spot] {
        self.setters.at(field)
    }

    /// Where a field is lent to be changed.
    pub(crate) fn lenders(&self, field: &str) -> &[Spot] {
        self.lenders.at(field)
    }

    /// Where the closure with this body is made; none where several have its path.
    pub(crate) fn maker(&self, closure: usize) -> Option<Spot> {
        let code = &self.bodies[closure];
        let made = self.closures.get(&(code.home, code.facts.path.as_str()))?;
        match made.as_slice() {
            [one] => Some(*one),
            _ => None,
        }
    }

    /// Our functions that a call of this trait's function may run.
    pub(crate) fn implementing(&self, of: &str) -> &[usize] {
        self.implementing.at(of)
    }

    pub(crate) fn type_of(&self, path: &str) -> Option<&'f Type> {
        self.types.get(path).copied()
    }

    /// The call at the end of a spot's block.
    pub(crate) fn call(&self, spot: Spot) -> Option<&'f Call> {
        match &self.bodies[spot.body].blocks()[spot.block].end {
            End::Call(call) => Some(call),
            _ => None,
        }
    }

    /// The write at a spot; none at a block's end.
    pub(crate) fn write(&self, spot: Spot) -> Option<&'f Write> {
        self.bodies[spot.body].blocks()[spot.block]
            .writes
            .get(spot.at)
    }

    /// The line of a spot; none at the end of a block that calls nothing.
    pub(crate) fn line(&self, spot: Spot) -> Option<u32> {
        let write = self.write(spot).map(|write| write.line);
        write.or_else(|| self.call(spot).map(|call| call.line))
    }

    /// File and line of a spot.
    pub(crate) fn told(&self, spot: Spot) -> String {
        let body = self.bodies[spot.body].facts;
        format!("{}:{}", body.file, self.line(spot).unwrap_or(body.line))
    }

    /// All functions that the code has, calls or hands on.
    pub(crate) fn functions(&self) -> BTreeSet<&'f str> {
        self.own()
            .into_iter()
            .chain(self.callers.0.keys().copied())
            .chain(self.handed.0.keys().copied())
            .filter(|path| !path.is_empty())
            .collect()
    }

    /// The functions whose code was read.
    pub(crate) fn own(&self) -> BTreeSet<&'f str> {
        let item = |path: &&str| {
            self.bodies_of(path)
                .iter()
                .any(|one| !self.bodies[*one].is_closure())
        };
        self.by_path.0.keys().copied().filter(item).collect()
    }

    /// The structs and variants that are made somewhere.
    pub(crate) fn made(&self) -> BTreeSet<&'f str> {
        self.makers.0.keys().copied().collect()
    }

    /// The enums whose variants are known.
    pub(crate) fn enums(&self) -> BTreeSet<&'f str> {
        let of = self.types.iter().filter(|(_, of)| !of.variants.is_empty());
        of.map(|(path, _)| *path).collect()
    }
}
