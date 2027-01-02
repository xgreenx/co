//! What is done before a place and behind it.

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
use std::{
    cell::RefCell,
    collections::{
        BTreeMap,
        BTreeSet,
        HashMap,
    },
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
    /// The bodies that may do it, themselves or through others.
    may: BTreeSet<usize>,
    /// Those that have done it whenever they come back.
    always: BTreeSet<usize>,
    /// Those that do it on some way for certain.
    some: BTreeSet<usize>,
    /// Where a closure runs that does.
    some_at: BTreeSet<Spot>,
    /// The types whose traits have a function that may do it, where code that was not read calls those.
    types: BTreeSet<&'f str>,
    /// Whether a function that may do it is handed on as a value.
    handed: bool,
    /// Whether the end of a value may do it, where its type does not tell all that it holds.
    ends: bool,
    known: RefCell<HashMap<usize, Rc<Steps>>>,
    bound: Rc<Left>,
    /// Whether all who may do it were found.
    whole: bool,
}

/// The blocks of a body that do a step.
pub(crate) struct Steps {
    /// From which place in the block on it is done.
    sure: BTreeMap<usize, usize>,
    maybe: BTreeMap<usize, Maybe>,
}

/// A step that may be done.
struct Maybe {
    at: usize,
    why: Rc<str>,
    /// Whether one of its ways does it for certain.
    some: bool,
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
            may: BTreeSet::new(),
            always: BTreeSet::new(),
            some: BTreeSet::new(),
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
            if self.always.contains(&body) || !self.each_time(body) {
                continue;
            }
            self.always.insert(body);
            // One that runs another may turn out to do it always once that one does.
            todo.extend(callers(program.bodies[body].facts.path));
        }
    }

    /// Finds who does it on some way.
    fn find_some(&mut self) {
        let program = self.program;
        let mut todo: Vec<usize> = self.deed.bodies().collect();
        while let Some(body) = todo.pop() {
            self.bound.take(1);
            if self.bound.is_over() {
                return;
            }
            if !self.some.insert(body) {
                continue;
            }
            let code = &program.bodies[body];
            if code.facts.kind == Kind::Closure {
                for spot in &program.ran(body).places {
                    self.some_at.insert(*spot);
                    todo.push(spot.body);
                }
            } else {
                let callers = program.callers(code.facts.path).into_iter();
                let sure = callers.filter(|spot| {
                    program.call(*spot).is_some_and(|call| {
                        !call.dynamic && program.body(spot.body, call.real) == Some(body)
                    })
                });
                todo.extend(sure.map(|spot| spot.body));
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
            self.may.insert(body);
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
            let through = traits.iter().flat_map(|of| program.callers(of));
            let through = through
                .filter(|spot| program.call(*spot).is_some_and(|call| call.dynamic));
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
                if !self.may.insert(body) {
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

    /// The blocks of a body in which it is done for sure, and from where on.
    fn sure(&self, body: usize) -> BTreeMap<usize, usize> {
        let code = &self.program.bodies[body];
        let mut sure = BTreeMap::new();
        for spot in self.deed.within(body) {
            sure.entry(spot.block).or_insert(spot.at);
        }
        for (block, call) in code.calls() {
            let known = || self.program.body(body, call.real);
            if !call.dynamic && known().is_some_and(|one| self.always.contains(&one)) {
                let at = code.blocks()[block].writes.len();
                sure.entry(block).or_insert(at);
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
    fn leads_on(&self, held: Held<'f>, may: &impl Fn(&str) -> bool) -> bool {
        let program = self.program;
        let mut seen = BTreeSet::new();
        let mut todo = vec![held];
        while let Some(held) = todo.pop() {
            let runs = |path: &&str| may(path) || self.asks(path);
            if held.untold || held.runs.iter().any(runs) {
                return true;
            }
            for path in held.answered {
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

    /// How a call may do it without saying so.
    fn may_run(&self, body: usize, call: &Call<&str>) -> Option<String> {
        let program = self.program;
        let name = short(call.real);
        let may = |path: &str| {
            self.deed.runs(path)
                || program
                    .bodies_of(path)
                    .iter()
                    .any(|one| self.may.contains(one))
        };
        if self.is_untold(call) {
            return self
                .handed
                .then(|| "a function that was handed on runs there".to_owned());
        }
        if may(call.real) {
            return Some(format!("{name} does it in some cases"));
        }
        let behind_trait = program.implementing(call.to).into_iter().any(|one| {
            self.may.contains(&one) || self.deed.runs(program.bodies[one].facts.path)
        });
        if call.dynamic && behind_trait {
            return Some(format!(
                "{name} is a trait's function, and one type's does it"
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
            return Some(format!("{name} is handed a function that does it"));
        }
        let given = |of: &&&str| {
            self.types.contains(**of)
                || self.types.contains("")
                || (of.is_empty() && !self.types.is_empty())
        };
        let of = call.types.iter().find(given)?;
        Some(match *of {
            "" => format!("{name} may run a trait's function that does it"),
            of => format!("{name} may run a function of {} that does it", short(of)),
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
                    .any(|one| self.may.contains(one))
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
        let mut maybe = BTreeMap::new();
        for spot in self.deed.perhaps_within(body) {
            if !sure.contains_key(&spot.block) {
                let why = format!(
                    "it is lent there and may be changed, {}",
                    program.told(spot)
                );
                maybe.entry(spot.block).or_insert(Maybe {
                    at: spot.at,
                    why: why.into(),
                    some: false,
                });
            }
        }
        for (block, one) in code.blocks().iter().enumerate() {
            if sure.contains_key(&block) || maybe.contains_key(&block) {
                continue;
            }
            let end = code.end_of(body, block);
            let (how, some) = match &one.end {
                End::Call(call) => {
                    let called = || program.body(body, call.real);
                    let some = self.some_at.contains(&end)
                        || (!call.dynamic
                            && called().is_some_and(|one| self.some.contains(&one)));
                    (self.may_run(body, call), some)
                }
                _ => (self.ends(one), false),
            };
            if let Some(how) = how {
                let why = format!("{how}, {}", program.told(end));
                maybe.insert(
                    block,
                    Maybe {
                        at: end.at,
                        why: why.into(),
                        some,
                    },
                );
            }
        }
        let steps = Rc::new(Steps { maybe, sure });
        self.known.borrow_mut().insert(body, Rc::clone(&steps));
        steps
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
    /// It has done none of the steps; each bit stands for one that it has done and whose case it has not asked for.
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

impl CameTo {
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

/// What a way through a branch makes of how far it has come.
enum Turn {
    Right(Spot),
    Wrong(u64),
    Open(Rc<str>),
}

/// Whether each way to a place has done one of several steps, or came through one of some functions.
pub(crate) struct Behind<'p, 'f> {
    program: &'p Program<'f>,
    steps: Vec<Before<'p, 'f>>,
    within: BTreeSet<&'f str>,
    /// How far the ways have come at the start of each block of a body.
    known: RefCell<HashMap<usize, Rc<Vec<CameTo>>>>,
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
        let mut came = CameTo::default();
        for one in entered[spot.block].all() {
            for one in self.go(spot.body, spot.block, spot.at, one) {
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

    /// How a way that enters a block as `came` goes on through what the block does before `end`.
    fn go(&self, body: usize, block: usize, end: usize, came: Came) -> Vec<Came> {
        if let Came::Done(_) = came {
            return vec![came];
        }
        let code = &self.program.bodies[body];
        let mut came = came;
        let mut done = None;
        for (number, Before { order, gave }) in self.steps.iter().enumerate() {
            let steps = order.steps(body);
            let spot = |at| Spot { body, block, at };
            match (steps.sure.get(&block), gave) {
                (Some(at), None) if *at < end => return vec![Came::Done(spot(*at))],
                (Some(at), Some(_)) if *at < end => {
                    let is_own = matches!(&code.blocks()[block].end, End::Call(call)
                        if order.is_one(call));
                    came = match came {
                        Came::Free(asked) if is_own => Came::Free(asked | (1 << number)),
                        Came::Free(_) => {
                            let at = self.program.told(spot(*at));
                            Came::Open(
                                format!(
                                    "{at} does it inside, and its case is not followed"
                                )
                                .into(),
                            )
                        }
                        came => came,
                    };
                }
                _ => {}
            }
            if let Some(maybe) = steps.maybe.get(&block)
                && maybe.at < end
            {
                if maybe.some && gave.is_none() {
                    done = Some(Came::Done(spot(maybe.at)));
                }
                if let Came::Free(_) = came {
                    came = Came::Open(Rc::clone(&maybe.why));
                }
            }
        }
        [came].into_iter().chain(done).collect()
    }

    fn entered(&self, body: usize) -> Rc<Vec<CameTo>> {
        if let Some(entered) = self.known.borrow().get(&body) {
            return Rc::clone(entered);
        }
        for step in &self.steps {
            step.order.take_for(body);
        }
        let code = &self.program.bodies[body];
        let turns = self.turns(body);
        let mut at = vec![CameTo::default(); code.blocks().len()];
        let first = Came::Free(0);
        at[0].add(first.clone());
        let mut todo = vec![(0, first)];
        while let Some((block, came)) = todo.pop() {
            for came in self.go(body, block, usize::MAX, came) {
                for next in code.next(block) {
                    let mut came = came.clone();
                    for turn in turns.get(&(block, next)).into_iter().flatten() {
                        came = match (turn, came) {
                            (_, came @ Came::Done(_)) => came,
                            (Turn::Right(at), _) => Came::Done(*at),
                            (Turn::Wrong(number), Came::Free(asked)) => {
                                Came::Free(asked & !number)
                            }
                            (Turn::Open(why), Came::Free(asked)) if asked != 0 => {
                                Came::Open(Rc::clone(why))
                            }
                            (_, came) => came,
                        };
                    }
                    if at[next].add(came.clone()) {
                        todo.push((next, came));
                    }
                }
            }
        }
        let entered = Rc::new(at);
        self.known.borrow_mut().insert(body, Rc::clone(&entered));
        entered
    }

    /// What the branches of a body say of the cases that are asked for.
    fn turns(&self, body: usize) -> HashMap<(usize, usize), Vec<Turn>> {
        let program = self.program;
        let mut turns: HashMap<_, Vec<Turn>> = HashMap::new();
        for (number, Before { order, gave }) in self.steps.iter().enumerate() {
            let Some(case) = gave else { continue };
            for spot in order.deed.within(body) {
                let decided =
                    program.bodies[body].decided(program, body, spot.block, case);
                let kept = decided.kept.map(|at| {
                    let at = program.told(at);
                    Rc::from(format!(
                        "the case is kept in a value, {at}, which is not followed"
                    ))
                });
                for (way, edge) in decided.edges {
                    let turn = match (edge, &kept) {
                        (Edge::Right, _) => Turn::Right(spot),
                        (Edge::Wrong, Some(why)) => Turn::Open(Rc::clone(why)),
                        (Edge::Wrong, None) => Turn::Wrong(1 << number),
                        (Edge::Mixed, _) => Turn::Open(
                            format!(
                                "a branch has one way for this case of {} and for others",
                                program.told(spot)
                            )
                            .into(),
                        ),
                    };
                    turns.entry(way).or_default().push(turn);
                }
            }
        }
        turns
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
    pub(crate) fn from_start(&self, body: usize) -> (Ways<'p, 'f>, bool) {
        let start = Spot {
            body,
            block: 0,
            at: 0,
        };
        self.from(start, 0)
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
        let code = &self.program.bodies[body];
        let mut behind = Comes::default();
        for next in code.next(block) {
            behind.add(&entered[next]);
        }
        behind.free |= matches!(code.blocks()[block].end, End::Return);
        for order in &self.steps {
            let steps = order.steps(body);
            // Within one block the last of the same steps counts as well as the first.
            let last = order
                .deed
                .within(body)
                .filter(|spot| spot.block == block)
                .last();
            let sure = steps
                .sure
                .get(&block)
                .map(|at| last.map_or(*at, |last| last.at));
            if let Some(at) = sure
                && at >= from
            {
                return Comes {
                    done: Some(Spot { body, block, at }),
                    ..Comes::default()
                };
            }
            if let Some(maybe) = steps.maybe.get(&block)
                && maybe.at >= from
            {
                if behind.free && behind.open.is_none() {
                    behind.open = Some(Rc::clone(&maybe.why));
                }
                behind.free = false;
                if maybe.some {
                    behind.done = behind.done.or(Some(Spot {
                        body,
                        block,
                        at: maybe.at,
                    }));
                }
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
        let mut waits = vec![true; all.len()];
        let mut todo: Vec<usize> = (0..all.len()).collect();
        while let Some(block) = todo.pop() {
            waits[block] = false;
            let comes = self.pass(body, block, 0, &all);
            if all[block].add(&comes) {
                for before in code.before(block) {
                    if !waits[*before] {
                        waits[*before] = true;
                        todo.push(*before);
                    }
                }
            }
        }
        let all = Rc::new(all);
        self.known.borrow_mut().insert(body, Rc::clone(&all));
        all
    }
}
