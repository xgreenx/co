//! Where a field that is lent may be changed: whoever has the borrow does that, and not the place that makes it.

use crate::{
    facts::{
        End,
        Makes,
        Step,
        Value,
    },
    program::{
        By,
        Code,
        Program,
        Spot,
        Used,
    },
};
use std::collections::BTreeSet;

/// Where what one borrow leads to may be changed.
pub(crate) struct Changes {
    /// In the function that makes the borrow: the calls that are given it, and the writes through it.
    pub(crate) at: BTreeSet<Spot>,
    /// Why it may be changed somewhere else too.
    pub(crate) away: Option<&'static str>,
}

impl Program<'_> {
    /// Where the field that is lent at `spot` may be changed: there, where nothing is done with the borrow.
    pub(crate) fn changes(&self, spot: Spot) -> Changes {
        let mut changes = Changes {
            at: BTreeSet::new(),
            away: None,
        };
        let code = &self.bodies[spot.body];
        let Some(write) = self.write(spot) else {
            changes.at.insert(spot);
            return changes;
        };
        let lender = write.of.iter().find_map(|value| match value {
            Value::Place(place) => Some(place.local),
            _ => None,
        });
        let mut seen = BTreeSet::new();
        let mut todo = vec![write.to.local];
        while let Some(local) = todo.pop() {
            if !seen.insert(local) {
                continue;
            }
            if local <= code.facts.args {
                changes.away = Some("whoever has the borrow then may change it later");
                continue;
            }
            for used in code.uses(local) {
                if let By::Arg(_) = used.by {
                    changes.at.insert(Spot {
                        block: used.block,
                        at: used.at,
                        ..spot
                    });
                }
                todo.extend(code.goes_on_in(used, lender));
            }
            let through = code.changed_through(local);
            changes
                .at
                .extend(through.map(|(block, at)| Spot { block, at, ..spot }));
        }
        if changes.at.is_empty() {
            changes.at.insert(spot);
        }
        changes
    }
}

impl Code<'_> {
    /// Whether what lies in a local may be a borrow by which something is changed.
    fn may_lend(&self, local: usize) -> bool {
        let local = &self.locals()[local];
        local.holds || local.may_change
    }

    /// The locals in which a borrow lies once it was used so, beside that of the `lender` itself.
    fn goes_on_in(&self, used: &Used, lender: Option<usize>) -> Vec<usize> {
        let block = &self.blocks()[used.block];
        match (used.by, &block.end) {
            (By::Value(_), _) => {
                let write = &block.writes[used.at];
                let to = write.to.local;
                // By a shared borrow of the same nothing is changed.
                let lends = match write.makes {
                    Makes::Borrow => self.locals()[to].may_change,
                    _ => self.may_lend(to),
                };
                lends.then_some(to).into_iter().collect()
            }
            (By::Arg(arg), End::Call(call)) => {
                let result = call.result.local;
                let lent = self.lent().iter().filter(|lent| {
                    lent.block == used.block
                        && lent.arg != arg
                        && Some(lent.place.local) != lender
                        && self.locals()[lent.place.local].holds
                });
                let put = lent.map(|lent| lent.place.local);
                put.chain(self.may_lend(result).then_some(result)).collect()
            }
            (By::Arg(_) | By::Switch, _) => Vec::new(),
        }
    }

    /// The writes through the borrow in a local, and the ends of its life that run something.
    fn changed_through(&self, local: usize) -> impl Iterator<Item = (usize, usize)> {
        let given = self.given_at(local).iter().copied();
        let written = given.filter(|(block, at)| {
            let block = &self.blocks()[*block];
            let to = match (block.writes.get(*at), &block.end) {
                (Some(write), _) => &write.to,
                (None, End::Call(call)) => &call.result,
                _ => return false,
            };
            to.steps.contains(&Step::Behind)
        });
        let blocks = self.blocks().iter().enumerate();
        let ends = blocks.filter_map(move |(number, block)| match &block.end {
            End::Drop { of, runs, .. } if of.local == local && !runs.is_empty() => {
                Some((number, block.writes.len()))
            }
            _ => None,
        });
        written.chain(ends)
    }
}
