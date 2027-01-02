//! How far something that was put into a local goes until something else takes its place.

use super::{
    Walk,
    lies::Lies,
};
use crate::{
    facts::End,
    program::{
        Code,
        Spot,
    },
};
use std::collections::BTreeSet;

/// Where a walk through a body begins.
#[derive(Clone, Copy)]
pub(crate) enum From {
    /// At the body's start.
    Start,
    /// Behind this place, where it is put into its local.
    Put(Spot),
    /// Behind this place, where it is used.
    Use(Spot),
}

impl From {
    pub(crate) fn of(put: Option<Spot>) -> Self {
        put.map_or(Self::Start, Self::Put)
    }
}

/// What some ways come by.
pub(crate) struct Reach {
    /// The last place that they come by behind the one where they begin, in its block.
    tail: Option<(Spot, usize)>,
    /// The same of each block that they enter.
    entered: Vec<Option<usize>>,
    /// Whether one comes to the end of the function, or to where something else is put there.
    pub(crate) passes: bool,
}

impl Reach {
    /// Whether they come by this place.
    pub(crate) fn has(&self, spot: Spot) -> bool {
        let tail = self.tail.is_some_and(|(from, last)| {
            from.block == spot.block && from.at < spot.at && spot.at <= last
        });
        tail || self.entered[spot.block].is_some_and(|last| spot.at <= last)
    }
}

impl<'f> Walk<'_, 'f> {
    /// The ways on which something lies in its place, each until it comes to one of `stops` or to one of `puts`.
    pub(crate) fn reach(
        &self,
        body: usize,
        from: From,
        stops: &BTreeSet<Spot>,
        puts: &BTreeSet<Spot>,
    ) -> Reach {
        let code = &self.program.bodies[body];
        let mut reach = Reach {
            tail: None,
            entered: vec![None; code.blocks().len()],
            passes: false,
        };
        let mut todo = match from {
            From::Start => vec![0],
            // What is used there is given to what takes its place.
            From::Use(spot) if puts.contains(&spot) => {
                reach.passes = true;
                return reach;
            }
            From::Put(spot) | From::Use(spot) => {
                let way = code.through(spot, true, stops, puts);
                reach.tail = Some((spot, way.last));
                reach.passes |= way.passes;
                way.next
            }
        };
        while let Some(block) = todo.pop() {
            if reach.entered[block].is_some() {
                continue;
            }
            let top = Spot { body, block, at: 0 };
            let way = code.through(top, false, stops, puts);
            reach.entered[block] = Some(way.last);
            reach.passes |= way.passes;
            todo.extend(way.next);
        }
        reach
    }

    /// Where something else is put in the place of this.
    pub(crate) fn puts(&self, body: usize, lies: &Lies<'f>) -> BTreeSet<Spot> {
        let puts = self.program.bodies[body].given_at(lies.local).iter();
        let puts = puts.map(|(block, at)| Spot {
            body,
            block: *block,
            at: *at,
        });
        let puts = puts.filter(|spot| {
            let to = match self.program.write(*spot) {
                Some(write) => Some(&write.to),
                None => self.program.call(*spot).map(|call| &call.result),
            };
            let steps = to.and_then(|to| self.program.within(&to.steps));
            steps.is_some_and(|steps| lies.within.starts_with(&steps))
        });
        puts.collect()
    }
}

/// How a way goes through one block.
struct Through {
    /// The last place that it comes by there.
    last: usize,
    passes: bool,
    /// The blocks that it goes on to.
    next: Vec<usize>,
}

impl Code<'_> {
    /// The way from `from` to the end of its block, which leaves out that place itself where it begins `behind` it.
    fn through(
        &self,
        from: Spot,
        behind: bool,
        stops: &BTreeSet<Spot>,
        puts: &BTreeSet<Spot>,
    ) -> Through {
        let first = |of: &BTreeSet<Spot>| {
            let mut of = of.range(from..).filter(|spot| !behind || **spot != from);
            of.next()
                .filter(|spot| spot.block == from.block)
                .map(|spot| spot.at)
        };
        let (stop, put) = (first(stops), first(puts));
        // At one place the use comes first.
        let passes = put.is_some_and(|put| stop.is_none_or(|stop| put < stop));
        match stop.into_iter().chain(put).min() {
            Some(last) => Through {
                last,
                passes,
                next: Vec::new(),
            },
            None => Through {
                last: usize::MAX,
                passes: matches!(self.blocks()[from.block].end, End::Return),
                next: self.next(from.block),
            },
        }
    }
}
