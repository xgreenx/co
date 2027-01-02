//! What has run before a place.

use crate::{
    bound::Left,
    facts::{
        Block,
        Call,
        End,
        Kind,
        Value,
    },
    names::{
        fits,
        is_language,
        is_of_made_late,
        short,
    },
    program::{
        Code,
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
/// The trait's function by which one reads what lies in a static that is made at its first use.
const READ: &str = "ops::deref::Deref::deref";

impl Code<'_> {
    /// Whether it is a constant or a static that may hold something whose value is made at its first use: one that calls
    /// nothing but other functions of the language does not.
    fn may_be_late(&self) -> bool {
        let makes =
            |call: &Call<&str>| !is_language(call.real) || is_of_made_late(call.real);
        self.facts.kind == Kind::Constant && self.calls().any(|(_, call)| makes(call))
    }
}

/// What a call may do besides what its function says.
trait FirstUse {
    /// Whether it may be the first use of something whose value is made then.
    fn is_first_use(&self) -> bool;
}

impl FirstUse for Call<&str> {
    fn is_first_use(&self) -> bool {
        is_of_made_late(self.real) || (self.dynamic && fits(READ, self.to))
    }
}

/// Who runs one of some functions, and who does so each time.
pub(crate) struct Order<'p, 'f> {
    program: &'p Program<'f>,
    /// The functions asked about.
    of: BTreeSet<&'f str>,
    /// The bodies that may run one of them, themselves or through others.
    may: BTreeSet<usize>,
    /// Those that have run one whenever they come back.
    always: BTreeSet<usize>,
    /// The types whose traits have a function that may run one of them, where code that was not read calls those.
    types: BTreeSet<&'f str>,
    /// Whether one of them, or one that may run it, is handed on as a value.
    handed: bool,
    /// Whether the end of a value may run one of them, where its type does not tell all that it holds.
    ends: bool,
    /// Whether what makes a value at its first use, as of a lazy static, may run one of them.
    late: bool,
    known: RefCell<HashMap<usize, Rc<Steps>>>,
    bound: Rc<Left>,
    /// Whether all who may run one of them were found.
    whole: bool,
}

impl<'p, 'f> Order<'p, 'f> {
    pub(crate) fn new(
        program: &'p Program<'f>,
        of: BTreeSet<&'f str>,
        bound: Rc<Left>,
    ) -> Self {
        let mut order = Self {
            program,
            handed: false,
            ends: false,
            late: false,
            types: BTreeSet::new(),
            known: RefCell::new(HashMap::new()),
            may: BTreeSet::new(),
            always: BTreeSet::new(),
            of,
            bound,
            whole: true,
        };
        order.spread();
        order.settle();
        order
    }

    /// Finds who runs one of them each time.
    fn settle(&mut self) {
        let program = self.program;
        let callers = |path| program.callers(path).into_iter().map(|spot| spot.body);
        let mut todo: BTreeSet<usize> =
            self.of.iter().flat_map(|path| callers(path)).collect();
        while let Some(body) = todo.pop_first() {
            self.take_for(body);
            if self.bound.is_over() {
                return;
            }
            if self.always.contains(&body) || !self.each_time(body) {
                continue;
            }
            self.always.insert(body);
            // One that runs another may turn out to run it always once that one does.
            todo.extend(callers(program.bodies[body].facts.path));
        }
    }

    /// Takes the steps for a look at the blocks of a body.
    fn take_for(&self, body: usize) {
        self.bound
            .take(1 + self.program.bodies[body].blocks().len() / 64);
    }

    /// Finds who may run one of them.
    fn spread(&mut self) {
        let program = self.program;
        let mut todo: Vec<&str> = self.of.iter().copied().collect();
        let mut seen: BTreeSet<&str> = todo.iter().copied().collect();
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
            let mut by: BTreeSet<usize> = program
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
            while let Some(body) = by.pop_first() {
                if !self.may.insert(body) {
                    continue;
                }
                let code = &program.bodies[body];
                self.handed |= code.is_closure();
                if !self.late && code.may_be_late() {
                    self.late = true;
                    by.extend(self.first_uses());
                }
                if seen.insert(code.facts.path) {
                    todo.push(code.facts.path);
                }
            }
        }
    }

    /// The bodies that use something which may be made at its first use.
    fn first_uses(&self) -> BTreeSet<usize> {
        let program = self.program;
        let named = program.functions().into_iter();
        let named = named.filter(|path| is_of_made_late(path) || fits(READ, path));
        let spots = named.flat_map(|path| program.callers(path));
        let late = |spot: &Spot| program.call(*spot).is_some_and(FirstUse::is_first_use);
        spots.filter(late).map(|spot| spot.body).collect()
    }

    /// Whether each way through a body runs one of them, as far as that is known yet.
    fn each_time(&self, body: usize) -> bool {
        let code = &self.program.bodies[body];
        let free = code.reached(&[0], &self.runs(body));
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

    /// The blocks of a body behind which one of them has run for sure.
    fn runs(&self, body: usize) -> BTreeSet<usize> {
        let calls = self.program.bodies[body].calls();
        calls
            .filter(|(_, call)| self.does_run(body, call))
            .map(|(block, _)| block)
            .collect()
    }

    fn does_run(&self, body: usize, call: &Call<&str>) -> bool {
        let known = || self.program.body(body, call.real);
        self.is_one(call)
            || (!call.dynamic && known().is_some_and(|one| self.always.contains(&one)))
    }

    /// Whether the call is of one of them.
    fn is_one(&self, call: &Call<&str>) -> bool {
        self.of.contains(call.to) || self.of.contains(call.real)
    }

    /// Whether a function which may be one of these may be one that `may` run one of them, or that is not told: what a
    /// function of ours answers is one of those that lie in its answer.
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

    /// How a call may run one of them without saying so.
    fn may_run(&self, body: usize, call: &Call<&str>) -> Option<String> {
        let program = self.program;
        let name = short(call.real);
        let may = |path: &str| {
            self.of.contains(path)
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
            return Some(format!("{name} runs it in some cases"));
        }
        if self.late && call.is_first_use() {
            return Some(format!(
                "{name} may make a value at its first use, and what makes one runs it"
            ));
        }
        let behind_trait = program.implementing(call.to).into_iter().any(|one| {
            self.may.contains(&one) || self.of.contains(program.bodies[one].facts.path)
        });
        if call.dynamic && behind_trait {
            return Some(format!(
                "{name} is a trait's function, and one type's runs it"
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
                Value::Untold(of) => {
                    of.iter().copied().any(&may) || call.run.contains(&at)
                }
                Value::Fixed(_) => call.run.contains(&at),
            });
        if given {
            return Some(format!("{name} is handed a function that runs it"));
        }
        let given = |of: &&&str| {
            self.types.contains(**of)
                || self.types.contains("")
                || (of.is_empty() && !self.types.is_empty())
        };
        let of = call.types.iter().find(given)?;
        Some(match *of {
            "" => format!("{name} may run a trait's function that runs it"),
            of => format!("{name} may run a function of {} that runs it", short(of)),
        })
    }

    /// What the end of a value's life at the end of this block runs, where one of them may be among it.
    fn ends(&self, block: &Block<&str>) -> Option<String> {
        let End::Drop { runs, .. } = &block.end else {
            return None;
        };
        let may = |path: &&&str| {
            (path.is_empty() && self.ends)
                || self.of.contains(**path)
                || self
                    .program
                    .bodies_of(path)
                    .iter()
                    .any(|one| self.may.contains(one))
        };
        Some(match *runs.iter().find(may)? {
            "" => "a value ends, and what it holds may run it".to_owned(),
            path => format!("a value ends, and {} runs it", short(path)),
        })
    }

    /// What the ways to `spot` say of whether one of them ran before: in its function, and where that leaves it open, in
    /// whatever runs the function, each place once.
    pub(crate) fn before(&self, spot: Spot) -> Ways<'p, 'f> {
        let program = self.program;
        let mut all = Ways::default();
        let mut seen = BTreeSet::from([(spot, None)]);
        // Behind a place stands where the closure was made by which the way went up to it.
        let mut todo = vec![(spot, None)];
        while let Some((spot, late)) = todo.pop() {
            self.take_for(spot.body);
            if !self.whole || self.bound.is_over() {
                all.add(Ways::open(|| Left::WHY.to_owned()));
                break;
            }
            let (here, goes_on) = self.here(spot);
            all.add(here);
            if !goes_on {
                continue;
            }
            let path = program.bodies[spot.body].facts.path;
            let closure = program.bodies[spot.body].is_closure();
            let (runs, unseen) = program.runs_of(spot.body);
            if runs.is_empty() && unseen.is_none() {
                all.add(match late {
                    // It runs later than it is made, and so may one of them.
                    Some(made) => Ways::open(move || {
                        format!(
                            "the closure made at {} may run later",
                            program.told(made)
                        )
                    }),
                    None => Ways::no(move || {
                        format!("nothing that leads to {} runs it", short(path))
                    }),
                });
            }
            if let Some(why) = unseen {
                all.add(Ways::open(move || why.clone()));
            }
            for &run in runs {
                let next = (run, late.or_else(|| closure.then_some(run)));
                if seen.insert(next) {
                    todo.push(next);
                }
            }
            if all.full() {
                break;
            }
        }
        all
    }

    /// What the ways from the start of its function to `spot` say, and whether one of them says nothing.
    fn here(&self, spot: Spot) -> (Ways<'p, 'f>, bool) {
        let code = &self.program.bodies[spot.body];
        let steps = self.steps(spot.body);
        let leading = code.leading_to(spot.block);
        let leads = |block: &usize| leading[*block];
        let mut ways = Ways::default();
        if let Some(block) = steps.sure.iter().copied().find(leads) {
            let at = Spot {
                block,
                at: code.blocks()[block].writes.len(),
                ..spot
            };
            let program = self.program;
            ways.add(Ways::yes(move || {
                format!("it runs at {}", program.told(at))
            }));
        }
        if !code.reached(&[0], &steps.sure)[spot.block] {
            return (ways, false);
        }
        let perhaps: Vec<_> = steps.maybe.iter().filter(|(at, _)| leads(at)).collect();
        if let Some((_, why)) = perhaps.first() {
            let why = (*why).clone();
            ways.add(Ways::open(move || why.clone()));
        }
        let mut stops = steps.sure.clone();
        stops.extend(perhaps.iter().map(|(block, _)| **block));
        (ways, code.reached(&[0], &stops)[spot.block])
    }

    /// The blocks of a body that run one of them.
    fn steps(&self, body: usize) -> Rc<Steps> {
        if let Some(steps) = self.known.borrow().get(&body) {
            return Rc::clone(steps);
        }
        let sure = self.runs(body);
        let calls = self.program.bodies[body].calls();
        let maybe = calls.filter(|(block, _)| !sure.contains(block));
        let maybe = maybe.filter_map(|(block, call)| {
            let how = self.may_run(body, call)?;
            Some((block, format!("{how}, line {}", call.line)))
        });
        let mut maybe: BTreeMap<_, _> = maybe.collect();
        for (at, block) in self.program.bodies[body].blocks().iter().enumerate() {
            if let Some(how) = self.ends(block) {
                maybe.entry(at).or_insert(how);
            }
        }
        let steps = Rc::new(Steps { maybe, sure });
        self.known.borrow_mut().insert(body, Rc::clone(&steps));
        steps
    }
}

/// The blocks of a body behind which one of some functions has run.
struct Steps {
    sure: BTreeSet<usize>,
    /// Where it may have, and how.
    maybe: BTreeMap<usize, String>,
}
