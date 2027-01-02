//! The functions of all crates that were read, and where each is called, handed on and made.

pub(crate) use crate::facts::Spot;
use crate::{
    above::Up,
    answer::At,
    awaits::Wait,
    change::Touched,
    closures::Ran,
    facts::{
        Block,
        Body,
        Call,
        Crash,
        CrateFacts,
        End,
        Index,
        Inside,
        Kind,
        Lists,
        Local,
        Makes,
        Misfit,
        Name,
        Place,
        Step,
        Type,
        Unseen,
        Value,
        Variant,
        Why,
        Write,
    },
    names::{
        self,
        Rules,
        last,
    },
    put::{
        Marks,
        Put,
        Puts,
    },
};
use co_facts::flow::stands_apart;
use std::{
    cell::{
        OnceCell,
        RefCell,
    },
    collections::{
        BTreeSet,
        HashMap,
        HashSet,
        hash_map,
    },
    iter,
    mem,
    path::Path,
    rc::Rc,
};

/// What the language writes by `derive`, which makes nothing of its own.
const DERIVED: [&str; 9] = [
    "derive(Clone)",
    "derive(Copy)",
    "derive(Debug)",
    "derive(Default)",
    "derive(Eq)",
    "derive(Hash)",
    "derive(Ord)",
    "derive(PartialEq)",
    "derive(PartialOrd)",
];

/// A body with the ways between its blocks.
pub(crate) struct Code<'f> {
    pub(crate) facts: Body<&'f str>,
    /// The number of its crate.
    home: usize,
    of: &'f CrateFacts,
    /// Its number in the crate.
    number: usize,
    kept: OnceCell<Box<Kept<'f>>>,
}

/// A list for each of some numbers from 0, all in one.
struct Groups<T> {
    /// Where each list ends.
    ends: Vec<usize>,
    all: Vec<T>,
}

impl<T> Groups<T> {
    /// The lists of `count` numbers, each with what stands beside its number, in that order.
    fn new(count: usize, mut of: Vec<(usize, T)>) -> Self {
        of.sort_by_key(|(number, _)| *number);
        let mut ends = Vec::with_capacity(count);
        let mut end = 0;
        for number in 0..count {
            end += of[end..].iter().take_while(|(of, _)| *of == number).count();
            ends.push(end);
        }
        // It is made in the place of the larger one.
        let mut all: Vec<T> = of.into_iter().map(|(_, one)| one).collect();
        all.shrink_to_fit();
        Self { ends, all }
    }

    fn of(&self, number: usize) -> &[T] {
        let start = number.checked_sub(1).map_or(0, |before| self.ends[before]);
        &self.all[start..self.ends[number]]
    }
}

/// What is worked out of a body once it is asked about.
#[derive(Default)]
struct Kept<'f> {
    inside: OnceCell<Inside<&'f str>>,
    before: OnceCell<Groups<usize>>,
    lent: OnceCell<Vec<Lent<'f>>>,
    borrowed: OnceCell<HashMap<usize, Place<&'f str>>>,
    once: OnceCell<Vec<Option<(usize, usize)>>>,
    given: OnceCell<Groups<(usize, usize)>>,
    put: OnceCell<Put>,
    perhaps: OnceCell<HashMap<usize, Vec<Perhaps<'f>>>>,
    /// Whether the call at the end of each block runs a function of ours, as far as its name tells.
    ours: OnceCell<Vec<bool>>,
    /// What may lie in each local that was asked about.
    held: OnceCell<Vec<OnceCell<Rc<Held<'f>>>>>,
    runs: OnceCell<Runs>,
    /// Why more may run it than is seen, where only functions that it leads to do.
    round: OnceCell<Option<String>>,
    uses: OnceCell<Groups<Used>>,
    ran: OnceCell<Ran>,
    waits: OnceCell<Vec<Wait>>,
    waited: OnceCell<Rc<Up>>,
}

/// Where a body is run.
#[derive(Default)]
pub(crate) struct Runs {
    /// The calls of it, or where its closure is made.
    pub(crate) sure: BTreeSet<Spot>,
    /// The calls of its trait's function that may run another type's as well.
    pub(crate) perhaps: BTreeSet<Spot>,
    /// Why there may be more.
    unseen: Option<String>,
}

impl Runs {
    /// Whether nothing that was read runs it.
    pub(crate) fn is_empty(&self) -> bool {
        self.sure.is_empty() && self.perhaps.is_empty()
    }

    /// The calls of both kinds.
    pub(crate) fn all(&self) -> impl Iterator<Item = &Spot> {
        self.sure.iter().chain(&self.perhaps)
    }
}

/// How a body uses what lies in a local.
#[derive(Clone, Copy, Debug)]
pub(crate) enum By {
    /// As this argument of a call, from 0.
    Arg(usize),
    /// As this one of the values of a write.
    Value(usize),
    /// It branches by it.
    Switch,
}

/// A use of a local.
#[derive(Clone, Copy)]
pub(crate) struct Used {
    pub(crate) block: usize,
    pub(crate) at: usize,
    pub(crate) by: By,
}

impl Used {
    /// What is used there: the local or a part of it.
    pub(crate) fn place<'c, 'f>(&self, code: &'c Code<'f>) -> &'c Place<&'f str> {
        const NONE: &Place<&str> = &Place {
            local: 0,
            steps: Vec::new(),
        };
        let block = &code.blocks()[self.block];
        let value = match (self.by, &block.end) {
            (By::Value(number), _) => &block.writes[self.at].of[number],
            (By::Arg(number), End::Call(call)) => &call.args[number],
            (_, End::Switch { on, .. }) => on,
            _ => return NONE,
        };
        match value {
            Value::Place(place) => place,
            _ => NONE,
        }
    }
}

/// What may lie in a local. One is kept for each local that was asked about, so its names, which are in order, stand close.
#[derive(Clone)]
pub(crate) struct Held<'f> {
    /// The functions and closures that whoever has it may run, and the constants and statics that may hold others.
    pub(crate) runs: Box<[&'f str]>,
    /// The functions that are not the language's and answered something of it.
    pub(crate) answered: Box<[&'f str]>,
    /// Whether it may be something that the body is given.
    pub(crate) given: bool,
    /// Those of `runs` that the value of a constant is made of.
    pub(crate) kept: Box<[&'f str]>,
    /// Whether it may run others, which this body does not tell.
    pub(crate) untold: bool,
}

/// The same while it is found.
#[derive(Default)]
struct Holds<'f> {
    runs: BTreeSet<&'f str>,
    answered: BTreeSet<&'f str>,
    given: bool,
    kept: BTreeSet<&'f str>,
    untold: bool,
}

/// Where something may be changed through a borrow that is not followed, and what.
pub(crate) type Perhaps<'f> = (Spot, Rc<Place<&'f str>>);

/// What a local is given that may be changed through it.
#[derive(Default)]
struct Lends<'c, 'f> {
    /// What it borrows itself.
    places: Vec<&'c Place<&'f str>>,
    /// The locals that it is given and that may hold a borrow.
    through: Vec<usize>,
}

impl<'f> Holds<'f> {
    /// Takes in all that another local holds.
    fn take_all(&mut self, other: &Held<'f>, taken: bool) {
        self.runs.extend(&other.runs);
        if !taken {
            self.answered.extend(&other.answered);
            self.kept.extend(&other.kept);
            self.given |= other.given;
            self.untold |= other.untold;
        }
    }

    /// Takes in what a value may run, and answers the place where it is one. `taken` is said of a [`Way`].
    fn take<'v>(
        &mut self,
        value: &'v Value<&'f str>,
        taken: bool,
    ) -> Option<&'v Place<&'f str>> {
        match value {
            Value::Place(place) => {
                // What lies in a field may have been put there elsewhere.
                self.untold |= !taken && place.field().is_some();
                return Some(place);
            }
            Value::Function(path) => {
                self.runs.insert(path);
            }
            Value::Fixed(_) | Value::Named(_) => {}
            Value::Untold(of) => {
                self.runs.extend(of);
                if !taken {
                    self.kept.extend(of);
                }
                self.untold |= !taken && of.is_empty();
            }
        }
        None
    }
}

impl<'f> From<Holds<'f>> for Held<'f> {
    fn from(found: Holds<'f>) -> Self {
        Self {
            runs: found.runs.into_iter().collect(),
            answered: found.answered.into_iter().collect(),
            given: found.given,
            kept: found.kept.into_iter().collect(),
            untold: found.untold,
        }
    }
}

/// A local on the way to what another one holds.
#[derive(Clone, Copy)]
struct Way {
    local: usize,
    /// Whether it went into a closure, or into a function of ours, whose answer is looked at by itself.
    taken: bool,
}

/// The walk from a local to all that may lie in it.
struct HeldWalk<'f> {
    held: Holds<'f>,
    /// Of each local, whether it was seen untaken and taken.
    seen: Vec<[bool; 2]>,
    todo: Vec<Way>,
}

impl HeldWalk<'_> {
    /// Whether a local was not seen so; from now on it was. What was seen untaken told all that it tells taken.
    fn is_new(&mut self, local: usize, taken: bool) -> bool {
        let seen = &mut self.seen[local];
        !seen[0] && !mem::replace(&mut seen[usize::from(taken)], true)
    }

    fn goes_to(&mut self, way: Way) {
        if self.is_new(way.local, way.taken) {
            self.todo.push(way);
        }
    }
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
    /// The number of its crate.
    pub(crate) fn home(&self) -> usize {
        self.home
    }

    fn kept(&self) -> &Kept<'f> {
        self.kept.get_or_init(Box::default)
    }

    fn inside(&self) -> &Inside<&'f str> {
        self.kept()
            .inside
            .get_or_init(|| self.of.inside(self.number))
    }

    pub(crate) fn blocks(&self) -> &[Block<&'f str>] {
        &self.inside().blocks
    }

    pub(crate) fn locals(&self) -> &[Local<&'f str>] {
        &self.inside().locals
    }

    /// Where the code goes from the end of a block. What an `.await` runs until its answer is there is one call, so the way
    /// back to ask again is none.
    pub(crate) fn next(&self, block: usize) -> Vec<usize> {
        match &self.blocks()[block].end {
            End::Call(call) => call.next.into_iter().collect(),
            End::Switch { values, other, .. } => {
                let all = values.iter().map(|(_, to)| *to).chain([*other]);
                let waits = self.waits();
                all.filter(|to| !waits.iter().any(|wait| wait.again == (block, *to)))
                    .collect()
            }
            End::Drop { next, .. } | End::Go(next) => vec![*next],
            End::Return | End::Dead => Vec::new(),
        }
    }

    /// The blocks that go to `block`.
    pub(crate) fn before(&self, block: usize) -> &[usize] {
        self.kept()
            .before
            .get_or_init(|| self.all_before())
            .of(block)
    }

    fn all_before(&self) -> Groups<usize> {
        let count = self.blocks().len();
        let ways = (0..count).flat_map(|from| {
            let next: BTreeSet<usize> = self.next(from).into_iter().collect();
            next.into_iter().map(move |to| (to, from))
        });
        Groups::new(count, ways.collect())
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

    /// The blocks from which the code comes to one of `to`, these among them, where no way goes on back from each of `stops`.
    pub(crate) fn leading_from(
        &self,
        to: &[usize],
        stops: &BTreeSet<usize>,
    ) -> Vec<bool> {
        let mut leading = vec![false; self.blocks().len()];
        let mut todo = to.to_vec();
        while let Some(block) = todo.pop() {
            if !leading[block] {
                leading[block] = true;
                if !stops.contains(&block) {
                    todo.extend(self.before(block));
                }
            }
        }
        leading
    }

    /// The blocks behind which `block` may run.
    pub(crate) fn leading_to(&self, block: usize) -> Vec<bool> {
        self.leading_from(self.before(block), &BTreeSet::new())
    }

    /// Whether `block` may run a second time, other than to wait for an answer.
    pub(crate) fn repeats(&self, block: usize) -> bool {
        self.behind(block)[block]
    }

    /// Where async code waits for a future.
    pub(crate) fn waits(&self) -> &[Wait] {
        self.kept().waits.get_or_init(|| self.all_waits())
    }

    /// Where the future of this async body is waited for, which is worked out by `make` once.
    pub(crate) fn waited_by(&self, make: impl FnOnce() -> Rc<Up>) -> &Rc<Up> {
        self.kept().waited.get_or_init(make)
    }

    /// All that it reads, each with its place.
    pub(crate) fn values(&self) -> impl Iterator<Item = (Used, &Value<&'f str>)> {
        self.blocks().iter().enumerate().flat_map(|(block, one)| {
            let writes = one.writes.iter().enumerate();
            let written = writes.flat_map(move |(at, write)| {
                let of = write.of.iter().enumerate();
                of.map(move |(number, of)| (at, By::Value(number), of))
            });
            let (args, on) = match &one.end {
                End::Call(call) => (call.args.as_slice(), None),
                End::Switch { on, .. } => (&[][..], Some(on)),
                End::Drop { .. } | End::Go(_) | End::Return | End::Dead => {
                    (&[][..], None)
                }
            };
            let args = args.iter().enumerate();
            let args = args.map(|(number, of)| (By::Arg(number), of));
            let end = args.chain(on.map(|on| (By::Switch, on)));
            let end = end.map(|(by, of)| (one.writes.len(), by, of));
            let all = written.chain(end);
            all.map(move |(at, by, of)| (Used { block, at, by }, of))
        })
    }

    /// Where a local or a part of it is used.
    pub(crate) fn uses(&self, local: usize) -> &[Used] {
        let uses = self.kept().uses.get_or_init(|| {
            let values = self.values();
            let uses = values.filter_map(|(used, value)| match value {
                Value::Place(place) => Some((place.local, used)),
                _ => None,
            });
            Groups::new(self.locals().len(), uses.collect())
        });
        uses.of(local)
    }

    /// Where this closure runs, which is worked out by `make` once.
    pub(crate) fn ran_by(&self, make: impl FnOnce() -> Ran) -> &Ran {
        self.kept().ran.get_or_init(make)
    }

    /// The end of a block of this body, which has this number.
    pub(crate) fn end_of(&self, body: usize, block: usize) -> Spot {
        Spot {
            body,
            block,
            at: self.blocks()[block].writes.len(),
        }
    }

    /// Its calls, each with its block.
    pub(crate) fn calls(&self) -> impl Iterator<Item = (usize, &Call<&'f str>)> {
        self.blocks()
            .iter()
            .enumerate()
            .filter_map(|(at, block)| match &block.end {
                End::Call(call) => Some((at, &**call)),
                End::Switch { .. }
                | End::Drop { .. }
                | End::Go(_)
                | End::Return
                | End::Dead => None,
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
        matches!(self.facts.kind, Kind::Closure | Kind::Async)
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
        self.kept().once.get_or_init(|| self.all_once())[local]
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
        for local in self
            .kept()
            .perhaps
            .get_or_init(|| self.all_perhaps())
            .keys()
        {
            times[*local] += 2;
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
        self.kept().lent.get_or_init(|| self.all_lent())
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
        match place.steps.first() {
            Some(Step::Behind) => self.lent_by(place),
            _ => None,
        }
    }

    /// The same where `place` is read: what such a borrow is, is what it leads to.
    pub(crate) fn lent_by(&self, place: &Place<&'f str>) -> Option<Place<&'f str>> {
        let of = self.borrows().get(&place.local)?;
        Some(of.lending(&place.steps))
    }

    /// Where each local is given something, by block and place there.
    pub(crate) fn given_at(&self, local: usize) -> &[(usize, usize)] {
        let all = self.kept().given.get_or_init(|| {
            let writes = self
                .writes()
                .map(|(block, at, write)| (write.to.local, (block, at)));
            let calls = self.calls().map(|(block, call)| {
                let at = self.blocks()[block].writes.len();
                (call.result.local, (block, at))
            });
            Groups::new(self.locals().len(), writes.chain(calls).collect())
        });
        all.of(local)
    }

    /// What is put into each local by what leads to it.
    pub(crate) fn all_put(&self) -> &Put {
        self.kept().put.get_or_init(|| self.find_put())
    }

    /// Whether a local is given something once; what is written through it where it is a borrow gives it nothing.
    fn is_given_once(&self, local: usize) -> bool {
        let given = self.given_at(local).iter().filter(|(block, at)| {
            let write = self.blocks()[*block].writes.get(*at);
            !write.is_some_and(|write| write.to.steps.first() == Some(&Step::Behind))
        });
        given.count() == 1
    }

    /// What may lie in a local, through all that it is given.
    pub(crate) fn held(&self, local: usize) -> Rc<Held<'f>> {
        let held = self.helds()[local].get_or_init(|| Rc::new(self.all_held(local)));
        Rc::clone(held)
    }

    /// The same of each local, where it was asked for.
    fn helds(&self) -> &[OnceCell<Rc<Held<'f>>>] {
        let held = &self.kept().held;
        held.get_or_init(|| vec![OnceCell::new(); self.locals().len()])
    }

    fn all_held(&self, local: usize) -> Held<'f> {
        let mut walk = HeldWalk {
            held: Holds::default(),
            seen: vec![[false; 2]; self.locals().len()],
            todo: Vec::new(),
        };
        walk.goes_to(Way {
            local,
            taken: false,
        });
        // What is put somewhere is looked at once for all that it may lie in.
        let mut put = [Marks::default(), Marks::default()];
        while let Some(way) = walk.todo.pop() {
            walk.held.given |= !way.taken && (1..=self.facts.args).contains(&way.local);
            let made = self.given_at(way.local).iter();
            let made = made.map(|(block, at)| Puts::Made(*block, *at));
            let put = &mut put[usize::from(way.taken)];
            for one in made.chain(self.put_into(way.local, put)) {
                self.goes_on(&mut walk, one, way);
            }
        }
        walk.held.into()
    }

    /// Goes from a local to what it is given at one place.
    fn goes_on(&self, walk: &mut HeldWalk<'f>, one: Puts, way: Way) {
        let (values, closure, by) = match one {
            Puts::Made(block, at) => {
                let (values, closure) = self.holding(&mut walk.held, (block, at), way);
                (values, closure, None)
            }
            Puts::Given(block, by) => (self.args_of(block), false, Some(by)),
        };
        let taken = way.taken || closure;
        let values = values.iter().enumerate();
        for (_, value) in values.filter(|(arg, _)| by != Some(*arg)) {
            let Some(place) = walk.held.take(value, taken) else {
                continue;
            };
            match self.helds()[place.local].get() {
                Some(known) if walk.is_new(place.local, taken) => {
                    walk.held.take_all(known, taken);
                }
                Some(_) => {}
                None => walk.goes_to(Way {
                    local: place.local,
                    taken,
                }),
            }
        }
    }

    /// Takes into `held` what may run where a local is given something, and answers what it is given, and whether
    /// that went into a closure or a function of ours.
    fn holding(
        &self,
        held: &mut Holds<'f>,
        (number, at): (usize, usize),
        way: Way,
    ) -> (&[Value<&'f str>], bool) {
        let block = &self.blocks()[number];
        match (block.writes.get(at), &block.end) {
            (Some(write), _) => {
                match &write.makes {
                    Makes::Closure(path) => {
                        held.runs.insert(path);
                    }
                    Makes::Untold => held.untold |= !way.taken,
                    Makes::Borrow
                    | Makes::Same
                    | Makes::Made(_)
                    | Makes::Tuple
                    | Makes::VariantOf(_)
                    | Makes::Compared { .. }
                    | Makes::Not
                    | Makes::Computed => {}
                }
                (&write.of, matches!(write.makes, Makes::Closure(_)))
            }
            (None, End::Call(call)) => {
                let ours = self.is_ours(number);
                if !way.taken && ours {
                    held.answered.insert(call.real);
                }
                // Of what a body is given it makes an iterator: whoever calls the body sees what that runs.
                let goes_on = || names::fits("IntoIterator::into_iter", call.to);
                held.untold |= !way.taken && call.dynamic && !goes_on();
                (&call.args, ours)
            }
            (
                None,
                End::Switch { .. }
                | End::Drop { .. }
                | End::Go(_)
                | End::Return
                | End::Dead,
            ) => (&[], false),
        }
    }

    /// Where this local or a part of it may be changed through a borrow that leads to several places or came out of a call,
    /// and what.
    pub(crate) fn perhaps(&self, local: usize) -> &[Perhaps<'f>] {
        let all = self.kept().perhaps.get_or_init(|| self.all_perhaps());
        all.get(&local).map_or(&[], Vec::as_slice)
    }

    /// The same of all locals.
    fn all_perhaps(&self) -> HashMap<usize, Vec<Perhaps<'f>>> {
        let writes = self.writes().filter_map(|(block, at, write)| {
            let through = write.to.steps.contains(&Step::Behind);
            through.then_some((block, at, &write.to))
        });
        let calls = self.calls().flat_map(|(block, call)| {
            let at = self.blocks()[block].writes.len();
            let places = call.args.iter().filter_map(|arg| match arg {
                Value::Place(place) => self.locals()[place.local].holds.then_some(place),
                Value::Function(_)
                | Value::Fixed(_)
                | Value::Named(_)
                | Value::Untold(_) => None,
            });
            let result = call.result.steps.contains(&Step::Behind);
            places
                .chain(result.then_some(&call.result))
                .map(move |place| (block, at, place))
        });
        let mut all: HashMap<usize, Vec<Perhaps<'f>>> = HashMap::new();
        let mut lends: HashMap<usize, Lends<'_, 'f>> = HashMap::new();
        let mut lent: HashMap<usize, Vec<Rc<Place<&'f str>>>> = HashMap::new();
        for (block, at, place) in writes.chain(calls).chain(self.ends()) {
            // What a borrow of one place changes is followed; what that one holds is not.
            let sure = self.borrows().get(&place.local);
            let from = sure.map_or(place.local, |sure| sure.local);
            let spot = Spot { body: 0, block, at };
            if self.locals()[from].holds {
                let places = lent
                    .entry(from)
                    .or_insert_with(|| self.lent_through(from, &mut lends));
                for place in places {
                    all.entry(place.local)
                        .or_default()
                        .push((spot, Rc::clone(place)));
                }
            }
        }
        all
    }

    /// Where the end of a value's life may change what the value lends, by code that is not the language's: that changes
    /// nothing behind a borrow but by the code of what it holds, which is named there too.
    fn ends(&self) -> impl Iterator<Item = (usize, usize, &Place<&'f str>)> {
        let blocks = self.blocks().iter().enumerate();
        blocks.filter_map(|(number, block)| match &block.end {
            End::Drop { of, runs, .. }
                if runs.iter().any(|path| !names::is_language(path)) =>
            {
                Some((number, block.writes.len(), of))
            }
            _ => None,
        })
    }

    /// The places that whoever has a local may change, in their order.
    fn lent_through<'c>(
        &'c self,
        first: usize,
        lends: &mut HashMap<usize, Lends<'c, 'f>>,
    ) -> Vec<Rc<Place<&'f str>>> {
        let mut places = BTreeSet::new();
        let mut seen = vec![false; self.locals().len()];
        seen[first] = true;
        let mut put = Marks::default();
        let mut todo = vec![first];
        while let Some(local) = todo.pop() {
            let by_name = lends.entry(local).or_insert_with(|| {
                let mut lends = Lends::default();
                for at in self.given_at(local) {
                    self.lends_by(*at, &mut lends);
                }
                lends
            });
            let mut by_others = Lends::default();
            for one in self.put_into(local, &mut put) {
                match one {
                    Puts::Made(block, at) => self.lends_by((block, at), &mut by_others),
                    Puts::Given(block, by) => {
                        by_others
                            .through
                            .extend(self.holders(self.beside(block, by)));
                    }
                }
            }
            for lends in [&*by_name, &by_others] {
                places.extend(lends.places.iter().copied());
                let new = lends.through.iter();
                todo.extend(new.filter(|local| !mem::replace(&mut seen[**local], true)));
            }
        }
        let others = places.into_iter().filter(|place| place.local != first);
        others.cloned().map(Rc::new).collect()
    }

    /// Takes in what may be changed through what is made at a place.
    fn lends_by<'c>(&'c self, (block, at): (usize, usize), lends: &mut Lends<'c, 'f>) {
        let block = &self.blocks()[block];
        let Some(write) = block.writes.get(at) else {
            if let End::Call(call) = &block.end {
                lends.through.extend(self.holders(&call.args));
            }
            return;
        };
        // Of a part the facts do not tell whether it is a borrow to change something by.
        if let [Value::Place(of)] = write.of.as_slice()
            && (!write.to.steps.is_empty() || self.changes(&write.to))
            && match write.makes {
                Makes::Borrow => true,
                // A borrow that lies in what the body is given lends what it leads to, also as a copy.
                Makes::Same => (1..=self.facts.args).contains(&of.local),
                _ => false,
            }
        {
            lends.places.push(of);
        }
        lends.through.extend(self.holders(&write.of));
    }

    /// The locals among these values that may hold a borrow.
    fn holders<'c>(
        &'c self,
        values: impl IntoIterator<Item = &'c Value<&'f str>>,
    ) -> impl Iterator<Item = usize> {
        values.into_iter().filter_map(|value| match value {
            Value::Place(place) => {
                self.locals()[place.local].holds.then_some(place.local)
            }
            Value::Function(_) | Value::Fixed(_) | Value::Named(_) | Value::Untold(_) => {
                None
            }
        })
    }

    /// Whether the call at the end of a block runs a function of ours, as far as its name tells.
    fn is_ours(&self, block: usize) -> bool {
        let all = self.kept().ours.get_or_init(|| {
            let blocks = self.blocks().iter();
            let ours = blocks.map(|block| match &block.end {
                End::Call(call) => !names::is_language(call.real),
                End::Switch { .. }
                | End::Drop { .. }
                | End::Go(_)
                | End::Return
                | End::Dead => false,
            });
            ours.collect()
        });
        all[block]
    }

    /// What each borrow in this body that may change something borrows, where that is one place.
    pub(crate) fn borrows(&self) -> &HashMap<usize, Place<&'f str>> {
        self.kept().borrowed.get_or_init(|| self.all_borrows())
    }

    fn all_borrows(&self) -> HashMap<usize, Place<&'f str>> {
        // A borrow that is lent itself may be given another place by whoever has that.
        let lent = self
            .writes()
            .filter_map(|(_, _, write)| match write.of.as_slice() {
                [Value::Place(of)]
                    if write.makes == Makes::Borrow
                        && of.steps.is_empty()
                        && self.changes(&write.to) =>
                {
                    Some(of.local)
                }
                _ => None,
            });
        let lent: HashSet<usize> = lent.collect();
        let mut first = HashMap::new();
        for (_, _, write) in self.writes() {
            if let (Makes::Borrow | Makes::Same, [Value::Place(from)]) =
                (&write.makes, write.of.as_slice())
                && self.changes(&write.to)
                && write.to.local > self.facts.args
                && !lent.contains(&write.to.local)
                && self.is_given_once(write.to.local)
            {
                first.entry(write.to.local).or_insert_with(|| from.clone());
            }
        }
        let last = first
            .iter()
            .filter_map(|(local, from)| Some((*local, self.last_lent(from, &first)?)));
        last.collect()
    }

    /// The place that a borrow of `from` borrows in the end, where that is one: `first` has what each borrow borrows by itself.
    fn last_lent(
        &self,
        from: &Place<&'f str>,
        first: &HashMap<usize, Place<&'f str>>,
    ) -> Option<Place<&'f str>> {
        let mut place = from.clone();
        // Each borrow is written once, so a second look at one ends the way.
        for _ in 0..=first.len() {
            match first.get(&place.local) {
                Some(from) => place = from.lending(&place.steps),
                None if self.leads_elsewhere(&place) => return None,
                None => {
                    // A borrow of what a borrow points to lends the same.
                    if place.steps == [Step::Behind] {
                        place.steps.clear();
                    }
                    return Some(place);
                }
            }
        }
        None
    }

    /// Whether a borrow on the way to `place` is given another value, so that the place is not always the same.
    fn leads_elsewhere(&self, place: &Place<&'f str>) -> bool {
        let Some(last) = place.steps.iter().rposition(|step| *step == Step::Behind)
        else {
            return false;
        };
        let way = &place.steps[..last];
        let given = self.given_at(place.local).iter().filter(|(block, at)| {
            let block = &self.blocks()[*block];
            let to = match (block.writes.get(*at), &block.end) {
                (Some(write), _) => &write.to,
                (None, End::Call(call)) => &call.result,
                (None, _) => return true,
            };
            way.starts_with(&to.steps)
        });
        given.count() + usize::from((1..=self.facts.args).contains(&place.local)) > 1
    }
}

/// All crates that were read.
pub struct Program<'f> {
    facts: &'f [CrateFacts],
    unread: OnceCell<BTreeSet<Unseen>>,
    crates: Vec<Home<'f>>,
    pub(crate) bodies: Vec<Code<'f>>,
    types: HashMap<&'f str, Type<&'f str>>,
    by_path: HashMap<&'f str, Vec<usize>>,
    elsewhere: OnceCell<HashMap<&'f str, Vec<usize>>>,
    /// The functions and closures that run one which they were handed or took from around them.
    pub(crate) asking: OnceCell<HashSet<&'f str>>,
    /// The bodies that each function is written in, its closures among them.
    by_item: OnceCell<HashMap<&'f str, Vec<usize>>>,
    /// The bodies that may run a function which nothing in them names.
    pub(crate) unnamed: OnceCell<BTreeSet<usize>>,
    named: OnceCell<Named<'f>>,
    /// What the rules say of each function that was asked about.
    rules: RefCell<HashMap<&'f str, Rules>>,
    functions: OnceCell<BTreeSet<&'f str>>,
    own: OnceCell<BTreeSet<&'f str>>,
    /// The last words that several of those share.
    shared: OnceCell<BTreeSet<&'f str>>,
    /// What is not read beside what the facts themselves tell of.
    lacks: Vec<Unseen>,
    /// What the change did that these facts are the head of.
    pub(crate) touched: Option<&'f Touched>,
    /// The functions whose callers were asked for since this was last taken.
    climbed: RefCell<BTreeSet<&'f str>>,
}

/// The texts that the crates' indexes name, and what each crate calls them.
#[derive(Default)]
struct Named<'f> {
    /// For each text its first and its last entry.
    texts: HashMap<&'f str, (usize, usize)>,
    entries: Vec<Entry>,
}

/// What one crate calls a text.
struct Entry {
    home: usize,
    name: Name,
    /// The entry of the next crate that has the text.
    next: Option<usize>,
}

impl<'f> Named<'f> {
    fn put(&mut self, text: &'f str, home: usize, name: Name) {
        let at = self.entries.len();
        match self.texts.entry(text) {
            hash_map::Entry::Vacant(new) => {
                new.insert((at, at));
            }
            hash_map::Entry::Occupied(mut known) => {
                let (_, last) = known.get_mut();
                let before = &mut self.entries[mem::replace(last, at)];
                before.next = Some(at);
            }
        }
        self.entries.push(Entry {
            home,
            name,
            next: None,
        });
    }

    /// The crates that name a text, in their order, each with its name there.
    fn of(&self, text: &str) -> impl Iterator<Item = (usize, Name)> {
        let first = self.texts.get(text).map(|(first, _)| *first);
        let entries = iter::successors(first, |at| self.entries[*at].next);
        entries.map(|at| (self.entries[at].home, self.entries[at].name))
    }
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
            facts,
            unread: OnceCell::new(),
            crates: Vec::new(),
            bodies: Vec::new(),
            types: HashMap::new(),
            by_path: HashMap::new(),
            elsewhere: OnceCell::new(),
            by_item: OnceCell::new(),
            unnamed: OnceCell::new(),
            named: OnceCell::new(),
            rules: RefCell::new(HashMap::new()),
            functions: OnceCell::new(),
            own: OnceCell::new(),
            asking: OnceCell::new(),
            shared: OnceCell::new(),
            lacks: Vec::new(),
            touched: None,
            climbed: RefCell::default(),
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
                kept: OnceCell::new(),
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

    /// The same as the head of a change that `touched` these lines.
    pub fn changed_by(mut self, touched: &'f Touched) -> Self {
        self.touched = Some(touched);
        self
    }

    /// The first file of each crate.
    pub(crate) fn roots(&self) -> impl Iterator<Item = &'f str> {
        self.crates.iter().map(|home| home.facts.root())
    }

    /// The first file of the crate that a body stands in.
    pub(crate) fn root_of(&self, body: usize) -> &'f str {
        self.crates[self.bodies[body].home].facts.root()
    }

    /// The same, where whoever brings the facts knows that they lack this too. What is there for tests, measurements or
    /// examples alone changes no answer.
    pub fn lacking(mut self, lacks: impl IntoIterator<Item = Unseen>) -> Self {
        let lacks = lacks
            .into_iter()
            .map(|one| match self.stands_apart(&one.file) {
                true => Unseen {
                    why: Why::Test,
                    ..one
                },
                false => one,
            });
        self.lacks = lacks.collect();
        self.unread = OnceCell::new();
        self
    }

    /// Whether `file` is there for tests, measurements or examples alone, by the innermost package that holds it.
    fn stands_apart(&self, file: &str) -> bool {
        let below = self.facts.iter().filter_map(|one| {
            let below = Path::new(file).strip_prefix(one.package()).ok()?;
            Some((one.package().len(), below))
        });
        let below = below.max_by_key(|(depth, _)| *depth);
        // Of a package that was not read at all the folder tells it.
        below.map_or_else(
            || {
                let parents = Path::new(file).ancestors();
                parents
                    .filter_map(|parent| Path::new(file).strip_prefix(parent).ok())
                    .any(stands_apart)
            },
            |(_, below)| stands_apart(below),
        )
    }

    /// The functions whose callers were asked for since the last call.
    pub(crate) fn take_climbed(&self) -> BTreeSet<&'f str> {
        self.climbed.take()
    }

    fn named(&self) -> &Named<'f> {
        self.named.get_or_init(|| {
            let mut named = Named::default();
            for (at, home) in self.crates.iter().enumerate() {
                for name in home.facts.index().names() {
                    named.put(home.facts.text(name), at, name);
                }
            }
            named
        })
    }

    /// What `list` of each crate has for `path`, the bodies by their numbers among all.
    fn spots(&self, path: &str, list: impl Fn(&Index) -> &Lists<Spot>) -> Vec<Spot> {
        self.named()
            .of(path)
            .flat_map(|(at, name)| {
                let home = &self.crates[at];
                let spots = list(home.facts.index()).of(name);
                spots.iter().map(|spot| Spot {
                    body: home.first + spot.body,
                    ..*spot
                })
            })
            .collect()
    }

    /// Where a call runs a function that it does not name, or hands on what may run one: what `list` of each crate has.
    pub(crate) fn running(
        &self,
        list: impl Fn(&Index) -> &[Spot],
    ) -> impl Iterator<Item = Spot> {
        self.crates.iter().flat_map(move |home| {
            let spots = list(home.facts.index()).iter();
            spots.map(|spot| Spot {
                body: home.first + spot.body,
                ..*spot
            })
        })
    }

    fn numbers(&self, path: &str, list: impl Fn(&Index) -> &Lists<usize>) -> Vec<usize> {
        self.named()
            .of(path)
            .flat_map(|(at, name)| {
                let home = &self.crates[at];
                let bodies = list(home.facts.index()).of(name);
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

    /// Whether the crate of this path was read.
    pub(crate) fn is_read(&self, path: &str) -> bool {
        let krate = path.split("::").next().unwrap_or(path);
        self.crates.iter().any(|home| home.facts.name() == krate)
    }

    /// The code that no facts tell of.
    pub fn unread(&self) -> &BTreeSet<Unseen> {
        self.unread.get_or_init(|| {
            let mut unread = Unseen::of(self.facts);
            unread.extend(self.lacks.iter().cloned());
            unread
        })
    }

    /// Whether tests were read.
    pub(crate) fn tests(&self) -> bool {
        self.crates.iter().any(|home| home.facts.tests())
    }

    /// The names of the crates, a library and its program each by itself.
    pub fn crates(&self) -> Vec<&'f str> {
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

    /// What a constant of ours is worth, where it is one fixed value.
    pub(crate) fn worth(&self, path: &str) -> Option<&'f str> {
        let [body] = self.bodies_of(path) else {
            return None;
        };
        let code = &self.bodies[*body];
        let [(block, at)] = code.given_at(0) else {
            return None;
        };
        let write = code.blocks()[*block].writes.get(*at)?;
        match (&write.makes, write.of.as_slice()) {
            (Makes::Same, [Value::Fixed(text)]) if write.to.steps.is_empty() => {
                Some(text)
            }
            _ => None,
        }
    }

    /// What the rules of the language say of a function.
    pub(crate) fn rules(&self, path: &'f str) -> Rules {
        let mut all = self.rules.borrow_mut();
        *all.entry(path).or_insert_with(|| Rules::of(path))
    }

    /// The bodies with this path: a library and its program may share one, and so do functions that a macro writes.
    pub(crate) fn bodies_of(&self, path: &str) -> &[usize] {
        self.by_path.get(path).map_or(&[], Vec::as_slice)
    }

    /// The bodies that a function with this path is written in, its closures and constants among them.
    pub(crate) fn bodies_in(&self, item: &str) -> &[usize] {
        let all = self.by_item.get_or_init(|| {
            let mut all: HashMap<&'f str, Vec<usize>> = HashMap::new();
            for (number, body) in self.bodies.iter().enumerate() {
                all.entry(body.facts.item).or_default().push(number);
            }
            all
        });
        all.get(item).map_or(&[], Vec::as_slice)
    }

    /// Where a function is called, by its own path or as the trait's function that it is.
    pub(crate) fn callers(&self, path: &str) -> Vec<Spot> {
        self.spots(path, |index| &index.callers)
    }

    /// Where this trait's function is called so that only the running program knows which type's runs.
    pub(crate) fn dynamic(&self, of: &str) -> Vec<Spot> {
        self.spots(of, |index| &index.dynamic)
    }

    /// Where a value's end runs this function `Drop::drop`, or one that is not told where that is empty.
    pub(crate) fn ends(&self, path: &str) -> Vec<Spot> {
        self.spots(path, |index| &index.ends)
    }

    /// Where another crate's function is given something of a type, or of one that is not told where that is empty.
    pub(crate) fn taken(&self, of: &str) -> Vec<Spot> {
        self.spots(of, |index| &index.taken)
    }

    /// Where another crate's function is given something of any type.
    pub(crate) fn all_taken(&self) -> Vec<Spot> {
        let all = self.texts(|index| index.taken.names()).into_iter();
        all.flat_map(|of| self.spots(of, |index| &index.taken))
            .collect()
    }

    /// The functions that a type has by a trait of code which was not read, and which that code may run: all but the end of
    /// its values and what the language wrote by `derive`. The language knows no trait but its own, so where `call` is of it,
    /// no other's function runs.
    pub(crate) fn run_by_others(
        &self,
        of: &str,
        call: &Call<&str>,
    ) -> impl Iterator<Item = usize> {
        let all = self.elsewhere.get_or_init(|| {
            let mut all: HashMap<&'f str, Vec<usize>> = HashMap::new();
            for (number, body) in self.bodies.iter().enumerate() {
                let facts = &body.facts;
                if let (Some(of), Some(by)) = (facts.of_type, facts.implements)
                    && !facts.written_by.is_some_and(|by| DERIVED.contains(&by))
                    && !body.is_closure()
                    && !self.is_read(by)
                    && !names::fits("Drop::drop", by)
                {
                    all.entry(of).or_default().push(number);
                }
            }
            all
        });
        let knows_all = !names::is_language(call.real);
        let all = all.get(of).map_or(&[][..], Vec::as_slice).iter().copied();
        all.filter(move |one| {
            let by = self.bodies[*one].facts.implements;
            knows_all || by.is_some_and(names::is_language)
        })
    }

    /// Whether code that was not read is given the type by whose trait a function is, and may run it.
    pub(crate) fn runs_elsewhere(&self, path: &str) -> bool {
        let mut bodies = self.bodies_of(path).iter();
        bodies.any(|body| {
            let facts = &self.bodies[*body].facts;
            let by = facts.implements.filter(|by| !self.is_read(by));
            by.is_some()
                && facts.of_type.is_some_and(|of| match of {
                    "" => !self.all_taken().is_empty(),
                    of => !self.taken(of).is_empty() || !self.taken("").is_empty(),
                })
        })
    }

    /// Whether what a function gives back is a future, whose steps stand in a body of their own.
    pub(crate) fn is_async(&self, body: usize) -> bool {
        let given = self.bodies[body].held(0);
        given.runs.iter().any(|path| {
            let bodies = self.bodies_of(path).iter();
            bodies
                .into_iter()
                .any(|one| self.bodies[*one].facts.kind == Kind::Async)
        })
    }

    /// Where a body is run, and why there may be more.
    pub(crate) fn runs_of(&self, body: usize) -> (&Runs, Option<&String>) {
        let code = &self.bodies[body];
        if !code.is_closure() {
            self.climbed.borrow_mut().insert(code.facts.path);
        }
        let runs = self.seen_runs_of(body);
        let round = || {
            let round = self.bodies[body].kept().round.get_or_init(|| {
                let name = names::short(self.bodies[body].facts.path);
                let why = || format!("only what {name} itself leads to runs it");
                self.is_in_a_round(body).then(why)
            });
            round.as_ref()
        };
        (runs, runs.unseen.as_ref().or_else(round))
    }

    fn seen_runs_of(&self, body: usize) -> &Runs {
        let runs = &self.bodies[body].kept().runs;
        runs.get_or_init(|| self.all_runs_of(body))
    }

    /// Whether all that leads to a body comes back to it, so that nothing tells who runs the first of them.
    fn is_in_a_round(&self, body: usize) -> bool {
        // For each body above it those that it runs on the way.
        let mut below: HashMap<usize, Vec<usize>> = HashMap::from([(body, Vec::new())]);
        let mut todo = vec![body];
        while let Some(one) = todo.pop() {
            let runs = self.seen_runs_of(one);
            if runs.is_empty() || runs.unseen.is_some() {
                return false;
            }
            for run in runs.all() {
                let runs_it = below.entry(run.body).or_insert_with(|| {
                    todo.push(run.body);
                    Vec::new()
                });
                runs_it.push(one);
            }
        }
        let mut reached = BTreeSet::from([body]);
        let mut todo = vec![body];
        while let Some(one) = todo.pop() {
            todo.extend(below[&one].iter().copied().filter(|to| reached.insert(*to)));
        }
        reached.len() == below.len()
    }

    fn all_runs_of(&self, body: usize) -> Runs {
        let facts = &self.bodies[body].facts;
        if self.bodies[body].is_closure() {
            let sure: BTreeSet<Spot> = self.maker(body).into_iter().collect();
            let unseen = sure
                .is_empty()
                .then_some("where its closure is made is not told");
            return Runs {
                sure,
                unseen: unseen.map(str::to_owned),
                ..Runs::default()
            };
        }
        let mut runs = Runs::default();
        for spot in self.callers(facts.path) {
            match self.call(spot) {
                Some(call) if call.dynamic => runs.perhaps.insert(spot),
                // What a trait writes for its types is not run where one has its own.
                Some(call) if call.real != facts.path => false,
                _ => runs.sure.insert(spot),
            };
        }
        let mut handed = self.handed(facts.path).first().copied();
        if let Some(of) = facts.implements {
            runs.perhaps.extend(self.dynamic(of));
            handed = handed.or_else(|| self.handed(of).first().copied());
        }
        let name = names::short(facts.path);
        // A trait of code that was not read has its callers there, whoever calls it here.
        let others = |of: &str| runs.is_empty() || !self.is_read(of);
        runs.unseen = match handed {
            Some(spot) => Some(format!("{name} is handed on at {}", self.told(spot))),
            None if facts.implements.is_some_and(others) => Some(format!(
                "{name} is a trait's function, which other code runs"
            )),
            None => None,
        };
        runs
    }

    /// Why it is not known whether a call of a trait's function at `spot` runs `body`.
    pub(crate) fn by_trait(&self, spot: Spot, body: usize) -> String {
        let name = names::short(self.bodies[body].facts.path);
        let at = self.told(spot);
        format!("a trait's function is called at {at}, which may be {name}")
    }

    /// Where a function is handed on as a value.
    pub(crate) fn handed(&self, path: &str) -> Vec<Spot> {
        self.spots(path, |index| &index.handed)
    }

    /// Where a closure is made.
    pub(crate) fn closures(&self, path: &str) -> Vec<Spot> {
        self.spots(path, |index| &index.closures)
    }

    /// Where a struct or a variant is made.
    pub(crate) fn makers(&self, path: &str) -> Vec<Spot> {
        self.spots(path, |index| &index.makers)
    }

    /// Where a field is given something by itself.
    pub(crate) fn setters(&self, field: &str) -> Vec<Spot> {
        self.spots(field, |index| &index.setters)
    }

    /// Where a field is read.
    pub(crate) fn readers(&self, field: &str) -> Vec<Spot> {
        self.spots(field, |index| &index.read)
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

    /// Whether the facts tell which fields this struct or variant has.
    pub(crate) fn knows(&self, made: &str) -> bool {
        self.type_of(made).is_some() || self.variant(made).is_some()
    }

    pub(crate) fn type_of(&self, path: &str) -> Option<&Type<&'f str>> {
        self.types.get(path)
    }

    fn variant(&self, path: &str) -> Option<&Variant<&'f str>> {
        let (of, name) = path.rsplit_once("::")?;
        let mut variants = self.type_of(of)?.variants.iter();
        variants.find(|one| one.name == name)
    }

    /// The names of the fields of a struct or of a variant, in the order in which they are given.
    pub(crate) fn fields_of(&self, made: &str) -> &[&'f str] {
        if let Some(of) = self.type_of(made) {
            return &of.fields;
        }
        self.variant(made).map_or(&[], |one| &one.fields)
    }

    /// The call at the end of a spot's block.
    pub(crate) fn call(&self, spot: Spot) -> Option<&Call<&'f str>> {
        match &self.bodies[spot.body].blocks()[spot.block].end {
            End::Call(call) => Some(call),
            End::Switch { .. }
            | End::Drop { .. }
            | End::Go(_)
            | End::Return
            | End::Dead => None,
        }
    }

    /// The write at a spot; none at a block's end.
    pub(crate) fn write(&self, spot: Spot) -> Option<&Write<&'f str>> {
        self.bodies[spot.body].blocks()[spot.block]
            .writes
            .get(spot.at)
    }

    /// What is given something at a spot.
    pub(crate) fn to(&self, spot: Spot) -> Option<&Place<&'f str>> {
        let write = self.write(spot).map(|write| &write.to);
        write.or_else(|| self.call(spot).map(|call| &call.result))
    }

    /// Where the language itself may end the program, and why.
    pub(crate) fn crashes(&self) -> impl Iterator<Item = (Misfit, Spot)> {
        self.crates.iter().flat_map(|home| {
            let all = home.facts.index().crashes.iter();
            all.map(|(by, spot)| {
                let body = home.first + spot.body;
                (*by, Spot { body, ..*spot })
            })
        })
    }

    /// Why the language may end the program at a spot.
    pub(crate) fn crash(&self, spot: Spot) -> Option<&Crash<&'f str>> {
        let inside = self.bodies[spot.body].inside();
        let mut all = inside.crashes.iter().filter(|one| one.block == spot.block);
        all.find(|_| spot.at == inside.blocks[spot.block].writes.len())
    }

    /// The crates that were built without a look at whether a number is too large for its type.
    pub(crate) fn wrapping(&self) -> impl Iterator<Item = &'f str> {
        let homes = self.crates.iter().filter(|home| !home.facts.overflow());
        homes.map(|home| home.facts.name())
    }

    /// The line of a spot; none at the end of a block that calls nothing.
    pub(crate) fn line(&self, spot: Spot) -> Option<u32> {
        if let Some(write) = self.write(spot) {
            return Some(write.line);
        }
        match &self.bodies[spot.body].blocks()[spot.block].end {
            End::Call(call) => Some(call.line),
            End::Drop { line, .. } => Some(*line),
            End::Go(_) => self.crash(spot).map(|crash| crash.line),
            End::Switch { .. } | End::Return | End::Dead => None,
        }
    }

    /// File and line of the branch at the end of a block: where what it is by was made, as far as that is told.
    pub(crate) fn told_branch(&self, body: usize, block: usize) -> String {
        let code = &self.bodies[body];
        let end_of = |block| code.end_of(body, block);
        let last = code.blocks()[block].writes.len().checked_sub(1);
        let here = last.map(|at| Spot {
            at,
            ..end_of(block)
        });
        let before = match code.before(block) {
            [one] => Some(end_of(*one)),
            _ => None,
        };
        let line = |spot: Spot| self.line(spot);
        let spot = here.filter(|one| line(*one).is_some());
        let spot = spot.or(before.filter(|one| line(*one).is_some()));
        self.told(spot.unwrap_or_else(|| end_of(block)))
    }

    /// File and line of a spot.
    pub(crate) fn told(&self, spot: Spot) -> String {
        let body = &self.bodies[spot.body].facts;
        let line = self.line(spot).unwrap_or(body.line);
        At(body.file, line).to_string()
    }

    /// All functions that the code has, calls or hands on.
    pub(crate) fn functions(&self) -> &BTreeSet<&'f str> {
        self.functions.get_or_init(|| {
            let named =
                self.texts(|index| index.callers.names().chain(index.handed.names()));
            let all = self.own().iter().copied().chain(named);
            all.filter(|path| !path.is_empty()).collect()
        })
    }

    /// The functions whose code was read.
    pub(crate) fn own(&self) -> &BTreeSet<&'f str> {
        self.own.get_or_init(|| {
            let own = self.bodies.iter();
            let own = own.filter(|code| code.facts.kind == Kind::Function);
            own.map(|code| code.facts.path).collect()
        })
    }

    /// The last words that the paths of several functions end with whose code was read.
    pub(crate) fn shared(&self) -> &BTreeSet<&'f str> {
        self.shared.get_or_init(|| {
            let mut seen = BTreeSet::new();
            let words = self.own().iter().map(|path| last(path));
            words.filter(|word| !seen.insert(*word)).collect()
        })
    }

    /// The structs and variants that are made somewhere, also by a function that is handed on.
    pub(crate) fn made(&self) -> BTreeSet<&'f str> {
        let mut made = self.texts(|index| index.makers.names());
        let handed = self.texts(|index| index.handed.names()).into_iter();
        made.extend(handed.filter(|path| self.knows(path)));
        made
    }

    /// The enums whose variants are known.
    pub(crate) fn enums(&self) -> BTreeSet<&'f str> {
        let of = self.types.iter().filter(|(_, of)| !of.variants.is_empty());
        of.map(|(path, _)| *path).collect()
    }

    /// The structs whose fields are known.
    pub(crate) fn structs(&self) -> BTreeSet<&'f str> {
        let of = self.types.iter().filter(|(_, of)| !of.fields.is_empty());
        of.map(|(path, _)| *path).collect()
    }

    /// The fields that are read somewhere.
    pub(crate) fn fields(&self) -> BTreeSet<&'f str> {
        self.texts(|index| index.read.names())
    }

    /// The fields that are set somewhere by themselves, or lent to be changed.
    pub(crate) fn fields_set(&self) -> BTreeSet<&'f str> {
        self.texts(|index| index.setters.names().chain(index.lenders.names()))
    }

    /// The constants and statics that the code has or names.
    pub(crate) fn constants(&self) -> BTreeSet<&'f str> {
        let own = self.bodies.iter().map(|code| &code.facts);
        let own = own.filter(|one| one.kind == Kind::Constant && one.path == one.item);
        let mut all = self.texts(|index| index.constants.iter().copied());
        all.retain(|path| {
            let bodies = self.bodies_of(path);
            bodies.iter().all(|one| {
                let facts = &self.bodies[*one].facts;
                facts.path == facts.item
            })
        });
        all.extend(own.map(|one| one.path));
        all
    }
}
