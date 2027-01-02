//! What is so on the ways that lead up to a place, through whatever runs its function.
//!
//! What the callers of a function say is the same for each place in it. So it is worked out once for each function and
//! kept: all places of a check together cost one walk through the callers.

use crate::{
    bound::Left,
    program::{
        Program,
        Spot,
    },
    truth::Ways,
};
use std::{
    cell::RefCell,
    collections::{
        BTreeSet,
        HashMap,
    },
    rc::Rc,
};

/// Where the ways go on from the start of a function.
#[derive(Default)]
pub(crate) struct Up {
    /// Where it is run.
    pub(crate) places: BTreeSet<Spot>,
    /// Why there may be more that is not seen.
    pub(crate) open: Option<String>,
    /// What is not known, in place of a no, where nothing leads further up: a closure may run later than it is made.
    pub(crate) late: Option<String>,
}

/// A question about the ways up to a place. Each of these has the same answer whenever it is asked about the same.
pub(crate) trait Asks<'p, 'f> {
    /// What the ways inside of a spot's own function say, and whether one of them says nothing and goes on above.
    fn here(&self, spot: Spot) -> (Ways<'p, 'f>, bool);

    /// Where the ways go on from the start of a function.
    fn up(&self, body: usize) -> Rc<Up>;

    /// Why it is a no where nothing leads to a function.
    fn top(&self, body: usize) -> String;
}

/// What the ways up to the start of a function say.
#[derive(Clone, Default)]
struct Said<'p, 'f> {
    ways: Ways<'p, 'f>,
    /// A function that nothing leads to and up to whose start nothing was said, where a way comes from one.
    top: Option<usize>,
}

/// A step up from a function.
struct Edge {
    body: usize,
    up: Rc<Up>,
}

/// The ways up from the functions of a program, for one question.
pub(crate) struct Above<'p, 'f, Q> {
    asks: Q,
    program: &'p Program<'f>,
    bound: Rc<Left>,
    known: RefCell<HashMap<usize, Said<'p, 'f>>>,
}

impl<'p, 'f, Q: Asks<'p, 'f>> Above<'p, 'f, Q> {
    pub(crate) fn new(program: &'p Program<'f>, bound: Rc<Left>, asks: Q) -> Self {
        Self {
            asks,
            program,
            bound,
            known: RefCell::new(HashMap::new()),
        }
    }

    /// What all ways to `spot` say.
    pub(crate) fn ways(&self, spot: Spot) -> Ways<'p, 'f> {
        let cut = || Ways::open(|| Left::WHY.to_owned());
        self.take_for(spot.body);
        if self.bound.is_over() {
            return cut();
        }
        let (mut ways, goes_on) = self.asks.here(spot);
        if !goes_on {
            return ways;
        }
        let known = self.known.borrow().contains_key(&spot.body);
        if !known && !self.work_out(spot.body) {
            ways.add(cut());
            return ways;
        }
        if let Some(said) = self.known.borrow().get(&spot.body) {
            ways.add(said.ways.clone());
            if let Some(top) = said.top {
                let why = self.asks.top(top);
                ways.add(Ways::no(move || why.clone()));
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
    fn work_out(&self, body: usize) -> bool {
        let mut known = self.known.borrow_mut();
        let mut new = HashMap::from([(body, Said::default())]);
        // For each function those from which a way goes on through it.
        let mut below: HashMap<usize, Vec<Edge>> = HashMap::new();
        let mut order = vec![body];
        let mut at = 0;
        while let Some(&body) = order.get(at) {
            at += 1;
            let mut said = Said::default();
            let up = self.asks.up(body);
            if let Some(why) = up.open.clone() {
                said.ways.add(Ways::open(move || why.clone()));
            }
            if up.places.is_empty() && up.open.is_none() {
                said.top = Some(body);
            }
            for &place in &up.places {
                self.take_for(place.body);
                if self.bound.is_over() {
                    return false;
                }
                let (ways, goes_on) = self.asks.here(place);
                said.ways.add(ways);
                if !goes_on {
                    continue;
                }
                let edge = Edge {
                    body,
                    up: Rc::clone(&up),
                };
                if let Some(over) = known.get(&place.body) {
                    said.take(over, &edge);
                    continue;
                }
                below.entry(place.body).or_default().push(edge);
                new.entry(place.body).or_insert_with(|| {
                    order.push(place.body);
                    Said::default()
                });
            }
            new.insert(body, said);
        }
        // Each grows a few times at most, so this ends, also where functions run one another in a circle.
        let mut todo = order;
        while let Some(body) = todo.pop() {
            let over = new.get(&body).cloned().unwrap_or_default();
            for edge in below.get(&body).into_iter().flatten() {
                if let Some(said) = new.get_mut(&edge.body)
                    && said.take(&over, edge)
                {
                    todo.push(edge.body);
                }
            }
        }
        known.extend(new);
        true
    }
}

impl Said<'_, '_> {
    /// Takes in what the ways say up to the start of a function that runs this one, and tells whether that is new.
    fn take(&mut self, over: &Self, edge: &Edge) -> bool {
        let new = self.ways.add(over.ways.clone());
        if over.top.is_none() {
            return new;
        }
        if let Some(why) = edge.up.late.clone() {
            return self.ways.add(Ways::open(move || why.clone())) || new;
        }
        let first = self.top.is_none();
        self.top = self.top.or(over.top);
        new || first
    }
}
