//! What is so on the ways that lead up to a place, through whatever runs its function.
//!
//! What the callers of a function say is the same for each place in it. So it is worked out once for each function and
//! kept: all places of a check together cost one walk through the callers.

use crate::{
    bound::Left,
    names::short,
    program::{
        Program,
        Spot,
    },
    truth::Ways,
};
use std::{
    cell::RefCell,
    collections::HashMap,
    rc::Rc,
};

/// What the ways up to the start of a function say.
#[derive(Clone, Default)]
struct Up<'p, 'f> {
    ways: Ways<'p, 'f>,
    /// A function that nothing leads to and behind whose start nothing was said, where a way comes from one.
    first: Option<&'f str>,
}

/// A step up from a function to one that runs it.
struct Edge {
    body: usize,
    /// Where that one runs it.
    run: Spot,
}

/// The ways up from the functions of a program, for one question.
pub(crate) struct Above<'p, 'f> {
    program: &'p Program<'f>,
    bound: Rc<Left>,
    known: RefCell<HashMap<usize, Up<'p, 'f>>>,
}

impl<'p, 'f> Above<'p, 'f> {
    pub(crate) fn new(program: &'p Program<'f>, bound: Rc<Left>) -> Self {
        Self {
            program,
            bound,
            known: RefCell::new(HashMap::new()),
        }
    }

    /// What all ways to `spot` say. `here` tells what those inside of a spot's own function say, and whether one of them
    /// says nothing, so that whatever runs the function is asked; it has the same answer whenever it is asked about a spot.
    pub(crate) fn ways(
        &self,
        spot: Spot,
        here: &impl Fn(Spot) -> (Ways<'p, 'f>, bool),
    ) -> Ways<'p, 'f> {
        let cut = || Ways::open(|| Left::WHY.to_owned());
        self.take_for(spot.body);
        if self.bound.is_over() {
            return cut();
        }
        let (mut ways, goes_on) = here(spot);
        if !goes_on {
            return ways;
        }
        if !self.known.borrow().contains_key(&spot.body)
            && !self.work_out(spot.body, here)
        {
            ways.add(cut());
            return ways;
        }
        if let Some(up) = self.known.borrow().get(&spot.body) {
            ways.add(up.ways.clone());
            if let Some(path) = up.first {
                ways.add(Ways::no(move || {
                    format!("nothing that leads to {} runs it", short(path))
                }));
            }
        }
        ways
    }

    /// Takes the steps for a look at the blocks of a body.
    fn take_for(&self, body: usize) {
        self.bound
            .take(1 + self.program.bodies[body].blocks().len() / 64);
    }

    /// Finds what the ways up to the start of `body` say, and of each function on them; false where the bound ends it.
    fn work_out(
        &self,
        body: usize,
        here: &impl Fn(Spot) -> (Ways<'p, 'f>, bool),
    ) -> bool {
        let program = self.program;
        let mut known = self.known.borrow_mut();
        let mut new: HashMap<usize, Up<'p, 'f>> = HashMap::from([(body, Up::default())]);
        // For each function those that it runs, of which the ways go on through it.
        let mut below: HashMap<usize, Vec<Edge>> = HashMap::new();
        let mut order = vec![body];
        let mut at = 0;
        while let Some(&body) = order.get(at) {
            at += 1;
            let mut up = Up::default();
            let (runs, unseen) = program.runs_of(body);
            if runs.is_empty() && unseen.is_none() {
                up.first = Some(program.bodies[body].facts.path);
            }
            if let Some(why) = unseen {
                up.ways.add(Ways::open(move || why.clone()));
            }
            for &run in runs {
                self.take_for(run.body);
                if self.bound.is_over() {
                    return false;
                }
                let (ways, goes_on) = here(run);
                up.ways.add(ways);
                if !goes_on {
                    continue;
                }
                let edge = Edge { body, run };
                if let Some(over) = known.get(&run.body) {
                    self.pass(over, &edge, &mut up);
                    continue;
                }
                below.entry(run.body).or_default().push(edge);
                new.entry(run.body).or_insert_with(|| {
                    order.push(run.body);
                    Up::default()
                });
            }
            new.insert(body, up);
        }
        // Each grows a few times at most, so this ends, also where functions run one another in a circle.
        let mut todo = order;
        while let Some(body) = todo.pop() {
            let over = new.get(&body).cloned().unwrap_or_default();
            for edge in below.get(&body).into_iter().flatten() {
                if let Some(up) = new.get_mut(&edge.body)
                    && self.pass(&over, edge, up)
                {
                    todo.push(edge.body);
                }
            }
        }
        known.extend(new);
        true
    }

    /// Adds what the ways to the start of a function say to those of one that it runs, and tells whether that is new.
    fn pass(&self, over: &Up<'p, 'f>, edge: &Edge, up: &mut Up<'p, 'f>) -> bool {
        let program = self.program;
        let new = up.ways.add(over.ways.clone());
        let Some(path) = over.first else {
            return new;
        };
        if program.bodies[edge.body].is_closure() {
            // It runs later than it is made, and so may what is asked about.
            let made = edge.run;
            return up.ways.add(Ways::open(move || {
                format!("the closure made at {} may run later", program.told(made))
            })) || new;
        }
        if up.first.is_some() {
            return new;
        }
        up.first = Some(path);
        true
    }
}
