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
    /// Whether nothing above can settle it, so that no place is looked at.
    pub(crate) ends: bool,
    /// Whether it is run there for each of several things.
    pub(crate) each: bool,
}

/// What a question asks about the ways up to a place. Each has the same answer whenever it is asked about the same.
pub(crate) struct Asks<Here, On, Again, Top> {
    /// What the ways inside of a spot's own function say, and whether one of them says nothing and goes on above.
    pub(crate) here: Here,
    /// Where the ways go on from the start of a function.
    pub(crate) up: On,
    /// Why it is not known what the other runs do, where a spot runs a function for each of several things.
    pub(crate) again: Again,
    /// Why it is a no where nothing leads to a function.
    pub(crate) top: Top,
}

/// What the ways up to the start of a function say.
#[derive(Clone, Default)]
struct Said<'p, 'f> {
    ways: Ways<'p, 'f>,
    /// A function that nothing leads to and up to whose start nothing was said, where a way comes from one.
    top: Option<usize>,
}

/// The ways up from the functions of a program, for one question.
pub(crate) struct Above<'p, 'f> {
    program: &'p Program<'f>,
    bound: Rc<Left>,
    known: RefCell<HashMap<usize, Said<'p, 'f>>>,
}

impl<'p, 'f> Above<'p, 'f> {
    pub(crate) fn new(program: &'p Program<'f>, bound: Rc<Left>) -> Self {
        Self {
            program,
            bound,
            known: RefCell::new(HashMap::new()),
        }
    }

    /// What all ways to `spot` say.
    pub(crate) fn ways<Here, On, Again, Top>(
        &self,
        spot: Spot,
        asks: &Asks<Here, On, Again, Top>,
    ) -> Ways<'p, 'f>
    where
        Here: Fn(Spot) -> (Ways<'p, 'f>, bool),
        On: Fn(usize) -> Rc<Up>,
        Again: Fn(Spot) -> Option<Rc<str>>,
        Top: Fn(usize) -> String,
    {
        let cut = || Ways::open(|| Left::WHY.to_owned());
        self.take_for(spot.body);
        if self.bound.is_over() {
            return cut();
        }
        let (mut ways, goes_on) = (asks.here)(spot);
        if !goes_on {
            return ways;
        }
        let known = self.known.borrow().contains_key(&spot.body);
        if !known && !self.work_out(spot.body, asks) {
            ways.add(cut());
            return ways;
        }
        if let Some(said) = self.known.borrow().get(&spot.body) {
            ways.add(said.ways.clone());
            if let Some(top) = said.top {
                let why = (asks.top)(top);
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
    fn work_out<Here, On, Again, Top>(
        &self,
        body: usize,
        asks: &Asks<Here, On, Again, Top>,
    ) -> bool
    where
        Here: Fn(Spot) -> (Ways<'p, 'f>, bool),
        On: Fn(usize) -> Rc<Up>,
        Again: Fn(Spot) -> Option<Rc<str>>,
    {
        let mut known = self.known.borrow_mut();
        let mut new = HashMap::from([(body, Said::default())]);
        // For each function those from which a way goes on through it.
        let mut below: HashMap<usize, Vec<usize>> = HashMap::new();
        let mut order = vec![body];
        let mut at = 0;
        while let Some(&body) = order.get(at) {
            at += 1;
            let mut said = Said::default();
            let up = (asks.up)(body);
            if let Some(why) = up.open.clone() {
                said.ways.add(Ways::open(move || why.clone()));
            }
            if up.places.is_empty() && up.open.is_none() && !up.ends {
                said.top = Some(body);
            }
            let places = up.places.iter().filter(|_| !up.ends);
            for &place in places {
                self.take_for(place.body);
                if self.bound.is_over() {
                    return false;
                }
                let again = up.each.then(|| (asks.again)(place)).flatten();
                said.ways
                    .add(again.map(Ways::of_other_runs).unwrap_or_default());
                let (ways, goes_on) = (asks.here)(place);
                said.ways.add(ways);
                if !goes_on {
                    continue;
                }
                if let Some(over) = known.get(&place.body) {
                    said.take(over);
                    continue;
                }
                below.entry(place.body).or_default().push(body);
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
            for below in below.get(&body).into_iter().flatten() {
                if let Some(said) = new.get_mut(below)
                    && said.take(&over)
                {
                    todo.push(*below);
                }
            }
        }
        known.extend(new);
        true
    }
}

impl Ways<'_, '_> {
    /// What lies open where another run of the same function may do a step, as `why` tells.
    fn of_other_runs(why: Rc<str>) -> Self {
        Self::open(move || {
            format!(
                "it runs for each of several things, and another run may do it: {why}"
            )
        })
    }
}

impl Said<'_, '_> {
    /// Takes in what the ways say up to the start of a function that runs this one, and tells whether that is new.
    fn take(&mut self, over: &Self) -> bool {
        let new = self.ways.add(over.ways.clone());
        if over.top.is_none() {
            return new;
        }
        let first = self.top.is_none();
        self.top = self.top.or(over.top);
        new || first
    }
}
