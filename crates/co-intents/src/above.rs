//! The way from a place up through whatever runs its function.

use crate::{
    bound::Left,
    program::{
        Program,
        Spot,
    },
    truth::Ways,
};
use std::{
    collections::BTreeSet,
    rc::Rc,
};

/// Where the way goes on that leads up out of a body.
#[derive(Default)]
pub(crate) struct Up {
    pub(crate) places: BTreeSet<Spot>,
    /// Why there may be more.
    pub(crate) open: Option<String>,
    /// Whether nothing above can settle that.
    pub(crate) ends: bool,
}

/// What a question says of a place, in its function and in all that leads to it.
pub(crate) struct Above<'p, 'f> {
    program: &'p Program<'f>,
    bound: Rc<Left>,
    up: Box<dyn Fn(usize) -> Rc<Up> + 'p>,
    /// Why it is a no where nothing leads to a body.
    top: fn(&Program<'_>, usize) -> String,
}

impl<'p, 'f> Above<'p, 'f> {
    pub(crate) fn new(
        program: &'p Program<'f>,
        bound: Rc<Left>,
        up: Box<dyn Fn(usize) -> Rc<Up> + 'p>,
        top: fn(&Program<'_>, usize) -> String,
    ) -> Self {
        Self {
            program,
            bound,
            up,
            top,
        }
    }

    /// What `here` says of `spot`, and of each place that the way leads on to where `here` leaves it open.
    pub(crate) fn ways(
        &self,
        spot: Spot,
        here: &dyn Fn(Spot) -> (Ways<'p, 'f>, bool),
    ) -> Ways<'p, 'f> {
        let mut all = Ways::default();
        let mut seen = BTreeSet::from([spot]);
        let mut todo = vec![spot];
        while let Some(spot) = todo.pop() {
            self.bound
                .take(1 + self.program.bodies[spot.body].blocks().len() / 64);
            if self.bound.is_over() {
                all.add(Ways::open(|| Left::WHY.to_owned()));
                break;
            }
            let (ways, goes_on) = here(spot);
            all.add(ways);
            if !goes_on {
                continue;
            }
            let up = (self.up)(spot.body);
            let (program, top) = (self.program, self.top);
            if up.places.is_empty() && up.open.is_none() {
                all.add(Ways::no(move || top(program, spot.body)));
            }
            if let Some(why) = up.open.clone() {
                all.add(Ways::open(move || why.clone()));
            }
            if !up.ends {
                todo.extend(up.places.iter().copied().filter(|one| seen.insert(*one)));
            }
            if all.full() {
                break;
            }
        }
        all
    }
}
