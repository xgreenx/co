//! All that is done with an answer in one body while it lies in one place, and what our functions do with what is lent to
//! them.

use super::{
    Walk,
    lies::{
        As,
        Given,
        Held,
        In,
        Lies,
    },
    uses::{
        Goes,
        Use,
    },
};
use crate::{
    facts::End,
    names::{
        is_language,
        short,
    },
    program::Spot,
};
use std::collections::BTreeSet;

/// What is done with an answer from where it is put until it goes on.
#[derive(Default)]
pub(crate) struct Around<'f> {
    /// Where the answer itself goes on.
    pub(crate) goes: Vec<(Spot, Goes<'f>)>,
    /// Where it is looked at.
    pub(crate) looks: Vec<(Spot, String)>,
    /// Where it may be.
    pub(crate) perhaps: Vec<(Spot, String)>,
    /// Where it is looked at whatever the code there does.
    pub(crate) sure: BTreeSet<Spot>,
    /// Where something is done with it, as far as that is known.
    pub(crate) stops: BTreeSet<Spot>,
    /// What the function hands back of what was lent to it.
    outs: BTreeSet<(As, Vec<In<'f>>)>,
    /// Whether it is a future that is asked until the answer is there.
    pub(crate) polled: bool,
}

/// What a function of ours does with something that is lent to it, on all its ways; each grows while more is known of the
/// functions that it calls.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct Seen<'f> {
    /// How it looks at it on some way.
    looks: Option<String>,
    /// Why some way may look at it.
    perhaps: Option<String>,
    /// Whether some way does nothing with it.
    misses: bool,
    /// What it hands back of it.
    outs: BTreeSet<(As, Vec<In<'f>>)>,
}

impl<'f> Walk<'_, 'f> {
    /// What is done with what `held` holds.
    pub(crate) fn around(&mut self, held: &Held<'f>) -> Around<'f> {
        loop {
            let mut asked = BTreeSet::new();
            let around = self.around_so_far(held, &mut asked);
            if asked.is_empty() || self.bound.is_over() {
                return around;
            }
            self.settle(asked.into_iter().collect());
        }
    }

    /// Works out what these functions do, and all that they lead to. They may run one another: nothing is known of any at
    /// first, and they are looked at until no look finds more.
    fn settle(&mut self, mut asked: Vec<Given<'f>>) {
        for given in &asked {
            self.seen.insert(given.clone(), Seen::default());
        }
        let mut at = 0;
        while let Some(given) = asked.get(at).cloned() {
            at += 1;
            self.look_into(&given, &mut asked);
        }
        let mut grows = true;
        while grows && !self.bound.is_over() {
            grows = false;
            // Those that are called first.
            for at in (0..asked.len()).rev() {
                let given = asked[at].clone();
                grows |= self.look_into(&given, &mut asked);
            }
        }
    }

    /// Looks at one of them, and says whether that found more.
    fn look_into(&mut self, given: &Given<'f>, asked: &mut Vec<Given<'f>>) -> bool {
        let held = Held::of(given.clone());
        let mut new = BTreeSet::new();
        let around = self.around_so_far(&held, &mut new);
        let misses = self.passes_by(&held, &around.stops, around.polled);
        let is_new = !new.is_empty();
        for one in new {
            self.seen.insert(one.clone(), Seen::default());
            asked.push(one);
        }
        let seen = self.seen.entry(given.clone()).or_default();
        let before = seen.clone();
        let first = |all: Vec<(Spot, String)>| all.into_iter().next().map(|(_, why)| why);
        seen.looks = seen.looks.take().or_else(|| first(around.looks));
        seen.perhaps = seen.perhaps.take().or_else(|| first(around.perhaps));
        seen.misses |= misses;
        seen.outs.extend(around.outs);
        is_new || *seen != before
    }

    /// The same, as far as it is known what our functions do; those that were not looked at yet are `asked` for.
    fn around_so_far(
        &self,
        held: &Held<'f>,
        asked: &mut BTreeSet<Given<'f>>,
    ) -> Around<'f> {
        let mut around = Around::default();
        let code = &self.program.bodies[held.body];
        self.bound.take(1 + code.blocks().len() / 64);
        let mut seen = BTreeSet::new();
        let mut todo = vec![held.lies()];
        while let Some(lies) = todo.pop() {
            if !seen.insert(lies.clone()) {
                continue;
            }
            for (spot, why) in self.ended_with(held.body, &lies) {
                todo.extend(around.take(held, &lies, spot, lies.open(why)));
            }
            for used in code.uses(lies.local) {
                let spot = Spot {
                    body: held.body,
                    block: used.block,
                    at: used.at,
                };
                let uses = match self.use_of(held, &lies, spot, used) {
                    Use::Runs(given) => {
                        let Some(seen) = self.seen.get(&given) else {
                            around.stop(&lies, spot);
                            asked.insert(given);
                            continue;
                        };
                        self.ran(seen, &lies, spot, &mut around)
                    }
                    one => vec![one],
                };
                for one in uses {
                    todo.extend(around.take(held, &lies, spot, one));
                }
            }
        }
        around
    }

    /// Where something in which it lies ends by code of ours, which may look at it.
    fn ended_with(
        &self,
        body: usize,
        lies: &Lies<'f>,
    ) -> impl Iterator<Item = (Spot, String)> {
        let code = &self.program.bodies[body];
        let is_inside = !lies.within.is_empty();
        let local = lies.local;
        let blocks = code.blocks().iter().enumerate();
        blocks.filter_map(move |(number, block)| match &block.end {
            End::Drop { of, runs, .. } if is_inside && of.local == local => {
                let ours = |path: &&&str| !path.is_empty() && !is_language(path);
                let run = runs.iter().find(ours)?;
                let spot = code.end_of(body, number);
                let at = self.program.told(spot);
                Some((spot, format!("{} ends what it lies in, {at}", short(run))))
            }
            _ => None,
        })
    }

    /// What a function of ours that was lent it has done, and where what it hands back goes.
    fn ran(
        &self,
        seen: &Seen<'f>,
        lies: &Lies<'f>,
        spot: Spot,
        around: &mut Around<'f>,
    ) -> Vec<Use<'f>> {
        let looks = seen.looks.iter().cloned();
        around.looks.extend(looks.map(|why| (spot, why)));
        let perhaps = seen.perhaps.iter().cloned();
        around.perhaps.extend(perhaps.map(|why| (spot, why)));
        if !seen.misses && seen.outs.is_empty() {
            around.stop(lies, spot);
            if seen.perhaps.is_none() && seen.looks.is_some() && !lies.perhaps {
                around.sure.insert(spot);
            }
        }
        let Some(call) = self.program.call(spot) else {
            return Vec::new();
        };
        let outs = seen.outs.iter().cloned();
        let outs = outs.map(|(holds, within)| {
            match self.put(spot, &call.result, holds, within) {
                Use::Lies(next) => Use::Lies(Lies {
                    perhaps: seen.misses,
                    ..next
                }),
                one => one,
            }
        });
        outs.collect()
    }
}

impl<'f> Around<'f> {
    /// Takes in one use, and answers where it lies too by that.
    fn take(
        &mut self,
        held: &Held<'f>,
        lies: &Lies<'f>,
        spot: Spot,
        one: Use<'f>,
    ) -> Option<Lies<'f>> {
        match one {
            Use::Nothing | Use::Runs(_) => return None,
            Use::Polled => {
                self.polled = true;
                return None;
            }
            Use::Lies(next) if next.local != 0 => {
                return Some(Lies {
                    perhaps: next.perhaps || lies.perhaps,
                    ..next
                });
            }
            Use::Lies(next) => {
                self.out(held, spot, next.holds, next.within, "it is handed back");
                if next.perhaps {
                    return None;
                }
            }
            Use::HandedOn(why) => self.out(held, spot, As::Borrow, Vec::new(), &why),
            Use::Look(why) => {
                if !lies.perhaps {
                    self.sure.insert(spot);
                }
                self.looks.push((spot, why));
            }
            Use::Perhaps(why) => self.perhaps.push((spot, why)),
            Use::Goes(goes) => self.goes.push((spot, goes)),
        }
        self.stop(lies, spot);
        None
    }

    /// No way goes past this use without that something is done with it, unless something else may lie there.
    fn stop(&mut self, lies: &Lies<'f>, spot: Spot) {
        if !lies.perhaps {
            self.stops.insert(spot);
        }
    }

    /// The caller has it: what was lent goes back to where it was lent, and a copy of the answer is handed on.
    fn out(
        &mut self,
        held: &Held<'f>,
        spot: Spot,
        holds: As,
        within: Vec<In<'f>>,
        why: &str,
    ) {
        if held.is_lent() {
            self.outs.insert((holds, within));
            return;
        }
        let holds = match holds {
            As::Borrow => As::Answer,
            holds => holds,
        };
        self.goes
            .push((spot, Goes::Out(why.to_owned(), holds, within)));
    }
}
