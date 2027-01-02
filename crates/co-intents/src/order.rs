//! What is done before a place and behind it.

mod helped;

use crate::{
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
        Held,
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
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
    mem,
    rc::Rc,
};

/// The functions of the language that run what they are called on.
const RUNS: [&str; 3] = [
    "ops::function::Fn::call",
    "ops::function::FnMut::call_mut",
    "ops::function::FnOnce::call_once",
];
/// The function of the language that a type has for its values' end.
const END: &str = "ops::drop::Drop::drop";

/// Who does a step, and who does so each time.
pub(crate) struct Order<'p, 'f> {
    program: &'p Program<'f>,
    deed: Deed<'f>,
    /// Of each body whether it may do it, itself or through others.
    may: Vec<bool>,
    /// Whether it has done it whenever it comes back.
    always: Vec<bool>,
    /// Where a closure runs that does.
    some_at: BTreeSet<Spot>,
    /// The types whose traits have a function that may do it, where code that was not read calls those.
    types: BTreeSet<&'f str>,
    /// Whether a function that may do it is handed on as a value.
    handed: bool,
    /// Whether the end of a value may do it, where its type does not tell all that it holds.
    ends: bool,
    known: RefCell<HashMap<usize, Rc<Steps>>>,
    /// What the ways through each function come to; none while that is worked out.
    throughs: RefCell<HashMap<usize, Option<Comes>>>,
    /// How many of them are begun.
    begun: Cell<usize>,
    bound: Rc<Left>,
    /// Whether all who may do it were found.
    whole: bool,
}

/// The blocks of a body that do a step.
pub(crate) struct Steps {
    sure: BTreeMap<usize, Sure>,
    /// In the order in which they stand in the block.
    maybe: BTreeMap<usize, Vec<Maybe>>,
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
struct Maybe {
    at: usize,
    why: Rc<str>,
    /// What the ways through it come to.
    comes: Comes,
}

impl<'p, 'f> Order<'p, 'f> {
    pub(crate) fn new(program: &'p Program<'f>, deed: Deed<'f>, bound: Rc<Left>) -> Self {
        let mut order = Self {
            program,
            deed,
            handed: false,
            ends: false,
            types: BTreeSet::new(),
            known: RefCell::new(HashMap::new()),
            may: vec![false; program.bodies.len()],
            always: vec![false; program.bodies.len()],
            throughs: RefCell::new(HashMap::new()),
            begun: Cell::new(0),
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
            if program.bodies[body].facts.kind == Kind::Closure {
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
        let mut seen: BTreeSet<&str> = todo.iter().copied().collect();
        for body in self.deed.bodies().chain(self.deed.bodies_perhaps()) {
            let code = &program.bodies[body];
            self.may[body] = true;
            self.handed |= code.is_closure();
            if seen.insert(code.facts.path) {
                todo.push(code.facts.path);
            }
        }
        // Many functions are of one trait, whose callers are the same for each of them.
        let mut traits_seen = BTreeSet::new();
        // A call that is given a type which is not told may run a function of each type.
        let mut any_taken = false;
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
                .filter(|of| traits_seen.insert(*of))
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
            self.ends |= ends;
            let untold = ends.then(|| program.ends("")).into_iter().flatten();
            let types: BTreeSet<&str> = program
                .bodies_of(path)
                .iter()
                .map(|one| &program.bodies[*one].facts)
                .filter(|one| one.implements.is_some_and(|of| !program.is_read(of)))
                .filter_map(|one| one.of_type)
                .filter(|of| self.types.insert(*of))
                .collect();
            let untyped = match types.is_empty() || any_taken {
                true => Vec::new(),
                false => program.taken(""),
            };
            any_taken |= !types.is_empty();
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
            for body in by {
                if mem::replace(&mut self.may[body], true) {
                    continue;
                }
                let code = &program.bodies[body];
                self.handed |= code.is_closure();
                if seen.insert(code.facts.path) {
                    todo.push(code.facts.path);
                }
            }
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
            done(spot.block, spot.at);
        }
        for (block, call) in code.calls() {
            let known = || self.program.body(body, call.real);
            if !call.dynamic && known().is_some_and(|one| self.always[one]) {
                done(block, code.blocks()[block].writes.len());
            }
        }
        sure
    }

    /// Whether the call is the step itself.
    fn is_one(&self, call: &Call<&str>) -> bool {
        self.deed.is_called(call)
    }

    /// Whether a function which may be one of these may be one that `may` do it, or that is not told: what a function of
    /// ours answers is one of those that lie in its answer.
    fn leads_on(&self, held: Rc<Held<'f>>, may: &impl Fn(&str) -> bool) -> bool {
        let program = self.program;
        let mut seen = BTreeSet::new();
        let mut todo = vec![held];
        while let Some(held) = todo.pop() {
            let runs = |path: &&str| may(path) || self.asks(path);
            if held.untold || held.runs.iter().any(runs) {
                return true;
            }
            for path in &held.answered {
                let bodies = program.bodies_of(path);
                if bodies.is_empty() {
                    return true;
                }
                let new = bodies.iter().filter(|one| seen.insert(**one));
                todo.extend(new.map(|one| program.bodies[*one].held(0)));
            }
        }
        false
    }

    /// Whether a function or a closure runs one that it was handed or took from around it.
    fn asks(&self, path: &str) -> bool {
        let bodies = self.program.bodies_of(path).iter();
        bodies.copied().any(|one| {
            let mut calls = self.program.bodies[one].calls();
            calls.any(|(_, call)| self.is_untold(call))
        })
    }

    /// Whether a call runs a function that it does not name.
    fn is_untold(&self, call: &Call<&str>) -> bool {
        call.to.is_empty()
            || (RUNS.iter().any(|one| fits(one, call.to))
                && self.program.bodies_of(call.real).is_empty())
    }

    /// Whether the code that a call runs was read.
    fn reads(&self, call: &Call<&str>) -> bool {
        !call.dynamic && !self.program.bodies_of(call.real).is_empty()
    }

    /// How a call may do it without saying so.
    fn may_run(&self, body: usize, call: &Call<&str>) -> Option<String> {
        let program = self.program;
        let name = || short(call.real);
        let may = |path: &str| {
            self.deed.runs(path)
                || program.bodies_of(path).iter().any(|one| self.may[*one])
        };
        if self.is_untold(call) {
            return self
                .handed
                .then(|| "a function that was handed on runs there".to_owned());
        }
        if may(call.real) {
            return Some(format!("{} does it in some cases", name()));
        }
        let behind_trait = || {
            program.implementing(call.to).into_iter().any(|one| {
                self.may[one] || self.deed.runs(program.bodies[one].facts.path)
            })
        };
        if call.dynamic && behind_trait() {
            return Some(format!(
                "{} is a trait's function, and one type's does it",
                name()
            ));
        }
        let code = &program.bodies[body];
        let given = self.handed
            && call.args.iter().enumerate().any(|(at, arg)| match arg {
                Value::Function(path) => may(path),
                Value::Place(place) => {
                    let held = code.held(place.local);
                    held.runs.iter().copied().any(&may)
                        || (call.run.contains(&at) && self.leads_on(held, &may))
                }
                Value::Fixed(_) | Value::Named(_) | Value::Untold => {
                    call.run.contains(&at)
                }
            });
        if given {
            return Some(format!("{} is handed a function that does it", name()));
        }
        let given = |of: &&&str| {
            self.types.contains(**of)
                || self.types.contains("")
                || (of.is_empty() && !self.types.is_empty())
        };
        // The code of one that was read tells what it runs.
        if self.reads(call) {
            return None;
        }
        let of = call.types.iter().find(given)?;
        Some(match *of {
            "" => format!("{} may run a trait's function that does it", name()),
            of => format!(
                "{} may run a function of {} that does it",
                name(),
                short(of)
            ),
        })
    }

    /// What the end of a value's life at the end of this block runs, where that may do it.
    fn ends(&self, block: &Block<&str>) -> Option<String> {
        let End::Drop { runs, .. } = &block.end else {
            return None;
        };
        let may = |path: &&&str| {
            (path.is_empty() && self.ends)
                || self.deed.runs(path)
                || self
                    .program
                    .bodies_of(path)
                    .iter()
                    .any(|one| self.may[*one])
        };
        Some(match *runs.iter().find(may)? {
            "" => "a value ends, and what it holds may do it".to_owned(),
            path => format!("a value ends, and {} does it", short(path)),
        })
    }

    /// The blocks of a body that do it, or may.
    pub(crate) fn blocks(&self, body: usize) -> Vec<usize> {
        let steps = self.steps(body);
        steps
            .sure
            .keys()
            .chain(steps.maybe.keys())
            .copied()
            .collect()
    }

    fn steps(&self, body: usize) -> Rc<Steps> {
        if let Some(steps) = self.known.borrow().get(&body) {
            return Rc::clone(steps);
        }
        let program = self.program;
        let code = &program.bodies[body];
        let sure = self.sure(body);
        let mut maybe: BTreeMap<usize, Vec<Maybe>> = BTreeMap::new();
        for spot in self.deed.perhaps_within(body) {
            let why = format!(
                "it is lent there and may be changed, {}",
                program.told(spot)
            );
            maybe.entry(spot.block).or_default().push(Maybe {
                at: spot.at,
                why: why.into(),
                comes: Comes::open(),
            });
        }
        for (block, one) in code.blocks().iter().enumerate() {
            let end = code.end_of(body, block);
            if sure.get(&block).is_some_and(|sure| sure.last == end.at) {
                continue;
            }
            let how = match &one.end {
                End::Call(call) => self.may_run(body, call).map(|how| {
                    let comes = match self.looks_into(body, call) {
                        Some(one) => self.through(one),
                        None => Comes {
                            done: self.some_at.contains(&end).then_some(end),
                            ..Comes::open()
                        },
                    };
                    (how, comes)
                }),
                _ => self.ends(one).map(|how| (how, Comes::open())),
            };
            if let Some((how, comes)) = how {
                let why = format!("{how}, {}", program.told(end));
                maybe.entry(block).or_default().push(Maybe {
                    at: end.at,
                    why: why.into(),
                    comes,
                });
            }
        }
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
        let mut maybe = steps.maybe.get(&spot.block).into_iter().flatten();
        let maybe = maybe.find(|maybe| maybe.at == spot.at)?;
        Some(Rc::clone(&maybe.why))
    }

    /// The function of ours whose code tells all that a call may do.
    fn looks_into(&self, body: usize, call: &Call<&str>) -> Option<usize> {
        let called = self.program.body(body, call.real)?;
        // What a future does, it does once it is waited for.
        (!call.dynamic && !self.program.is_async(called)).then_some(called)
    }

    /// What the ways through a function come to.
    fn through(&self, body: usize) -> Comes {
        if let Some(known) = self.throughs.borrow().get(&body) {
            return known.clone().unwrap_or_else(Comes::open);
        }
        self.take_for(body);
        // One that is begun waits inside of each that it runs.
        if self.begun.get() >= INSIDE
            || self.bound.is_over()
            || self.untold(body).is_some()
        {
            return Comes::open();
        }
        self.throughs.borrow_mut().insert(body, None);
        self.begun.set(self.begun.get() + 1);
        let code = &self.program.bodies[body];
        let steps = self.steps(body);
        let mut comes = Comes::default();
        let mut seen = vec![false; code.blocks().len()];
        let mut todo = vec![0];
        'blocks: while let Some(block) = todo.pop() {
            if mem::replace(&mut seen[block], true) {
                continue;
            }
            if let Some(sure) = steps.sure.get(&block) {
                comes.done.get_or_insert(Spot {
                    body,
                    block,
                    at: sure.first,
                });
                continue;
            }
            for maybe in steps.maybe.get(&block).into_iter().flatten() {
                comes.done = comes.done.or(maybe.comes.done);
                if maybe.comes.open.is_some() {
                    comes.open.get_or_insert_with(|| Rc::clone(&maybe.why));
                }
                if !maybe.comes.free {
                    continue 'blocks;
                }
            }
            comes.free |= matches!(code.blocks()[block].end, End::Return);
            todo.extend(code.next(block));
        }
        self.begun.set(self.begun.get() - 1);
        self.throughs.borrow_mut().insert(body, Some(comes.clone()));
        comes
    }

    /// Why nothing is told of the order of the steps in a body.
    fn untold(&self, body: usize) -> Option<String> {
        if !self.whole {
            return Some(Left::WHY.to_owned());
        }
        let facts = &self.program.bodies[body].facts;
        let at = || format!("{}:{}", facts.file, facts.line);
        match facts.kind {
            Kind::Async => Some(format!(
                "{} is async, and the order of its steps is not followed",
                at()
            )),
            Kind::Constant => Some(format!(
                "{} is a constant, which is worked out before the program runs",
                at()
            )),
            Kind::Function | Kind::Closure => None,
        }
    }
}

/// How far a way through a body has come, before a place.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Came {
    /// It has done none of the steps; each bit stands for a call of the body whose answer's case it has not asked for.
    Free(u64),
    Open(Rc<str>),
    Done(Spot),
}

/// All that the ways to a place have come to. Of those that say the same the first stays.
#[derive(Clone, Default)]
struct CameTo {
    free: BTreeSet<u64>,
    open: Option<Rc<str>>,
    done: Option<Spot>,
}

/// How many ways to a block that differ in what they have not asked for are told apart.
const MOST: usize = 64;

impl CameTo {
    /// `came` as it is told here: where too many differ already, a new one is not known.
    fn fitted(&self, came: Came) -> Came {
        match came {
            Came::Free(asked)
                if self.free.len() >= MOST && !self.free.contains(&asked) =>
            {
                Came::Open("too many answers on the way to it are not looked at".into())
            }
            came => came,
        }
    }

    fn add(&mut self, came: Came) -> bool {
        match came {
            Came::Free(asked) => self.free.insert(asked),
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
        let free = self.free.iter().map(|asked| Came::Free(*asked));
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
        let Came::Free(asked) = came else {
            return came;
        };
        let block = self.until.block;
        let bit = self
            .sites
            .iter()
            .position(|site| *site == Site { block, step });
        match bit.and_then(|bit| 1u64.checked_shl(u32::try_from(bit).ok()?)) {
            Some(bit) => Came::Free(asked | bit),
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

    /// What the ways from the start of its function to `spot` say, and whether one of them says nothing.
    pub(crate) fn here(&self, spot: Spot) -> (Ways<'p, 'f>, bool) {
        let program = self.program;
        let item = program.bodies[spot.body].facts.item;
        if self.within.contains(item) {
            return (
                Ways::yes(move || format!("it runs in {}", short(item))),
                false,
            );
        }
        let untold = self
            .steps
            .iter()
            .find_map(|one| one.order.untold(spot.body));
        if let Some(why) = untold {
            return (Ways::open(move || why.clone()), false);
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
        if came.free.iter().any(|asked| *asked != 0) {
            ways.add(Ways::open(|| {
                "the case of its answer is not asked for on a way to it".to_owned()
            }));
        }
        (ways, came.free.contains(&0))
    }

    /// How a run before this one of what the call at `spot` runs may have done one of the steps.
    pub(crate) fn again(&self, spot: Spot) -> Option<Rc<str>> {
        self.steps.iter().find_map(|one| one.order.does_at(spot))
    }

    /// The step before `spot` that a function does on some of its ways alone.
    pub(crate) fn passed(&self, spot: Spot) -> Option<String> {
        let program = self.program;
        let leading = program.bodies[spot.body].leading_to(spot.block);
        self.steps.iter().find_map(|one| {
            let steps = one.order.steps(spot.body);
            let maybe = steps.maybe.iter();
            let mut maybe =
                maybe.flat_map(|(block, all)| all.iter().map(move |one| (block, one)));
            maybe.find_map(|(block, maybe)| {
                let at = maybe
                    .comes
                    .done
                    .filter(|_| maybe.comes.free && leading[*block])?;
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
        let last = all.and_then(|came| self.past_helper(&going, came));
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
        let end = &self.program.bodies[body].blocks()[block].end;
        if matches!(end, End::Call(call) if order.is_one(call)) {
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
        let mut maybe = steps.maybe.get(&going.until.block).into_iter().flatten();
        maybe.try_fold(came, |came, maybe| {
            let helps = going.helper.is_some() && maybe.at == going.call.at;
            match maybe.at < going.until.at && !helps {
                true => Self::past_one(maybe, gave.is_some(), going, came),
                false => Some(came),
            }
        })
    }

    /// The same through one of them, where `gave` tells whether the case of its answer counts.
    fn past_one(
        maybe: &Maybe,
        gave: bool,
        going: &mut Going<'_>,
        came: Came,
    ) -> Option<Came> {
        let comes = match gave {
            true => &Comes::open(),
            false => &maybe.comes,
        };
        going.more.extend(comes.done.map(Came::Done));
        if !matches!(came, Came::Free(_)) {
            return Some(came);
        }
        let open = Came::Open(Rc::clone(&maybe.why));
        match (comes.free, comes.open.is_some()) {
            (true, true) => {
                going.more.push(open);
                Some(came)
            }
            (true, false) => Some(came),
            (false, true) => Some(open),
            // Each of its ways does it, or none comes back.
            (false, false) => None,
        }
    }

    /// The same through a function of ours that does a step whose case is asked for.
    fn past_helper(&self, going: &Going<'_>, came: Came) -> Option<Came> {
        let Some(helper) = going.helper else {
            return Some(came);
        };
        let helped = self.helped(helper);
        match (helped.done, helped.free || helped.open) {
            (Some(at), false) => Some(Came::Done(at)),
            (Some(_), true) if !helped.when.is_empty() => Some(going.asks(came, None)),
            (None, false) => None,
            (None, true) if !helped.open => Some(came),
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
        let why =
            steps.find_map(|one| Some(Rc::clone(&one.maybe.get(&block)?.last()?.why)));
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
        let first = Came::Free(0);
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

/// What the ways from a place to the end of its function come to.
#[derive(Clone, Default, PartialEq, Eq)]
struct Comes {
    done: Option<Spot>,
    open: Option<Rc<str>>,
    /// Whether one of them does none of the steps.
    free: bool,
}

impl Comes {
    /// Nothing is known of them.
    fn open() -> Self {
        Self {
            open: Some("".into()),
            ..Self::default()
        }
    }

    fn add(&mut self, other: &Self) -> bool {
        let before = (self.done.is_some(), self.open.is_some(), self.free);
        self.done = self.done.or(other.done);
        if self.open.is_none() {
            self.open.clone_from(&other.open);
        }
        self.free |= other.free;
        before != (self.done.is_some(), self.open.is_some(), self.free)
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

    /// What the ways behind `spot` say, and whether one of them says nothing.
    pub(crate) fn behind(&self, spot: Spot) -> (Ways<'p, 'f>, bool) {
        self.from(spot, spot.at + 1)
    }

    /// The same of a function from its start on.
    pub(crate) fn through(&self, body: usize) -> (Ways<'p, 'f>, bool) {
        let start = Spot {
            body,
            block: 0,
            at: 0,
        };
        self.from(start, 0)
    }

    /// How a run behind this one of what the call at `spot` runs may do one of the steps.
    pub(crate) fn again(&self, spot: Spot) -> Option<Rc<str>> {
        self.steps.iter().find_map(|one| one.does_at(spot))
    }

    fn from(&self, spot: Spot, at: usize) -> (Ways<'p, 'f>, bool) {
        let program = self.program;
        let untold = self.steps.iter().find_map(|one| one.untold(spot.body));
        if let Some(why) = untold {
            return (Ways::open(move || why.clone()), false);
        }
        let entered = self.entered(spot.body);
        let comes = self.pass(spot.body, spot.block, at, &entered);
        let mut ways = Ways::default();
        if let Some(at) = comes.done {
            ways.add(Ways::yes(move || {
                format!("it is done at {}", program.told(at))
            }));
        }
        if let Some(why) = comes.open {
            ways.add(Ways::open(move || why.to_string()));
        }
        (ways, comes.free)
    }

    /// What the ways come to that go on in `block` from its place `from`.
    fn pass(&self, body: usize, block: usize, from: usize, entered: &[Comes]) -> Comes {
        self.pass_by(body, block, from, entered, true)
    }

    /// The same, where `opens` says whether what may do a step makes it open: that rests on what all other ways do.
    fn pass_by(
        &self,
        body: usize,
        block: usize,
        from: usize,
        entered: &[Comes],
        opens: bool,
    ) -> Comes {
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
            let maybe = steps.maybe.get(&block).into_iter().flatten().rev();
            for maybe in maybe.filter(|maybe| maybe.at >= from) {
                // Where each way behind it does the step, it says nothing more. One that never ends says nothing either.
                let all_do = behind.done.is_some() && !behind.free;
                if opens && !all_do && maybe.comes.open.is_some() {
                    behind.open.get_or_insert_with(|| Rc::clone(&maybe.why));
                }
                behind.free &= maybe.comes.free;
                behind.done = behind.done.or(maybe.comes.done);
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
            let comes = self.pass_by(body, block, 0, all, opens);
            if !all[block].add(&comes) {
                continue;
            }
            let before = code.before(block).iter().copied();
            todo.extend(before.filter(|one| !mem::replace(&mut waits[*one], true)));
        }
    }
}
