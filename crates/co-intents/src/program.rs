//! The functions of all crates that were read, and where each is called, handed on and made.

pub(crate) use crate::facts::Spot;
use crate::{
    facts::{
        Block,
        Body,
        Call,
        CrateFacts,
        End,
        Index,
        Inside,
        Lists,
        Local,
        Makes,
        Name,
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

/// A body with the ways between its blocks.
pub(crate) struct Code<'f> {
    pub(crate) facts: Body<&'f str>,
    /// The number of its crate.
    home: usize,
    of: &'f CrateFacts,
    /// Its number in the crate.
    number: usize,
    inside: OnceCell<Inside<&'f str>>,
    before: OnceCell<Vec<Vec<usize>>>,
    lent: OnceCell<Vec<Lent<'f>>>,
    borrowed: OnceCell<HashMap<usize, Place<&'f str>>>,
    once: OnceCell<Vec<Option<(usize, usize)>>>,
    runs: OnceCell<(BTreeSet<Spot>, Option<String>)>,
}

/// What a call is lent and may change.
pub(crate) struct Lent<'f> {
    /// The block that ends with the call.
    pub(crate) block: usize,
    /// The number of the argument, from 0.
    pub(crate) arg: usize,
    pub(crate) place: Place<&'f str>,
}

impl<'f> Code<'f> {
    fn inside(&self) -> &Inside<&'f str> {
        self.inside.get_or_init(|| self.of.inside(self.number))
    }

    pub(crate) fn blocks(&self) -> &[Block<&'f str>] {
        &self.inside().blocks
    }

    pub(crate) fn locals(&self) -> &[Local<&'f str>] {
        &self.inside().locals
    }

    /// Where the code goes from the end of a block.
    pub(crate) fn next(&self, block: usize) -> Vec<usize> {
        match &self.blocks()[block].end {
            End::Call(call) => call.next.into_iter().collect(),
            End::Switch { values, other, .. } => {
                values.iter().map(|(_, to)| *to).chain([*other]).collect()
            }
            End::Drop { next, .. } | End::Go(next) => vec![*next],
            End::Return | End::Dead => Vec::new(),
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
                    && names::fits("Future::poll", call.to)
                    && self.behind(at)[block]
            })
    }

    /// Its calls, each with its block.
    pub(crate) fn calls(&self) -> impl Iterator<Item = (usize, &Call<&'f str>)> {
        self.blocks()
            .iter()
            .enumerate()
            .filter_map(|(at, block)| match &block.end {
                End::Call(call) => Some((at, call)),
                _ => None,
            })
    }

    /// Its writes, each with its block and its place there.
    pub(crate) fn writes(&self) -> impl Iterator<Item = (usize, usize, &Write<&'f str>)> {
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
        self.locals()
            .get(local)
            .and_then(|local| local.name)
            .map_or_else(|| format!("its argument {local}"), str::to_owned)
    }

    /// Behind which block and place there a local has the one value that it ever has; none where it is written more than
    /// once, in parts, or lent to be changed.
    pub(crate) fn written_once(&self, local: usize) -> Option<(usize, usize)> {
        self.once.get_or_init(|| self.all_once())[local]
    }

    fn all_once(&self) -> Vec<Option<(usize, usize)>> {
        let given = 1..=self.facts.args;
        let mut times: Vec<usize> = (0..self.locals().len())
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
        for to in self
            .writes()
            .filter_map(|(_, _, write)| self.borrowed(&write.to))
        {
            times[to.local] += 2;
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
        let mut all = Vec::new();
        for (block, call) in self.calls() {
            for (arg, value) in call.args.iter().enumerate() {
                let Value::Place(place) = value else {
                    continue;
                };
                if !self.changes(place) {
                    continue;
                }
                let of = self.borrows().get(&place.local).cloned();
                let given = || (place.local <= self.facts.args).then(|| place.clone());
                if let Some(place) = of.or_else(given) {
                    all.push(Lent { block, arg, place });
                }
            }
        }
        all
    }

    /// Whether it is a borrow by which something may be changed.
    fn changes(&self, place: &Place<&'f str>) -> bool {
        place.steps.is_empty() && self.locals()[place.local].may_change
    }

    /// The place of this body that `place` leads to through a borrow which may change it.
    pub(crate) fn borrowed(&self, place: &Place<&'f str>) -> Option<Place<&'f str>> {
        let [Step::Behind, rest @ ..] = place.steps.as_slice() else {
            return None;
        };
        let of = self.borrows().get(&place.local)?;
        Some(Place {
            local: of.local,
            steps: [&of.steps, rest].concat(),
        })
    }

    /// What each borrow in this body that may change something borrows.
    fn borrows(&self) -> &HashMap<usize, Place<&'f str>> {
        self.borrowed.get_or_init(|| self.all_borrows())
    }

    fn all_borrows(&self) -> HashMap<usize, Place<&'f str>> {
        let mut first = HashMap::new();
        for (_, _, write) in self.writes() {
            if let (Makes::Borrow | Makes::Same, [Value::Place(from)]) =
                (&write.makes, write.of.as_slice())
                && self.changes(&write.to)
            {
                // A borrow of what a borrow points to lends the same.
                let from = match from.steps.as_slice() {
                    [Step::Behind] => Place {
                        local: from.local,
                        steps: Vec::new(),
                    },
                    _ => from.clone(),
                };
                first.entry(write.to.local).or_insert(from);
            }
        }
        let last = first.iter().filter_map(|(local, from)| {
            let mut place = from;
            // Each borrow is written once, so a second look at one ends the way.
            for _ in 0..=first.len() {
                match first.get(&place.local) {
                    Some(from) if self.changes(place) => place = from,
                    _ => return Some((*local, place.clone())),
                }
            }
            None
        });
        last.collect()
    }
}

/// All crates that were read.
pub struct Program<'f> {
    crates: Vec<Home<'f>>,
    pub(crate) bodies: Vec<Code<'f>>,
    types: HashMap<&'f str, Type<&'f str>>,
    by_path: HashMap<&'f str, Vec<usize>>,
}

/// A crate among all.
struct Home<'f> {
    facts: &'f CrateFacts,
    /// How many bodies the crates before it have.
    first: usize,
}

impl<'f> Program<'f> {
    /// The crates whose facts these are.
    pub fn new(facts: &'f [CrateFacts]) -> Self {
        let mut program = Self {
            crates: Vec::new(),
            bodies: Vec::new(),
            types: HashMap::new(),
            by_path: HashMap::new(),
        };
        for (home, of) in facts.iter().enumerate() {
            program.crates.push(Home {
                facts: of,
                first: program.bodies.len(),
            });
            let codes = of.bodies().enumerate().map(|(number, facts)| Code {
                facts,
                home,
                of,
                number,
                inside: OnceCell::new(),
                before: OnceCell::new(),
                lent: OnceCell::new(),
                borrowed: OnceCell::new(),
                once: OnceCell::new(),
                runs: OnceCell::new(),
            });
            program.bodies.extend(codes);
            let types = of.types().map(|one| (one.path, one));
            program.types.extend(types);
        }
        for home in &program.crates {
            let index = home.facts.index();
            for name in index.bodies.names() {
                let bodies = index.bodies.of(name).iter();
                let same = program.by_path.entry(home.facts.text(name)).or_default();
                same.extend(bodies.map(|body| home.first + body));
            }
        }
        program
    }

    /// What `list` of each crate has for `path`, the bodies by their numbers among all.
    fn spots(&self, path: &str, list: impl Fn(&Index) -> &Lists<Spot>) -> Vec<Spot> {
        let homes = self.crates.iter();
        homes
            .flat_map(|home| {
                let name = home.facts.named(path);
                let spots =
                    name.map_or(&[][..], |name| list(home.facts.index()).of(name));
                spots.iter().map(|spot| Spot {
                    body: home.first + spot.body,
                    ..*spot
                })
            })
            .collect()
    }

    fn numbers(&self, path: &str, list: impl Fn(&Index) -> &Lists<usize>) -> Vec<usize> {
        let homes = self.crates.iter();
        homes
            .flat_map(|home| {
                let name = home.facts.named(path);
                let bodies =
                    name.map_or(&[][..], |name| list(home.facts.index()).of(name));
                bodies.iter().map(|body| home.first + body)
            })
            .collect()
    }

    /// The texts of the names that each crate's index gives.
    fn texts<I: Iterator<Item = Name>>(
        &self,
        names: impl Fn(&'f Index) -> I,
    ) -> BTreeSet<&'f str> {
        let homes = self.crates.iter();
        homes
            .flat_map(|home| names(home.facts.index()).map(|name| home.facts.text(name)))
            .collect()
    }

    /// The names of the crates.
    pub fn crates(&self) -> BTreeSet<&'f str> {
        self.crates.iter().map(|home| home.facts.name()).collect()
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
        self.by_path.get(path).map_or(&[], Vec::as_slice)
    }

    /// Where a function is called, by its own path or as the trait's function that it is.
    pub(crate) fn callers(&self, path: &str) -> Vec<Spot> {
        self.spots(path, |index| &index.callers)
    }

    /// Where a body is run: its calls, also those by its trait, or where its closure is made; and why there may be more.
    pub(crate) fn runs_of(&self, body: usize) -> &(BTreeSet<Spot>, Option<String>) {
        let runs = &self.bodies[body].runs;
        runs.get_or_init(|| self.all_runs_of(body))
    }

    fn all_runs_of(&self, body: usize) -> (BTreeSet<Spot>, Option<String>) {
        let facts = &self.bodies[body].facts;
        if self.bodies[body].is_closure() {
            let made: BTreeSet<Spot> = self.maker(body).into_iter().collect();
            let unseen = made
                .is_empty()
                .then_some("where its closure is made is not told");
            return (made, unseen.map(str::to_owned));
        }
        let mut runs: BTreeSet<Spot> = self.callers(facts.path).into_iter().collect();
        let mut handed = self.handed(facts.path).first().copied();
        if let Some(of) = facts.implements {
            let dynamic = |spot: &Spot| self.call(*spot).is_some_and(|call| call.dynamic);
            runs.extend(self.callers(of).into_iter().filter(dynamic));
            handed = handed.or_else(|| self.handed(of).first().copied());
        }
        let name = names::short(facts.path);
        let unseen = match handed {
            Some(spot) => Some(format!("{name} is handed on at {}", self.told(spot))),
            None if facts.implements.is_some() && runs.is_empty() => Some(format!(
                "{name} is a trait's function, which other code runs"
            )),
            None => None,
        };
        (runs, unseen)
    }

    /// Where a function is handed on as a value.
    pub(crate) fn handed(&self, path: &str) -> Vec<Spot> {
        self.spots(path, |index| &index.handed)
    }

    /// Where a struct or a variant is made.
    pub(crate) fn makers(&self, path: &str) -> Vec<Spot> {
        self.spots(path, |index| &index.makers)
    }

    /// Where a field is given something by itself.
    pub(crate) fn setters(&self, field: &str) -> Vec<Spot> {
        self.spots(field, |index| &index.setters)
    }

    /// Where a field is lent to be changed.
    pub(crate) fn lenders(&self, field: &str) -> Vec<Spot> {
        self.spots(field, |index| &index.lenders)
    }

    /// Where the closure with this body is made; none where several have its path.
    pub(crate) fn maker(&self, closure: usize) -> Option<Spot> {
        let code = &self.bodies[closure];
        let home = &self.crates[code.home];
        let name = home.facts.named(code.facts.path)?;
        match home.facts.index().closures.of(name) {
            [one] => Some(Spot {
                body: home.first + one.body,
                ..*one
            }),
            _ => None,
        }
    }

    /// Our functions that a call of this trait's function may run.
    pub(crate) fn implementing(&self, of: &str) -> Vec<usize> {
        self.numbers(of, |index| &index.implementing)
    }

    /// Where the code asks which variant of this enum a value is.
    pub(crate) fn asked(&self, path: &str) -> Vec<Spot> {
        self.spots(path, |index| &index.asked)
    }

    pub(crate) fn type_of(&self, path: &str) -> Option<&Type<&'f str>> {
        self.types.get(path)
    }

    /// The names of the fields of a struct or of a variant, in the order in which they are given.
    pub(crate) fn fields_of(&self, made: &str) -> &[&'f str] {
        if let Some(of) = self.type_of(made) {
            return &of.fields;
        }
        let variant = made.rsplit_once("::").and_then(|(of, name)| {
            let mut variants = self.type_of(of)?.variants.iter();
            variants.find(|one| one.name == name)
        });
        variant.map_or(&[], |one| &one.fields)
    }

    /// The call at the end of a spot's block.
    pub(crate) fn call(&self, spot: Spot) -> Option<&Call<&'f str>> {
        match &self.bodies[spot.body].blocks()[spot.block].end {
            End::Call(call) => Some(call),
            _ => None,
        }
    }

    /// The write at a spot; none at a block's end.
    pub(crate) fn write(&self, spot: Spot) -> Option<&Write<&'f str>> {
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
        let body = &self.bodies[spot.body].facts;
        format!("{}:{}", body.file, self.line(spot).unwrap_or(body.line))
    }

    /// All functions that the code has, calls or hands on.
    pub(crate) fn functions(&self) -> BTreeSet<&'f str> {
        let named = self.texts(|index| index.callers.names().chain(index.handed.names()));
        let all = self.own().into_iter().chain(named);
        all.filter(|path| !path.is_empty()).collect()
    }

    /// The functions whose code was read.
    pub(crate) fn own(&self) -> BTreeSet<&'f str> {
        let own = self.bodies.iter().filter(|code| !code.is_closure());
        own.map(|code| code.facts.path).collect()
    }

    /// The structs and variants that are made somewhere.
    pub(crate) fn made(&self) -> BTreeSet<&'f str> {
        self.texts(|index| index.makers.names())
    }

    /// The enums whose variants are known.
    pub(crate) fn enums(&self) -> BTreeSet<&'f str> {
        let of = self.types.iter().filter(|(_, of)| !of.variants.is_empty());
        of.map(|(path, _)| *path).collect()
    }

    /// The fields that are read somewhere.
    pub(crate) fn fields(&self) -> BTreeSet<&'f str> {
        self.texts(|index| index.read.iter().copied())
    }
}
