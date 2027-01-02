//! What is done before a place and behind it.

mod helped;
mod through;

use crate::{
    above::{
        Along,
        GoesOn,
    },
    answer::At,
    awaits::HandsOn,
    bound::Left,
    cases::{
        Case,
        Edge,
    },
    deeds::Deed,
    facts::{
        Block,
        Call,
        End,
        Kind,
        Value,
    },
    names::{
        fits,
        short,
    },
    program::{
        Program,
        Spot,
    },
    truth::Ways,
};
use helped::{
    Helped,
    Site,
    Turns,
};
use std::{
    cell::{
        Cell,
        RefCell,
    },
    cmp::Ordering,
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    mem,
    rc::Rc,
};

/// The function of the language that a type has for its values' end.
const END: &str = "ops::drop::Drop::drop";

/// Who does a step, and who does so each time.
pub(crate) struct Order<'p, 'f> {
    program: &'p Program<'f>,
    deed: Deed<'f>,
    /// Who may do it, as far as the code names the functions that run.
    named: Doers<'f>,
    /// The same with whoever runs a function that the code does not name there, once one that does it is handed on.
    all: Doers<'f>,
    /// Whether it has done it whenever it comes back.
    always: Vec<bool>,
    /// Where a closure runs that does.
    some_at: BTreeSet<Spot>,
    /// Whether a function that may do it is handed on as a value.
    handed: bool,
    known: RefCell<HashMap<usize, Rc<Steps>>>,
    /// What the ways through each function come to.
    throughs: RefCell<HashMap<usize, Comes>>,
    bound: Rc<Left>,
    /// Whether all who may do it were found.
    whole: bool,
}

/// Who may do a step.
#[derive(Clone, Default)]
struct Doers<'f> {
    /// Of each body whether it may do it, itself or through others.
    may: Vec<bool>,
    /// The types whose traits have a function that may do it, where code that was not read calls those.
    types: BTreeSet<&'f str>,
    /// Whether the end of a value may do it, where its type does not tell all that it holds.
    ends: bool,
}

/// What the search for those who may do a step has seen.
#[derive(Default)]
struct Past<'f> {
    paths: BTreeSet<&'f str>,
    /// Many functions are of one trait, whose callers are the same for each of them.
    traits: BTreeSet<&'f str>,
    /// A call that is given a type which is not told may run a function of each type.
    any_taken: bool,
}

/// How a call or the end of a value may do a step.
struct How {
    text: String,
    /// Whether it does only where a function runs that the code does not name.
    hangs: bool,
    /// Whether it is handed the function that does.
    given: bool,
}

/// The blocks of a body that do a step.
pub(crate) struct Steps {
    sure: BTreeMap<usize, Sure>,
    /// By their blocks, and in the order in which they stand there. One list holds all, since a block seldom has a second.
    maybe: Box<[Maybe]>,
}

impl Steps {
    /// Those of a block that may be done.
    fn maybe_in(&self, block: usize) -> &[Maybe] {
        let start = self.maybe.partition_point(|one| one.block < block);
        let rest = &self.maybe[start..];
        &rest[..rest.partition_point(|one| one.block == block)]
    }
}

/// Where in a block a step is done for certain.
#[derive(Clone, Copy)]
struct Sure {
    first: usize,
    last: usize,
}

/// How many functions may be looked into inside of one another.
const INSIDE: usize = 200;

/// A step that may be done.
pub(crate) struct Maybe {
    block: usize,
    at: usize,
    why: Rc<str>,
    /// The function of ours whose ways tell what it comes to.
    inside: Option<usize>,
    /// What the ways through it come to, where there is none.
    comes: Comes,
    /// Whether it is handed a function that does it.
    given: bool,
}

impl<'p, 'f> Order<'p, 'f> {
    pub(crate) fn new(program: &'p Program<'f>, deed: Deed<'f>, bound: Rc<Left>) -> Self {
        let mut order = Self {
            program,
            deed,
            handed: false,
            named: Doers::default(),
            all: Doers {
                may: vec![false; program.bodies.len()],
                ..Doers::default()
            },
            known: RefCell::new(HashMap::new()),
            always: vec![false; program.bodies.len()],
            throughs: RefCell::new(HashMap::new()),
            some_at: BTreeSet::new(),
            bound,
            whole: true,
        };
        order.spread();
        order.settle();
        order.find_some();
        order
    }

    /// Finds who does it each time.
    fn settle(&mut self) {
        let program = self.program;
        let callers = |path| program.callers(path).into_iter().map(|spot| spot.body);
        let mut todo: BTreeSet<usize> = self.deed.bodies().collect();
        while let Some(body) = todo.pop_first() {
            self.take_for(body);
            if self.bound.is_over() {
                return;
            }
            if self.always[body] || !self.each_time(body) {
                continue;
            }
            self.always[body] = true;
            // One that runs another may turn out to do it always once that one does.
            todo.extend(callers(program.bodies[body].facts.path));
        }
    }

    /// Finds where closures that do it for certain run.
    fn find_some(&mut self) {
        for body in self.deed.bodies() {
            let program = self.program;
            if program.bodies[body].facts.kind == Kind::Closure
                && !self.sure(body).is_empty()
            {
                self.some_at.extend(&program.ran(body).places);
            }
        }
    }

    /// Takes the steps for a look at the blocks of a body.
    fn take_for(&self, body: usize) {
        self.bound
            .take(1 + self.program.bodies[body].blocks().len() / 64);
    }

    /// Finds who may do it.
    fn spread(&mut self) {
        let program = self.program;
        let of = self.deed.of.iter().copied();
        let mut todo: Vec<&str> = of.filter(|path| self.deed.runs(path)).collect();
        let mut past = Past {
            paths: todo.iter().copied().collect(),
            ..Past::default()
        };
        let bodies = self.deed.bodies().chain(self.deed.bodies_perhaps());
        let bodies: Vec<usize> = bodies.collect();
        todo.extend(self.take_in(bodies, &mut past));
        self.spread_from(todo, &mut past);
        self.named = self.all.clone();
        // Once one is handed on, whoever runs a function without its name may run that one.
        if self.handed && self.whole {
            let new = self.take_in(program.unnamed().iter().copied(), &mut past);
            self.spread_from(new, &mut past);
        }
    }

    /// Notes that these bodies may do it, and answers the paths that are new.
    fn take_in(
        &mut self,
        bodies: impl IntoIterator<Item = usize>,
        past: &mut Past<'f>,
    ) -> Vec<&'f str> {
        let mut new = Vec::new();
        for body in bodies {
            let code = &self.program.bodies[body];
            let followed = code.facts.kind == Kind::Async
                && self.program.waits_for(body).open.is_none();
            self.handed |= code.is_closure() && !followed;
            if !mem::replace(&mut self.all.may[body], true)
                && past.paths.insert(code.facts.path)
            {
                new.push(code.facts.path);
            }
        }
        new
    }

    /// Finds who may run one of these.
    fn spread_from(&mut self, mut todo: Vec<&'f str>, past: &mut Past<'f>) {
        let program = self.program;
        while let Some(path) = todo.pop() {
            self.bound.take(1);
            if self.bound.is_over() {
                self.whole = false;
                return;
            }
            let traits: Vec<&str> = program
                .bodies_of(path)
                .iter()
                .copied()
                .filter_map(|one| program.bodies[one].facts.implements)
                .filter(|of| past.traits.insert(*of))
                .collect();
            let through = traits.iter().flat_map(|of| program.dynamic(of));
            let handed: Vec<Spot> = traits
                .iter()
                .copied()
                .chain([path])
                .flat_map(|path| program.handed(path))
                .collect();
            let made = program
                .bodies_of(path)
                .iter()
                .copied()
                .filter(|one| program.bodies[*one].is_closure())
                .filter_map(|one| program.maker(one));
            self.handed |= !handed.is_empty();
            let ends = traits.iter().any(|of| fits(END, of));
            self.all.ends |= ends;
            let untold = ends.then(|| program.ends("")).into_iter().flatten();
            let types: BTreeSet<&str> = program
                .bodies_of(path)
                .iter()
                .map(|one| &program.bodies[*one].facts)
                .filter(|one| one.implements.is_some_and(|of| !program.is_read(of)))
                .filter_map(|one| one.of_type)
                .filter(|of| self.all.types.insert(*of))
                .collect();
            let untyped = match types.is_empty() || past.any_taken {
                true => Vec::new(),
                false => program.taken(""),
            };
            past.any_taken |= !types.is_empty();
            let taken = types.iter().copied().flat_map(|of| match of {
                "" => program.all_taken(),
                of => program.taken(of),
            });
            let by: BTreeSet<usize> = program
                .callers(path)
                .into_iter()
                .chain(handed)
                .chain(through)
                .chain(made)
                .chain(program.ends(path))
                .chain(untold)
                .chain(taken)
                .chain(untyped)
                .map(|spot| spot.body)
                .collect();
            self.bound.take(by.len() / 64);
            todo.extend(self.take_in(by, past));
        }
    }

    /// Whether each way through a body does it, as far as that is known yet.
    fn each_time(&self, body: usize) -> bool {
        let code = &self.program.bodies[body];
        let free = code.reached(&[0], &self.sure(body).into_keys().collect());
        let mut ends = code
            .blocks()
            .iter()
            .zip(free)
            .filter(|(block, _)| matches!(block.end, End::Return));
        let mut any = false;
        ends.all(|(_, free)| {
            any = true;
            !free
        }) && any
    }

    /// The blocks of a body in which it is done for sure.
    fn sure(&self, body: usize) -> BTreeMap<usize, Sure> {
        let code = &self.program.bodies[body];
        let mut sure: BTreeMap<usize, Sure> = BTreeMap::new();
        let mut done = |block: usize, at: usize| {
            let one = sure.entry(block).or_insert(Sure {
                first: at,
                last: at,
            });
            one.last = at;
        };
        for spot in self.deed.within(body) {
            let block = &code.blocks()[spot.block];
            let late = match &block.end {
                End::Call(call) if spot.at == block.writes.len() => {
                    self.is_late(body, call)
                }
                _ => false,
            };
            if !late {
                done(spot.block, spot.at);
            }
        }
        for (block, call) in code.calls() {
            let runs = self.looks_into(body, block, call);
            if runs.is_some_and(|one| self.always[one]) || self.is_waited(body, block) {
                done(block, code.blocks()[block].writes.len());
            }
        }
        sure
    }

    /// Whether the end of a block runs the function that the step is a call of: an async one runs where it is waited for.
    fn is_one(&self, body: usize, block: usize) -> bool {
        let end = self.program.bodies[body].end_of(body, block);
        let call = self.program.call(end);
        self.is_waited(body, block)
            || (call.is_some_and(|call| self.deed.is_called(call))
                && self.program.wait_for(end).is_none())
    }

    /// Whether the end of a block waits for an async function that the step is a call of.
    fn is_waited(&self, body: usize, block: usize) -> bool {
        let program = self.program;
        let waited = program.waited(body, block);
        let function = waited.and_then(|waited| program.caller_of(waited.body));
        function.is_some_and(|function| {
            let facts = &program.bodies[function].facts;
            self.deed.runs(facts.path)
                || facts.implements.is_some_and(|of| self.deed.runs(of))
        })
    }

    /// Whether the call at a spot does nothing but to make a future that one `.await` runs, or to hand one on.
    fn puts_off(&self, spot: Spot, call: &Call<&str>) -> bool {
        // What it is given to run may run somewhere else too.
        let runs = !call.run.is_empty() || !call.hidden.is_empty();
        call.hands_on() || (!runs && self.program.wait_for(spot).is_some())
    }

    /// Whether the call is the step and only makes a future of one of ours, whose code runs where somebody waits for it.
    fn is_late(&self, body: usize, call: &Call<&str>) -> bool {
        let program = self.program;
        let known = || program.body(body, call.real);
        let by_trait = || program.implementing(call.to).into_iter();
        let mut runs = known()
            .into_iter()
            .chain(call.dynamic.then(by_trait).into_iter().flatten());
        self.deed.is_called(call) && runs.any(|one| program.is_async(one))
    }

    /// Whether the code that a call runs was read.
    fn reads(&self, call: &Call<&str>) -> bool {
        !call.dynamic && !self.program.bodies_of(call.real).is_empty()
    }

    /// How a call may do it without saying so.
    fn may_run(&self, body: usize, block: usize, call: &Call<&'f str>) -> Option<How> {
        if self.puts_off(self.program.bodies[body].end_of(body, block), call) {
            return None;
        }
        let of = |by_name| {
            let (text, given) = self.run_by(by_name, body, call)?;
            let hangs = !by_name;
            Some(How { text, hangs, given })
        };
        of(true).or_else(|| of(false))
    }

    /// The same, and whether it is handed the function that does it: `by_name` asks for functions alone that the code names.
    fn run_by(
        &self,
        by_name: bool,
        body: usize,
        call: &Call<&'f str>,
    ) -> Option<(String, bool)> {
        let program = self.program;
        let who = if by_name { &self.named } else { &self.all };
        let name = || match program.body(body, call.real) {
            Some(one) if program.caller_of(one).is_some() => {
                short(program.bodies[one].facts.item)
            }
            _ => short(call.real),
        };
        let may = |path: &str| {
            self.deed.runs(path)
                || program.bodies_of(path).iter().any(|one| who.may[*one])
        };
        if !by_name && program.is_unnamed(call) {
            let how = || "a function that was handed on runs there".to_owned();
            return self.handed.then(|| (how(), false));
        }
        if self.is_late(body, call) {
            let how = format!(
                "{} is async, and the facts do not tell whether somebody waited for it",
                name()
            );
            return Some((how, false));
        }
        if may(call.real) {
            return Some((format!("{} does it in some cases", name()), false));
        }
        let behind_trait = || {
            program
                .implementing(call.to)
                .into_iter()
                .any(|one| who.may[one] || self.deed.runs(program.bodies[one].facts.path))
        };
        if call.dynamic && behind_trait() {
            let how = format!("{} is a trait's function, and one type's does it", name());
            return Some((how, false));
        }
        let code = &program.bodies[body];
        let runs = |value: &Value<&'f str>, may_run: bool| match value {
            Value::Function(path) | Value::Named(path) if may(path) => true,
            Value::Function(_) => false,
            Value::Place(place) => {
                let held = code.held(place.local);
                held.runs.iter().copied().any(&may)
                    || (may_run
                        && match by_name {
                            true => program.led(held).runs.into_iter().any(&may),
                            false => program.leads_on(held, &may),
                        })
            }
            Value::Untold(of) if of.iter().copied().any(&may) => true,
            Value::Untold(_) | Value::Named(_) | Value::Fixed(_) => may_run && !by_name,
        };
        let mut args = call.args.iter().enumerate();
        let given = self.handed
            && (args.any(|(at, arg)| runs(arg, call.may_run(at)))
                || call.by.as_ref().is_some_and(|by| runs(by, true)));
        if given {
            let how = match by_name {
                true => format!("{} is handed a function that does it", name()),
                false => format!("{} may run a function out of what it is given", name()),
            };
            return Some((how, true));
        }
        let given = |of: &&&str| {
            who.types.contains(**of)
                || who.types.contains("")
                || (of.is_empty() && !who.types.is_empty())
        };
        // The code of one that was read tells what it runs.
        if self.reads(call) {
            return None;
        }
        let of = call.types.iter().find(given)?;
        let how = match *of {
            "" => format!("{} may run a trait's function that does it", name()),
            of => format!(
                "{} may run a function of {} that does it",
                name(),
                short(of)
            ),
        };
        Some((how, false))
    }

    /// What the end of a value's life at the end of this block runs, where that may do it.
    fn ends(&self, block: &Block<&str>) -> Option<How> {
        let End::Drop { runs, .. } = &block.end else {
            return None;
        };
        let ends = |who: &Doers<'f>| {
            let mut runs = runs.iter().copied();
            runs.find(|path| {
                let bodies = self.program.bodies_of(path);
                (path.is_empty() && who.ends)
                    || self.deed.runs(path)
                    || bodies.iter().any(|one| who.may[*one])
            })
        };
        let named = ends(&self.named);
        let text = match named.or_else(|| ends(&self.all))? {
            "" => "a value ends, and what it holds may do it".to_owned(),
            path => format!("a value ends, and {} does it", short(path)),
        };
        Some(How {
            text,
            hangs: named.is_none(),
            given: false,
        })
    }

    /// The blocks of a body that do it, or may.
    pub(crate) fn blocks(&self, body: usize) -> Vec<usize> {
        let steps = self.steps(body);
        let mut maybe: Vec<usize> = steps.maybe.iter().map(|one| one.block).collect();
        maybe.dedup();
        steps.sure.keys().copied().chain(maybe).collect()
    }

    fn steps(&self, body: usize) -> Rc<Steps> {
        if let Some(steps) = self.known.borrow().get(&body) {
            return Rc::clone(steps);
        }
        let program = self.program;
        let code = &program.bodies[body];
        let sure = self.sure(body);
        let mut maybe = Vec::new();
        for spot in self.deed.perhaps_within(body) {
            let why = format!(
                "it is lent there and may be changed, {}",
                program.told(spot)
            );
            maybe.push(Maybe {
                block: spot.block,
                at: spot.at,
                why: why.into(),
                inside: None,
                comes: Comes::open(),
                given: false,
            });
        }
        for (block, one) in code.blocks().iter().enumerate() {
            let end = code.end_of(body, block);
            if sure.get(&block).is_some_and(|sure| sure.last == end.at) {
                continue;
            }
            let called = match &one.end {
                End::Call(call) => Some(call),
                _ => None,
            };
            let how =
                called.map_or_else(|| self.ends(one), |of| self.may_run(body, block, of));
            let Some(How { text, hangs, given }) = how else {
                continue;
            };
            let why: Rc<str> = format!("{text}, {}", program.told(end)).into();
            let inside = called.and_then(|call| self.looks_into(body, block, call));
            let comes = match hangs {
                true => Comes {
                    behind: Some(Rc::clone(&why)),
                    ..Comes::default()
                },
                false => Comes {
                    done: self.some_at.contains(&end).then_some(end),
                    ..Comes::open()
                },
            };
            maybe.push(Maybe {
                block,
                at: end.at,
                why,
                inside,
                comes,
                given: given && !hangs,
            });
        }
        maybe.sort_by_key(|one| one.block);
        let maybe = maybe.into();
        let steps = Rc::new(Steps { maybe, sure });
        self.known.borrow_mut().insert(body, Rc::clone(&steps));
        steps
    }

    /// How the call at `spot` may do it.
    fn does_at(&self, spot: Spot) -> Option<Rc<str>> {
        let steps = self.steps(spot.body);
        let sure = steps.sure.get(&spot.block);
        if sure.is_some_and(|sure| sure.last == spot.at) {
            return Some(format!("it is done at {}", self.program.told(spot)).into());
        }
        let mut maybe = steps.maybe_in(spot.block).iter();
        let maybe = maybe.find(|maybe| maybe.at == spot.at)?;
        Some(Rc::clone(&maybe.why))
    }

    /// Whether the call at the end of a block is handed a function that does it.
    fn is_handed(&self, body: usize, block: usize) -> bool {
        let steps = self.steps(body);
        let mut maybe = steps.maybe_in(block).iter();
        maybe.any(|maybe| maybe.given)
    }

    /// The function of ours whose code tells all that a call may do.
    fn looks_into(&self, body: usize, block: usize, call: &Call<&str>) -> Option<usize> {
        let program = self.program;
        if let Some(waited) = program.waited(body, block) {
            return Some(waited.body);
        }
        let called = program.body(body, call.real).filter(|_| !call.dynamic)?;
        // One that is asked in another way may not have come to its end.
        let asked = program.bodies[called].facts.kind == Kind::Async;
        // What a future does, it does once it is waited for.
        (!asked && !program.is_async(called)).then_some(called)
    }

    /// The call by which a body may do it that names no function: its own, or that of a function that it runs.
    fn unnamed_in(&self, body: usize) -> Option<Rc<str>> {
        let mut seen = BTreeSet::from([body]);
        let mut todo = vec![body];
        while let Some(body) = todo.pop() {
            let code = &self.program.bodies[body];
            for (block, one) in code.blocks().iter().enumerate() {
                let (how, inside) = match &one.end {
                    End::Call(call) => (
                        self.may_run(body, block, call),
                        self.looks_into(body, block, call),
                    ),
                    _ => (self.ends(one), None),
                };
                match (how, inside) {
                    (None, _) => {}
                    (Some(_), Some(one)) => {
                        todo.extend(seen.insert(one).then_some(one));
                    }
                    (Some(how), None) => {
                        let at = self.program.told(code.end_of(body, block));
                        return Some(format!("{}, {at}", how.text).into());
                    }
                }
            }
        }
        None
    }

    /// Why nothing is told of the order of the steps in a body.
    fn untold(&self, body: usize) -> Option<String> {
        if !self.whole {
            return Some(Left::WHY.to_owned());
        }
        let facts = &self.program.bodies[body].facts;
        let at = || At(facts.file, facts.line);
        match facts.kind {
            Kind::Constant => Some(format!(
                "{} is a constant, which is worked out before the program runs",
                at()
            )),
            Kind::Function | Kind::Closure | Kind::Async => None,
        }
    }
}

/// How far a way through a body has come, before a place.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Came {
    /// It has done none of the steps, as far as the code names what runs.
    Free(Free),
    Open(Rc<str>),
    Done(Spot),
}

/// A way that has done none of the steps.
#[derive(Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Free {
    /// Each bit stands for a call of the body whose answer's case it has not asked for.
    asked: u64,
    behind: Unnamed,
}

/// The first call on a way that names no function and may have done a step. Two ways are alike where both have one.
#[derive(Clone, Default)]
struct Unnamed(Option<Rc<str>>);

impl PartialEq for Unnamed {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Unnamed {}

impl PartialOrd for Unnamed {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Unnamed {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.is_some().cmp(&other.0.is_some())
    }
}

impl Came {
    /// The same way behind this call.
    fn behind(self, call: &Rc<str>) -> Self {
        match self {
            Self::Free(mut free) => {
                free.behind.0.get_or_insert_with(|| Rc::clone(call));
                Self::Free(free)
            }
            came => came,
        }
    }
}

/// All that the ways to a place have come to. Of those that say the same the first stays.
#[derive(Clone, Default)]
struct CameTo {
    /// In order, and each once. Nearly every block has one alone.
    free: Vec<Free>,
    open: Option<Rc<str>>,
    done: Option<Spot>,
}

/// How many ways to a block that differ in what they have not asked for are told apart.
const MOST: usize = 64;

impl CameTo {
    /// `came` as it is told here: where too many differ already, a new one is not known.
    fn fitted(&self, came: Came) -> Came {
        match came {
            Came::Free(free)
                if self.free.len() >= MOST && self.free.binary_search(&free).is_err() =>
            {
                Came::Open("too many answers on the way to it are not looked at".into())
            }
            came => came,
        }
    }

    fn add(&mut self, came: Came) -> bool {
        match came {
            Came::Free(free) => {
                let place = self.free.binary_search(&free);
                if let Err(at) = place {
                    self.free.insert(at, free);
                }
                place.is_err()
            }
            Came::Open(why) => {
                let new = self.open.is_none();
                self.open.get_or_insert(why);
                new
            }
            Came::Done(at) => {
                let new = self.done.is_none();
                self.done.get_or_insert(at);
                new
            }
        }
    }

    fn all(&self) -> impl Iterator<Item = Came> {
        let free = self.free.iter().cloned().map(Came::Free);
        free.chain(self.open.clone().map(Came::Open))
            .chain(self.done.map(Came::Done))
    }
}

/// One of the steps that may stand before a place.
pub(crate) struct Before<'p, 'f> {
    pub(crate) order: Rc<Order<'p, 'f>>,
    /// The case of its answer by which the way has to come.
    pub(crate) gave: Option<Case>,
}

/// A look at what one block does to a way.
struct Going<'s> {
    until: Spot,
    /// The call at the block's end.
    call: Spot,
    /// The function of ours that runs there, where it does a step whose case is asked for.
    helper: Option<usize>,
    sites: &'s [Site],
    /// What some of the ways have come to already.
    more: Vec<Came>,
}

impl Going<'_> {
    /// The way once the call at the block's end has answered, where the case of its answer counts.
    fn asks(&self, came: Came, step: Option<usize>) -> Came {
        let Came::Free(mut free) = came else {
            return came;
        };
        let block = self.until.block;
        let bit = self
            .sites
            .iter()
            .position(|site| *site == Site { block, step });
        match bit.and_then(|bit| 1u64.checked_shl(u32::try_from(bit).ok()?)) {
            Some(bit) => {
                free.asked |= bit;
                Came::Free(free)
            }
            None => Came::Open("one function asks for too many cases".into()),
        }
    }
}

/// What a way through a branch makes of how far it has come.
enum Turn {
    Right(Spot),
    Wrong,
    Open(Rc<str>),
}

/// Whether each way to a place has done one of several steps, or came through one of some functions.
pub(crate) struct Behind<'p, 'f> {
    program: &'p Program<'f>,
    steps: Vec<Before<'p, 'f>>,
    within: BTreeSet<&'f str>,
    /// How far the ways have come at the start of each block of a body.
    known: RefCell<HashMap<usize, Rc<Vec<CameTo>>>>,
    /// What the ways through a function of ours say; none while that is worked out.
    helps: RefCell<HashMap<usize, Option<Rc<Helped>>>>,
    /// How many of them are begun.
    begun: Cell<usize>,
    /// The calls of each body whose answer's case counts.
    sites: RefCell<HashMap<usize, Rc<[Site]>>>,
}

impl<'p, 'f> Behind<'p, 'f> {
    pub(crate) fn new(
        program: &'p Program<'f>,
        steps: Vec<Before<'p, 'f>>,
        within: BTreeSet<&'f str>,
    ) -> Self {
        Self {
            program,
            steps,
            within,
            known: RefCell::default(),
            helps: RefCell::default(),
            begun: Cell::new(0),
            sites: RefCell::default(),
        }
    }

    /// Whether it asks for a step, and not for what a place runs in alone.
    pub(crate) fn has_steps(&self) -> bool {
        !self.steps.is_empty()
    }

    /// The step before `spot` that a function does on some of its ways alone.
    pub(crate) fn passed(&self, spot: Spot) -> Option<String> {
        let program = self.program;
        let leading = program.bodies[spot.body].leading_to(spot.block);
        self.steps.iter().find_map(|one| {
            let steps = one.order.steps(spot.body);
            steps.maybe.iter().find_map(|maybe| {
                let comes = leading[maybe.block].then(|| one.order.comes_of(maybe))?;
                let at = comes.done.filter(|_| comes.free)?;
                Some(format!(
                    "{}, which has a way without {}",
                    maybe.why,
                    program.told(at)
                ))
            })
        })
    }

    /// How a way that enters a block as `came` goes on through what the block does before `until`.
    fn go(&self, until: Spot, came: Came, sites: &[Site]) -> Vec<Came> {
        if let Came::Done(_) = came {
            return vec![came];
        }
        let Spot { body, block, at } = until;
        let call = self.program.bodies[body].end_of(body, block);
        let helper = (call.at < at).then(|| self.helper(body, block)).flatten();
        let mut going = Going {
            until,
            call,
            helper,
            sites,
            more: Vec::new(),
        };
        let all = (0..self.steps.len()).try_fold(came, |came, number| {
            let came = self.past_sure(number, &mut going, came)?;
            self.past_maybe(number, &mut going, came)
        });
        let last = all.and_then(|came| self.past_helper(&mut going, came));
        going.more.extend(last);
        going.more
    }

    /// The same through a step that is done there for certain; none where the way ends.
    fn past_sure(&self, step: usize, going: &mut Going<'_>, came: Came) -> Option<Came> {
        let Before { order, gave } = &self.steps[step];
        let Spot { body, block, at } = going.until;
        let steps = order.steps(body);
        let Some(done) = steps.sure.get(&block).filter(|done| done.first < at) else {
            return Some(came);
        };
        let spot = Spot {
            at: done.first,
            ..going.until
        };
        if gave.is_none() {
            going.more.push(Came::Done(spot));
            return None;
        }
        if order.is_one(body, block) {
            return Some(going.asks(came, Some(step)));
        }
        Some(match came {
            Came::Free(_) if going.helper.is_none() => {
                let at = self.program.told(spot);
                let why = format!("{at} does it inside, and its case is not followed");
                Came::Open(why.into())
            }
            came => came,
        })
    }

    /// The same through what may do a step.
    fn past_maybe(&self, step: usize, going: &mut Going<'_>, came: Came) -> Option<Came> {
        let Before { order, gave } = &self.steps[step];
        let steps = order.steps(going.until.body);
        let mut maybe = steps.maybe_in(going.until.block).iter();
        maybe.try_fold(came, |came, maybe| {
            let helps = going.helper.is_some() && maybe.at == going.call.at;
            match maybe.at < going.until.at && !helps {
                true => {
                    let comes = order.comes_of(maybe);
                    Self::past_one((maybe, comes), gave.is_some(), going, came)
                }
                false => Some(came),
            }
        })
    }

    /// The same through one of them, where `gave` tells whether the case of its answer counts.
    fn past_one(
        (maybe, comes): (&Maybe, Comes),
        gave: bool,
        going: &mut Going<'_>,
        came: Came,
    ) -> Option<Came> {
        let hangs_alone = comes.done.is_none() && comes.open.is_none();
        let comes = match gave && !hangs_alone {
            true => Comes::open(),
            false => comes,
        };
        going.more.extend(comes.done.map(Came::Done));
        if !matches!(came, Came::Free(_)) {
            return Some(came);
        }
        let open = comes.open.as_ref();
        let open = open.map(|_| Came::Open(Rc::clone(&maybe.why)));
        let behind = comes.behind.as_ref().map(|call| came.clone().behind(call));
        let free = comes.free.then_some(came);
        // Where there is none, each of its ways does it, or none comes back.
        let mut ways = [open, behind, free].into_iter().flatten();
        let last = ways.next_back();
        going.more.extend(ways);
        last
    }

    /// The same through a function of ours that does a step whose case is asked for.
    fn past_helper(&self, going: &mut Going<'_>, came: Came) -> Option<Came> {
        let Some(helper) = going.helper else {
            return Some(came);
        };
        let helped = self.helped(helper);
        let Spot { body, block, .. } = going.until;
        let mut steps = self.steps.iter();
        let handed = steps.any(|one| one.order.is_handed(body, block));
        let open = helped.open || (handed && helped.behind.is_some());
        let others = helped.free || open || helped.behind.is_some();
        match (helped.done, others) {
            (Some(at), false) => Some(Came::Done(at)),
            (Some(_), true) if !helped.when.is_empty() => Some(going.asks(came, None)),
            (None, false) => None,
            (None, true) if !open => {
                let behind = helped.behind.as_ref();
                let behind = behind.map(|call| came.clone().behind(call));
                match helped.free {
                    true => {
                        going.more.extend(behind);
                        Some(came)
                    }
                    false => behind,
                }
            }
            _ => Some(match came {
                Came::Free(_) => {
                    Came::Open(self.why_inside(going.until.body, going.until.block))
                }
                came => came,
            }),
        }
    }

    /// What a call that runs a function of ours may do.
    fn why_inside(&self, body: usize, block: usize) -> Rc<str> {
        let mut steps = self.steps.iter().map(|one| one.order.steps(body));
        let why = steps.find_map(|one| Some(Rc::clone(&one.maybe_in(block).last()?.why)));
        why.unwrap_or_else(|| {
            let at = self.program.bodies[body].end_of(body, block);
            let at = self.program.told(at);
            format!("{at} does it inside, and no case of its answer tells how it ended")
                .into()
        })
    }

    fn entered(&self, body: usize) -> Rc<Vec<CameTo>> {
        if let Some(entered) = self.known.borrow().get(&body) {
            return Rc::clone(entered);
        }
        for step in &self.steps {
            step.order.take_for(body);
        }
        let code = &self.program.bodies[body];
        let sites = self.sites(body);
        let turns = self.turns(body, &sites);
        let mut at = vec![CameTo::default(); code.blocks().len()];
        let first = Came::Free(Free::default());
        at[0].add(first.clone());
        let mut todo = vec![(0, first)];
        while let Some((block, came)) = todo.pop() {
            let next = code.next(block);
            let end = Spot {
                body,
                block,
                at: usize::MAX,
            };
            let came = self.go(end, came, &sites);
            let ways = came.iter().flat_map(|came| {
                let to = next.iter().map(|next| (*next, (block, *next)));
                to.filter_map(|(next, way)| {
                    Some((next, turns.turned(way, came.clone())?))
                })
            });
            for (next, came) in ways {
                let came = at[next].fitted(came);
                if at[next].add(came.clone()) {
                    todo.push((next, came));
                }
            }
        }
        // They are kept as long as the check runs.
        at.iter_mut().for_each(|one| one.free.shrink_to_fit());
        let entered = Rc::new(at);
        self.known.borrow_mut().insert(body, Rc::clone(&entered));
        entered
    }

    /// What the branches of a body say of the cases that are asked for.
    fn turns(&self, body: usize, sites: &[Site]) -> Turns {
        let mut turns = Turns::default();
        // One with a higher number is never asked about.
        for (number, site) in sites.iter().enumerate().take(64) {
            let bit = 1 << number;
            let here = self.program.bodies[body].end_of(body, site.block);
            match site.step {
                Some(step) => {
                    if let Some(case) = &self.steps[step].gave {
                        let edges = self.edges(here, case, here, false);
                        turns.add(bit, edges);
                    }
                }
                None => {
                    let helper = self.helper(body, site.block);
                    let helped = helper.map(|helper| self.helped(helper));
                    for when in helped.iter().flat_map(|helped| &helped.when) {
                        let done = helped.as_ref().and_then(|helped| helped.done);
                        let done = done.unwrap_or(here);
                        let edges = self.edges(here, &when.case, done, when.others);
                        turns.add(bit, edges);
                    }
                }
            }
        }
        turns
    }

    /// What the branches say of one case of what the call at `here` answers, by which the step at `done` is done:
    /// where `others` holds, it may be done in another case too.
    fn edges(
        &self,
        here: Spot,
        case: &Case,
        done: Spot,
        others: bool,
    ) -> Vec<((usize, usize), Turn)> {
        let program = self.program;
        let Spot { body, block, .. } = here;
        let decided = program.bodies[body].decided(program, body, block, case);
        let kept = decided.kept.map(|at| {
            let at = program.told(at);
            format!("the case is kept in a value, {at}, which is not followed")
        });
        let at = program.told(here);
        let edges = decided.edges.into_iter().map(|(way, edge)| {
            let turn = match (edge, &kept) {
                (Edge::Right, _) => Turn::Right(done),
                (Edge::Wrong, Some(why)) => Turn::Open(why.as_str().into()),
                (Edge::Wrong, None) if others => Turn::Open(
                    format!("what is called at {at} may have done it in another case too")
                        .into(),
                ),
                (Edge::Wrong, None) => Turn::Wrong,
                (Edge::Mixed, _) => Turn::Open(
                    format!(
                        "the branch by the answer at {at} has one way for several cases, or something else may lie there"
                    )
                    .into(),
                ),
            };
            (way, turn)
        });
        edges.collect()
    }
}

impl<'p, 'f> Along<'p, 'f> for Behind<'p, 'f> {
    /// What the ways from the start of its function to `spot` say, and how those go on that say nothing.
    fn here(&self, spot: Spot) -> (Ways<'p, 'f>, GoesOn) {
        let program = self.program;
        let item = program.bodies[spot.body].facts.item;
        if self.within.contains(item) {
            return (
                Ways::yes(move || format!("it runs in {}", short(item))),
                GoesOn::default(),
            );
        }
        let untold = self
            .steps
            .iter()
            .find_map(|one| one.order.untold(spot.body));
        if let Some(why) = untold {
            return (Ways::open(move || why.clone()), GoesOn::default());
        }
        let entered = self.entered(spot.body);
        let sites = self.sites(spot.body);
        let mut came = CameTo::default();
        for one in entered[spot.block].all() {
            for one in self.go(spot, one, &sites) {
                came.add(one);
            }
        }
        let mut ways = Ways::default();
        if let Some(at) = came.done {
            ways.add(Ways::yes(move || {
                format!("it is done at {}", program.told(at))
            }));
        }
        if let Some(why) = came.open {
            ways.add(Ways::open(move || why.to_string()));
        }
        if came.free.iter().any(|free| free.asked != 0) {
            ways.add(Ways::open(|| {
                "the case of its answer is not asked for on a way to it".to_owned()
            }));
        }
        let free = came.free.iter().filter(|free| free.asked == 0);
        let goes_on =
            free.fold(GoesOn::default(), |goes_on, free| match &free.behind.0 {
                Some(call) => GoesOn {
                    behind: Some(Rc::clone(call)),
                    ..goes_on
                },
                None => GoesOn {
                    free: true,
                    ..goes_on
                },
            });
        (ways, goes_on)
    }

    /// How a run before this one of what the call at `spot` runs may have done one of the steps.
    fn again(&self, spot: Spot) -> Option<Rc<str>> {
        self.steps.iter().find_map(|one| one.order.does_at(spot))
    }
}

/// What the ways from a place to the end of its function come to.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Comes {
    done: Option<Spot>,
    open: Option<Rc<str>>,
    /// Whether one of them does none of the steps.
    free: bool,
    /// The call that names no function and may do one, on a way that does none beside it.
    behind: Option<Rc<str>>,
}

impl Comes {
    /// Nothing is known of them.
    fn open() -> Self {
        Self {
            open: Some("".into()),
            ..Self::default()
        }
    }

    /// The same where whoever runs it hands it a function that does a step.
    fn handed_it(mut self) -> Self {
        self.open = self.open.or(self.behind.take());
        self
    }

    /// Takes in what may do the step in one block, for a way that comes there, `behind` a call that names no function where
    /// one stands before it; how that way goes on.
    fn take_in<'m>(
        &mut self,
        maybe: impl Iterator<Item = (&'m Maybe, Self)>,
        behind: Option<Rc<str>>,
    ) -> GoesOn {
        let mut way = GoesOn {
            free: behind.is_none(),
            behind,
        };
        for (maybe, inside) in maybe {
            if !way.free && way.behind.is_none() {
                break;
            }
            self.done = self.done.or(inside.done);
            if inside.open.is_some() {
                self.open.get_or_insert_with(|| Rc::clone(&maybe.why));
            }
            let before = way.behind.filter(|_| inside.free);
            way.behind = before.or(inside.behind);
            way.free &= inside.free;
        }
        way
    }

    fn add(&mut self, other: &Self) -> bool {
        let said = |one: &Self| {
            let behind = one.behind.is_some();
            (one.done.is_some(), one.open.is_some(), one.free, behind)
        };
        let before = said(self);
        self.done = self.done.or(other.done);
        if self.open.is_none() {
            self.open.clone_from(&other.open);
        }
        if self.behind.is_none() {
            self.behind.clone_from(&other.behind);
        }
        self.free |= other.free;
        before != said(self)
    }
}

/// Whether each way from a place onwards does one of several steps.
pub(crate) struct Onward<'p, 'f> {
    program: &'p Program<'f>,
    steps: Vec<Rc<Order<'p, 'f>>>,
    known: RefCell<HashMap<usize, Rc<Vec<Comes>>>>,
}

impl<'p, 'f> Onward<'p, 'f> {
    pub(crate) fn new(program: &'p Program<'f>, steps: Vec<Rc<Order<'p, 'f>>>) -> Self {
        Self {
            program,
            steps,
            known: RefCell::default(),
        }
    }

    /// Whether a way from `spot` comes to an `.await` in its own function before it has done a step for certain, or does it
    /// in one.
    pub(crate) fn waits_behind(&self, spot: Spot) -> bool {
        let code = &self.program.bodies[spot.body];
        if code.waits().is_empty() {
            return false;
        }
        let steps = self.steps.iter().map(|order| order.steps(spot.body));
        let stops =
            steps.flat_map(|steps| steps.sure.keys().copied().collect::<Vec<_>>());
        let reached = code.reached(&code.next(spot.block), &stops.collect());
        code.waits().iter().any(|wait| reached[wait.poll])
    }

    /// What the ways of a function say from its start on, and how those go on that say nothing.
    pub(crate) fn through(&self, body: usize) -> (Ways<'p, 'f>, GoesOn) {
        let start = Spot {
            body,
            block: 0,
            at: 0,
        };
        self.from(start, 0)
    }

    fn from(&self, spot: Spot, at: usize) -> (Ways<'p, 'f>, GoesOn) {
        let program = self.program;
        let untold = self.steps.iter().find_map(|one| one.untold(spot.body));
        if let Some(why) = untold {
            return (Ways::open(move || why.clone()), GoesOn::default());
        }
        let entered = self.entered(spot.body);
        let comes = self.pass(Spot { at, ..spot }, &entered, true);
        let mut ways = Ways::default();
        if let Some(at) = comes.done {
            ways.add(Ways::yes(move || {
                format!("it is done at {}", program.told(at))
            }));
        }
        if let Some(why) = comes.open {
            ways.add(Ways::open(move || why.to_string()));
        }
        let goes_on = GoesOn {
            free: comes.free,
            behind: comes.behind,
        };
        (ways, goes_on)
    }

    /// What the ways come to that go on from `spot` on, where `opens` says whether what may do a step makes it open: that
    /// rests on what all other ways do.
    fn pass(&self, spot: Spot, entered: &[Comes], opens: bool) -> Comes {
        let Spot {
            body,
            block,
            at: from,
        } = spot;
        let code = &self.program.bodies[body];
        let mut behind = Comes::default();
        for next in code.next(block) {
            behind.add(&entered[next]);
        }
        behind.free |= matches!(code.blocks()[block].end, End::Return);
        for order in &self.steps {
            let steps = order.steps(body);
            if let Some(sure) = steps.sure.get(&block)
                && sure.last >= from
            {
                let at = sure.last;
                return Comes {
                    done: Some(Spot { body, block, at }),
                    ..Comes::default()
                };
            }
            let maybe = steps.maybe_in(block).iter().rev();
            for maybe in maybe.filter(|maybe| maybe.at >= from) {
                // Where each way behind it does the step, it says nothing more. One that never ends says nothing either.
                let goes_on = behind.free || behind.behind.is_some();
                let all_do = behind.done.is_some() && !goes_on;
                let comes = order.comes_of(maybe);
                let call = comes.behind.as_ref();
                let is_open = comes.open.is_some() || (call.is_some() && !goes_on);
                if opens && !all_do && is_open {
                    behind.open.get_or_insert_with(|| Rc::clone(&maybe.why));
                }
                let inner = behind.behind.take().filter(|_| comes.free);
                behind.behind = call.filter(|_| goes_on).cloned().or(inner);
                behind.free &= comes.free;
                behind.done = behind.done.or(comes.done);
            }
        }
        behind
    }

    fn entered(&self, body: usize) -> Rc<Vec<Comes>> {
        if let Some(entered) = self.known.borrow().get(&body) {
            return Rc::clone(entered);
        }
        for order in &self.steps {
            order.take_for(body);
        }
        let code = &self.program.bodies[body];
        let mut all = vec![Comes::default(); code.blocks().len()];
        // What the ways do for certain is found first, then what may do it beside that.
        self.settle(body, &mut all, false);
        self.settle(body, &mut all, true);
        let all = Rc::new(all);
        self.known.borrow_mut().insert(body, Rc::clone(&all));
        all
    }

    /// Brings in what each block comes to until nothing is new.
    fn settle(&self, body: usize, all: &mut [Comes], opens: bool) {
        let code = &self.program.bodies[body];
        let mut waits = vec![true; all.len()];
        let mut todo: Vec<usize> = (0..all.len()).collect();
        while let Some(block) = todo.pop() {
            waits[block] = false;
            let start = Spot { body, block, at: 0 };
            let comes = self.pass(start, all, opens);
            if !all[block].add(&comes) {
                continue;
            }
            let before = code.before(block).iter().copied();
            todo.extend(before.filter(|one| !mem::replace(&mut waits[*one], true)));
        }
    }
}

impl<'p, 'f> Along<'p, 'f> for Onward<'p, 'f> {
    /// What the ways behind `spot` say, and how those go on that say nothing.
    fn here(&self, spot: Spot) -> (Ways<'p, 'f>, GoesOn) {
        self.from(spot, spot.at + 1)
    }

    /// How a run behind this one of what the call at `spot` runs may do one of the steps.
    fn again(&self, spot: Spot) -> Option<Rc<str>> {
        self.steps.iter().find_map(|one| one.does_at(spot))
    }
}
