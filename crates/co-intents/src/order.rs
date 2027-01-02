//! What has run before a place.

use crate::{
    facts::{
        Call,
        End,
        Makes,
        Value,
    },
    names::short,
    program::{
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

/// Who runs one of some functions, and who does so each time.
pub(crate) struct Order<'p, 'f> {
    program: &'p Program<'f>,
    /// The functions asked about.
    of: BTreeSet<&'f str>,
    /// The bodies that may run one of them, themselves or through others.
    may: BTreeSet<usize>,
    /// Those that have run one whenever they come back.
    always: BTreeSet<usize>,
    /// Whether one of them, or one that may run it, is handed on as a value.
    handed: bool,
    known: RefCell<HashMap<usize, Rc<Steps>>>,
}

impl<'p, 'f> Order<'p, 'f> {
    pub(crate) fn new(program: &'p Program<'f>, of: BTreeSet<&'f str>) -> Self {
        let mut order = Self {
            program,
            handed: false,
            known: RefCell::new(HashMap::new()),
            may: BTreeSet::new(),
            always: BTreeSet::new(),
            of,
        };
        order.spread();
        // One that runs another may turn out to run it always once that one does, until nothing is new.
        loop {
            let new: Vec<_> = order
                .may
                .iter()
                .copied()
                .filter(|body| !order.always.contains(body) && order.each_time(*body))
                .collect();
            if new.is_empty() {
                break order;
            }
            order.always.extend(new);
        }
    }

    /// Finds who may run one of them.
    fn spread(&mut self) {
        let program = self.program;
        let mut todo: Vec<&str> = self.of.iter().copied().collect();
        let mut seen: BTreeSet<&str> = todo.iter().copied().collect();
        while let Some(path) = todo.pop() {
            let traits: Vec<&str> = program
                .bodies_of(path)
                .iter()
                .copied()
                .filter_map(|one| program.bodies[one].facts.implements)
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
            let by: BTreeSet<usize> = program
                .callers(path)
                .into_iter()
                .chain(handed)
                .chain(through)
                .chain(made)
                .map(|spot| spot.body)
                .collect();
            self.may.extend(&by);
            for body in by {
                let code = &program.bodies[body];
                self.handed |= code.is_closure();
                if seen.insert(code.facts.path) {
                    todo.push(code.facts.path);
                }
            }
        }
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
    pub(crate) fn is_one(&self, call: &Call<&str>) -> bool {
        self.of.contains(call.to) || self.of.contains(call.real)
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
        if call.to.is_empty() {
            return self
                .handed
                .then(|| "a function that was handed on runs there".to_owned());
        }
        if may(call.real) {
            return Some(format!("{name} runs it in some cases"));
        }
        let behind_trait = program.implementing(call.to).into_iter().any(|one| {
            self.may.contains(&one) || self.of.contains(program.bodies[one].facts.path)
        });
        if call.dynamic && behind_trait {
            return Some(format!(
                "{name} is a trait's function, and one type's runs it"
            ));
        }
        let closure = |local: usize| {
            program.bodies[body].writes().any(|(_, _, write)| {
                write.to.local == local
                    && matches!(&write.makes, Makes::Closure(path) if may(path))
            })
        };
        let given = call.args.iter().any(|arg| match arg {
            Value::Function(path) => may(path),
            Value::Place(place) => closure(place.local),
            Value::Fixed(_) | Value::Untold => false,
        });
        given.then(|| format!("{name} is handed a function that runs it"))
    }

    /// What the ways to `spot` say of whether one of them ran before: in its function, and where that leaves it open, in
    /// whatever runs the function, each place once.
    pub(crate) fn before(&self, spot: Spot) -> Ways<'p, 'f> {
        let program = self.program;
        let mut all = Ways::default();
        let mut seen = BTreeSet::from([spot]);
        let mut todo = vec![spot];
        while let Some(spot) = todo.pop() {
            let (here, goes_on) = self.here(spot);
            all.add(here);
            if !goes_on {
                continue;
            }
            let path = program.bodies[spot.body].facts.path;
            let closure = program.bodies[spot.body].is_closure();
            let (runs, unseen) = program.runs_of(spot.body);
            if runs.is_empty() && unseen.is_none() {
                all.add(Ways::no(move || {
                    format!("nothing that leads to {} runs it", short(path))
                }));
            }
            if let Some(why) = unseen {
                all.add(Ways::open(move || why.clone()));
            }
            for &run in runs {
                if let Some(later) = self.later(run).filter(|_| closure) {
                    all.add(later);
                } else if seen.insert(run) {
                    todo.push(run);
                }
            }
            if all.full() {
                break;
            }
        }
        all
    }

    /// A closure runs later than it is made, at `run`: what may run one of them in between is not told.
    fn later(&self, run: Spot) -> Option<Ways<'p, 'f>> {
        let program = self.program;
        let later = self.here(run).1 && self.is_run_in(run.body);
        later.then(|| {
            Ways::open(move || {
                format!("the closure made at {} may run later", program.told(run))
            })
        })
    }

    /// Whether a body runs one of them somewhere, or may.
    fn is_run_in(&self, body: usize) -> bool {
        let steps = self.steps(body);
        !steps.sure.is_empty() || !steps.maybe.is_empty()
    }

    /// What the ways from the start of its function to `spot` say, and whether one of them says nothing.
    fn here(&self, spot: Spot) -> (Ways<'p, 'f>, bool) {
        let code = &self.program.bodies[spot.body];
        let steps = self.steps(spot.body);
        let leads = |block: &usize| code.behind(*block)[spot.block];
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
        let steps = Rc::new(Steps {
            maybe: maybe.collect(),
            sure,
        });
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
