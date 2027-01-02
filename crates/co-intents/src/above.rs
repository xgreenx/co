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
    /// Whether it is run there for each of several things.
    pub(crate) each: bool,
}

/// How the ways up to a place go on above its function: some may be behind such a call and others not.
#[derive(Clone, Default)]
pub(crate) struct GoesOn {
    /// Whether one does that is behind no call of the next kind.
    pub(crate) free: bool,
    /// The call that names no function and may have done what is asked for, where one goes on behind it.
    pub(crate) behind: Option<Rc<str>>,
}

impl GoesOn {
    pub(crate) const FREE: Self = Self {
        free: true,
        behind: None,
    };

    pub(crate) fn is_over(&self) -> bool {
        !self.free && self.behind.is_none()
    }
}

/// What a question says of each place on a way. Each of these has the same answer whenever it is asked about the same.
pub(crate) trait Along<'p, 'f> {
    /// What the ways inside of a spot's own function say, and how those go on above that say nothing.
    fn here(&self, spot: Spot) -> (Ways<'p, 'f>, GoesOn);

    /// Why it is not known what the other runs do, where a spot runs a function for each of several things.
    fn again(&self, spot: Spot) -> Option<Rc<str>>;
}

/// A question about the ways up to a place.
pub(crate) trait Asks<'p, 'f>: Along<'p, 'f> {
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
    /// The same where each such way is behind a call that names no function.
    top_behind: Option<(usize, Rc<str>)>,
}

/// The ways up from the functions of a program, for one question.
pub(crate) struct Above<'p, 'f, Q> {
    pub(crate) asks: Q,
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
        self.ways_from(spot.body, |asks| asks.here(spot))
    }

    /// The same of a place in `body`, where `here` tells what the ways inside of it say.
    pub(crate) fn ways_from(
        &self,
        body: usize,
        here: impl FnOnce(&Q) -> (Ways<'p, 'f>, GoesOn),
    ) -> Ways<'p, 'f> {
        let cut = || Ways::open(|| Left::WHY.to_owned());
        self.take_for(body);
        if self.bound.is_over() {
            return cut();
        }
        let (mut ways, goes_on) = here(&self.asks);
        if goes_on.is_over() {
            return ways;
        }
        let known = self.known.borrow().contains_key(&body);
        if !known && !self.work_out(body) {
            ways.add(cut());
            return ways;
        }
        if let Some(said) = self.known.borrow().get(&body) {
            let said = said.through(&goes_on);
            ways.add(said.ways);
            let top = |body| {
                let why = self.asks.top(body);
                Ways::no(move || why.clone())
            };
            if let Some(body) = said.top {
                ways.add(top(body));
            }
            if let Some((body, call)) = &said.top_behind {
                ways.add(top(*body).unless(call));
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
        let mut below: HashMap<usize, Vec<(usize, GoesOn)>> = HashMap::new();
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
                let again = up.each.then(|| self.asks.again(place)).flatten();
                said.ways
                    .add(again.map(Ways::of_other_runs).unwrap_or_default());
                let (ways, goes_on) = self.asks.here(place);
                said.ways.add(ways);
                if goes_on.is_over() {
                    continue;
                }
                if let Some(over) = known.get(&place.body) {
                    said.take(over.through(&goes_on));
                    continue;
                }
                below.entry(place.body).or_default().push((body, goes_on));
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
            for (below, goes_on) in below.get(&body).into_iter().flatten() {
                if let Some(said) = new.get_mut(below)
                    && said.take(over.through(goes_on))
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
    fn take(&mut self, over: Self) -> bool {
        let said = |one: &Self| (one.top.is_some(), one.top_behind.is_some());
        let before = said(self);
        let new = self.ways.add(over.ways);
        self.top = self.top.or(over.top);
        self.top_behind = self.top_behind.take().or(over.top_behind);
        new || said(self) != before
    }

    /// The same for the ways that go on so from it.
    fn through(&self, goes_on: &GoesOn) -> Self {
        let mut said = Self::default();
        if goes_on.free {
            said.take(self.clone());
        }
        if let Some(call) = &goes_on.behind {
            let top = self.top.map(|top| (top, Rc::clone(call)));
            said.take(Self {
                ways: self.ways.clone().unless(call),
                top: None,
                top_behind: self.top_behind.clone().or(top),
            });
        }
        said
    }
}
