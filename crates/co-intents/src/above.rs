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
    truth::{
        Aside,
        Ways,
    },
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
    /// Where a trait's function is called that may be this one.
    pub(crate) perhaps: BTreeSet<Spot>,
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
    /// What may turn the code aside, where one goes on behind that.
    pub(crate) past: Option<Aside>,
    /// The same where the function then answers with a failure, so that its caller tells what comes of it.
    pub(crate) failing: Option<Aside>,
}

/// The start of a function, for the ways that go up from there.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Start {
    body: usize,
    /// Whether the function may have answered with a failure and not come to the place.
    failing: bool,
}

impl GoesOn {
    pub(crate) fn is_over(&self) -> bool {
        !self.free
            && self.behind.is_none()
            && self.past.is_none()
            && self.failing.is_none()
    }

    /// The same by the start of `body` from which the ways go on.
    fn from(self, body: usize) -> impl Iterator<Item = (Start, Self)> {
        let failing = Self {
            failing: self.failing.clone(),
            ..Self::default()
        };
        let others = Self {
            failing: None,
            ..self
        };
        let all = [(false, others), (true, failing)].into_iter();
        let all = all.filter(|(_, goes_on)| !goes_on.is_over());
        all.map(move |(failing, goes_on)| (Start { body, failing }, goes_on))
    }
}

/// What a question says of each place on a way. Each of these has the same answer whenever it is asked about the same.
pub(crate) trait Along<'p, 'f> {
    /// What the ways inside of a spot's own function say, and how those go on above that say nothing.
    fn here(&self, spot: Spot) -> (Ways<'p, 'f>, GoesOn);

    /// The same of a call whose function may have answered with a failure and not come to the place.
    fn failing(&self, spot: Spot) -> (Ways<'p, 'f>, GoesOn) {
        self.here(spot)
    }

    /// The same of the place that is asked about, and not of a call on a way to it.
    fn itself(&self, spot: Spot) -> (Ways<'p, 'f>, GoesOn) {
        self.here(spot)
    }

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
    /// The same where each such way comes through a call that may run another function.
    top_perhaps: Option<(usize, ByTrait)>,
}

/// A call of a trait's function that may run a body.
#[derive(Clone, Copy)]
struct ByTrait {
    spot: Spot,
    body: usize,
}

/// How the ways go on from a function to the one that runs it.
struct Goes {
    on: GoesOn,
    /// The call, where it may run another function.
    by: Option<ByTrait>,
}

/// The ways up from the functions of a program, for one question.
pub(crate) struct Above<'p, 'f, Q> {
    pub(crate) asks: Q,
    program: &'p Program<'f>,
    bound: Rc<Left>,
    known: RefCell<HashMap<Start, Said<'p, 'f>>>,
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
        self.ways_from(spot.body, |asks| asks.itself(spot))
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
        for (start, goes_on) in goes_on.from(body) {
            let known = self.known.borrow().contains_key(&start);
            if !known && !self.work_out(start) {
                ways.add(cut());
                return ways;
            }
            if let Some(said) = self.known.borrow().get(&start) {
                ways.add(self.at_the_top(said.through(&goes_on)));
            }
        }
        ways
    }

    /// What the ways say in the end, also those that come from a function which nothing leads to.
    fn at_the_top(&self, said: Said<'p, 'f>) -> Ways<'p, 'f> {
        let mut ways = said.ways;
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
        if let Some((body, by)) = said.top_perhaps {
            ways.add(top(body).perhaps(by.why(self.program)));
        }
        ways
    }

    /// Takes the steps for a look at the blocks of a body.
    fn take_for(&self, body: usize) {
        self.bound
            .take(1 + self.program.bodies[body].blocks().len() / 64);
    }

    /// What is said where this start is run, and from where the ways go on that say nothing there; none where the bound ends it.
    fn leading_to(&self, start: Start) -> Option<(Said<'p, 'f>, Vec<(Start, Goes)>)> {
        let Start { body, failing } = start;
        let mut said = Said::default();
        let mut onward = Vec::new();
        let up = self.asks.up(body);
        if let Some(why) = up.open.clone() {
            said.ways.add(Ways::open(move || why.clone()));
        }
        if up.places.is_empty() && up.perhaps.is_empty() && up.open.is_none() {
            said.top = Some(body);
        }
        let sure = up.places.iter().map(|place| (*place, None));
        let perhaps = up.perhaps.iter().map(|&spot| {
            let by = ByTrait { spot, body };
            (spot, Some(by))
        });
        for (place, by) in sure.chain(perhaps) {
            self.take_for(place.body);
            if self.bound.is_over() {
                return None;
            }
            let again = up.each.then(|| self.asks.again(place)).flatten();
            said.ways
                .add(again.map(Ways::of_other_runs).unwrap_or_default());
            let (ways, goes_on) = match failing {
                true => self.asks.failing(place),
                false => self.asks.here(place),
            };
            said.ways.add(match by {
                Some(by) => ways.perhaps(by.why(self.program)),
                None => ways,
            });
            let goes = goes_on.from(place.body);
            onward.extend(goes.map(|(over, on)| (over, Goes { on, by })));
        }
        Some((said, onward))
    }

    /// Finds what the ways up to this start say, and of each function on them; false where the bound ends it.
    fn work_out(&self, first: Start) -> bool {
        let mut known = self.known.borrow_mut();
        let mut new = HashMap::from([(first, Said::default())]);
        // For each function those from which a way goes on through it.
        let mut below: HashMap<Start, Vec<(Start, Goes)>> = HashMap::new();
        let mut order = vec![first];
        let mut at = 0;
        while let Some(&start) = order.get(at) {
            at += 1;
            let Some((mut said, onward)) = self.leading_to(start) else {
                return false;
            };
            for (over, goes) in onward {
                if let Some(known) = known.get(&over) {
                    said.take(known.up_to(&goes, self.program));
                    continue;
                }
                below.entry(over).or_default().push((start, goes));
                new.entry(over).or_insert_with(|| {
                    order.push(over);
                    Said::default()
                });
            }
            new.insert(start, said);
        }
        // Each grows a few times at most, so this ends, also where functions run one another in a circle.
        let mut todo = order;
        while let Some(start) = todo.pop() {
            let over = new.get(&start).cloned().unwrap_or_default();
            for (below, goes) in below.get(&start).into_iter().flatten() {
                if let Some(said) = new.get_mut(below)
                    && said.take(over.up_to(goes, self.program))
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

impl ByTrait {
    /// Why it is not known whether the call runs it.
    fn why(self, program: &Program<'_>) -> impl Fn() -> String {
        move || program.by_trait(self.spot, self.body)
    }
}

impl<'p, 'f> Said<'p, 'f> {
    /// Takes in what the ways say up to the start of a function that runs this one, and tells whether that is new.
    fn take(&mut self, over: Self) -> bool {
        let said = |one: &Self| {
            let (behind, perhaps) = (&one.top_behind, &one.top_perhaps);
            (one.top.is_some(), behind.is_some(), perhaps.is_some())
        };
        let before = said(self);
        let new = self.ways.add(over.ways);
        self.top = self.top.or(over.top);
        self.top_behind = self.top_behind.take().or(over.top_behind);
        self.top_perhaps = self.top_perhaps.or(over.top_perhaps);
        new || said(self) != before
    }

    /// The same for a function from which the ways go on so to this one.
    fn up_to(&self, goes: &Goes, program: &'p Program<'f>) -> Self {
        let mut said = self.through(&goes.on);
        let Some(by) = goes.by else {
            return said;
        };
        said.ways = said.ways.perhaps(by.why(program));
        // That call may have done it, or this one may not lead here.
        if said.top_behind.take().is_some() {
            said.ways.add(Ways::open(by.why(program)));
        }
        said.top_perhaps = said.top.take().map(|top| (top, by)).or(said.top_perhaps);
        said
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
                top_perhaps: None,
            });
            if self.top_perhaps.is_some() {
                let call = Rc::clone(call);
                said.ways.add(Ways::open(move || call.to_string()));
            }
        }
        if let Some(past) = &goes_on.past {
            let over = self.clone();
            said.take(Self {
                ways: over.ways.turned_aside(past),
                ..over
            });
        }
        if let Some(by) = &goes_on.failing {
            let over = self.clone();
            said.take(Self {
                ways: over.ways.named(by),
                ..over
            });
        }
        said
    }
}
