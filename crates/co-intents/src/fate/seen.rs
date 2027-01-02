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
    reach::From,
    uses::{
        Goes,
        Use,
    },
};
use crate::{
    facts::{
        End,
        Step,
    },
    names::{
        is_language,
        short,
    },
    program::Spot,
};
use std::{
    collections::BTreeSet,
    mem,
};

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
    /// What the function hands back of what was lent to it, and where.
    outs: Vec<(Spot, As, Vec<In<'f>>)>,
    /// Where something else may be put in its place through a borrow.
    changes: BTreeSet<Spot>,
    /// Whether it is a future that is asked until the answer is there.
    pub(crate) polled: bool,
    /// The functions that are lent it and were not looked at yet.
    asked: BTreeSet<Given<'f>>,
    /// Whether it was lent to the function.
    is_lent: bool,
}

/// What a function of ours does with something that is lent to it, on all its ways; each grows while more is known of the
/// functions that it calls.
#[derive(Clone, PartialEq, Eq)]
pub(crate) struct Seen<'f> {
    /// Whether each way comes to a look at it that is known.
    always: bool,
    /// How it looks at it on some way.
    looks: Option<String>,
    /// Why some way may look at it.
    perhaps: Option<String>,
    /// Whether some way does nothing with it.
    misses: bool,
    /// Whether it may put something else in its place.
    changes: bool,
    /// What it hands back of it.
    outs: BTreeSet<(As, Vec<In<'f>>)>,
}

impl Default for Seen<'_> {
    /// What is assumed of one that was not looked at yet: each look at it can only find less.
    fn default() -> Self {
        Self {
            always: true,
            looks: None,
            perhaps: None,
            misses: false,
            changes: false,
            outs: BTreeSet::new(),
        }
    }
}

impl<'f> Walk<'_, 'f> {
    /// What is done with what `held` holds.
    pub(crate) fn around(&mut self, held: &Held<'f>) -> Around<'f> {
        loop {
            let around = self.around_so_far(held);
            if around.asked.is_empty() || self.bound.is_over() {
                return around;
            }
            self.settle(around.asked.into_iter().collect());
        }
    }

    /// Works out what these functions do, and all that they lead to. They may run one another: nothing is known of any at
    /// first, and they are looked at until no look finds more.
    fn settle(&mut self, mut asked: Vec<Given<'f>>) {
        for given in &asked {
            self.seen.insert(given.clone(), Seen::default());
        }
        let mut at = 0;
        while let Some(given) = asked.get(at).cloned()
            && !self.bound.is_over()
        {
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
        let around = self.around_so_far(&held);
        let misses = self.passes_by(&held, &around.stops, around.polled);
        let passes = self.passes_by(&held, &around.sure, around.polled);
        let is_new = !around.asked.is_empty();
        for one in around.asked {
            self.seen.insert(one.clone(), Seen::default());
            asked.push(one);
        }
        let seen = self.seen.entry(given.clone()).or_default();
        let before = seen.clone();
        let first = |all: Vec<(Spot, String)>| all.into_iter().next().map(|(_, why)| why);
        seen.looks = seen.looks.take().or_else(|| first(around.looks));
        seen.perhaps = seen.perhaps.take().or_else(|| first(around.perhaps));
        seen.misses |= misses;
        seen.always &= !passes;
        seen.changes |= !around.changes.is_empty();
        let outs = around.outs.into_iter();
        seen.outs
            .extend(outs.map(|(_, holds, within)| (holds, within)));
        is_new || *seen != before
    }

    /// The same, as far as it is known what our functions do.
    fn around_so_far(&self, held: &Held<'f>) -> Around<'f> {
        let mut around = Around {
            is_lent: held.is_lent(),
            ..Around::default()
        };
        let code = &self.program.bodies[held.body];
        self.bound.take(1 + code.blocks().len() / 64);
        let puts = self.puts(held.body, &held.lies());
        let mut seen = BTreeSet::new();
        let mut todo = vec![held.lies()];
        while let Some(lies) = todo.pop() {
            if !seen.insert(lies.clone()) {
                continue;
            }
            let replaced = self.puts(held.body, &lies);
            let from = From::of(lies.put);
            let here = self.reach(held.body, from, &BTreeSet::new(), &replaced);
            if lies.may_change {
                let changed = replaced.iter().filter(|put| self.is_through(**put));
                around.changes.extend(changed.filter(|put| here.has(**put)));
            }
            let ends = self.ended_with(held.body, &lies);
            for (spot, why) in ends.filter(|(spot, _)| here.has(*spot)) {
                todo.extend(around.take(&lies, spot, lies.open(why)));
            }
            for used in code.uses(lies.local) {
                let spot = Spot {
                    body: held.body,
                    block: used.block,
                    at: used.at,
                };
                if !here.has(spot) {
                    continue;
                }
                let uses = match self.use_of(&lies, spot, used) {
                    Use::Runs(given) => self.ran(given, &lies, spot, &mut around),
                    one => vec![one],
                };
                for one in uses {
                    todo.extend(around.take(&lies, spot, one));
                }
            }
        }
        self.outlived(held, &puts, &seen, &mut around);
        self.changed(held, &puts, &mut around);
        around
    }

    /// Whether what is put at this place goes through a borrow.
    fn is_through(&self, put: Spot) -> bool {
        let to = match self.program.write(put) {
            Some(write) => Some(&write.to),
            None => self.program.call(put).map(|call| &call.result),
        };
        to.is_some_and(|to| to.steps.contains(&Step::Behind))
    }

    /// Takes in where something else takes its place while what was said of it, or a copy, is used later.
    fn outlived(
        &self,
        held: &Held<'f>,
        puts: &BTreeSet<Spot>,
        all: &BTreeSet<Lies<'f>>,
        around: &mut Around<'f>,
    ) {
        let code = &self.program.bodies[held.body];
        let own = held.lies();
        for put in puts {
            let is_kept = all.iter().filter(|lies| **lies != own).any(|lies| {
                let replaced = self.puts(held.body, lies);
                let none = BTreeSet::new();
                let from = From::of(lies.put);
                let before = self.reach(held.body, from, &none, &replaced);
                let behind = self.reach(held.body, From::Use(*put), &none, &replaced);
                before.has(*put)
                    && code.uses(lies.local).iter().any(|used| {
                        behind.has(Spot {
                            body: held.body,
                            block: used.block,
                            at: used.at,
                        })
                    })
            });
            if is_kept {
                let at = self.program.told(*put);
                let why = format!(
                    "another takes its place at {at}, and what was said of it is asked behind that"
                );
                around.perhaps.push((*put, why));
                around.stops.insert(*put);
            }
        }
    }

    /// Takes in that behind a change through a borrow something else may lie in its place.
    fn changed(&self, held: &Held<'f>, puts: &BTreeSet<Spot>, around: &mut Around<'f>) {
        for change in mem::take(&mut around.changes) {
            let none = BTreeSet::new();
            let behind = self.reach(held.body, From::Use(change), &none, puts);
            let at = self.program.told(change);
            let why = || format!("it may be changed through a borrow, {at}");
            for (spot, goes) in &mut around.goes {
                if behind.has(*spot) {
                    *goes = Goes::Open(why());
                }
            }
            let is_behind = |spot: &Spot| *spot != change && behind.has(*spot);
            let looks = mem::take(&mut around.looks);
            let (open, looks): (Vec<_>, Vec<_>) =
                looks.into_iter().partition(|(spot, _)| is_behind(spot));
            around.looks = looks;
            around
                .perhaps
                .extend(open.iter().map(|(spot, _)| (*spot, why())));
            around.sure.retain(|spot| !is_behind(spot));
            let outs = mem::take(&mut around.outs);
            let (open, outs): (Vec<_>, Vec<_>) =
                outs.into_iter().partition(|(spot, ..)| is_behind(spot));
            around.outs = outs;
            around
                .perhaps
                .extend(open.iter().map(|(spot, ..)| (*spot, why())));
            around.changes.insert(change);
        }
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
        given: Given<'f>,
        lies: &Lies<'f>,
        spot: Spot,
        around: &mut Around<'f>,
    ) -> Vec<Use<'f>> {
        let Some(seen) = self.seen.get(&given) else {
            around.look(lies, spot);
            around.asked.insert(given);
            return Vec::new();
        };
        let looks = seen.looks.iter().cloned();
        around.looks.extend(looks.map(|why| (spot, why)));
        let perhaps = seen.perhaps.iter().cloned();
        around.perhaps.extend(perhaps.map(|why| (spot, why)));
        if seen.changes {
            around.changes.insert(spot);
        }
        if seen.always {
            around.look(lies, spot);
        } else if !seen.misses && seen.outs.is_empty() {
            around.stop(lies, spot);
        }
        let Some(call) = self.program.call(spot) else {
            return Vec::new();
        };
        let outs = seen.outs.iter().cloned();
        let outs = outs.map(|(holds, within)| {
            let back = Lies {
                holds,
                ..lies.clone()
            };
            match self.put(&back, spot, &call.result, within) {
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
    fn take(&mut self, lies: &Lies<'f>, spot: Spot, one: Use<'f>) -> Option<Lies<'f>> {
        match one {
            Use::Nothing | Use::Runs(_) => return None,
            Use::Polled => {
                self.polled = true;
                return None;
            }
            Use::Lies(next) => {
                let next = Lies {
                    perhaps: next.perhaps || lies.perhaps,
                    ..next
                };
                if next.local != 0 {
                    return Some(next);
                }
                self.stop(&next, spot);
                self.out(next, spot, "it is handed back".to_owned());
                return None;
            }
            Use::HandedOn(why) => {
                let back = Lies {
                    local: 0,
                    within: Vec::new(),
                    ..lies.clone()
                };
                self.out(back, spot, why);
            }
            Use::Look(why) => {
                self.look(lies, spot);
                self.looks.push((spot, why));
            }
            Use::Perhaps(why) => {
                self.perhaps.push((spot, why));
                if lies.may_change {
                    self.changes.insert(spot);
                }
            }
            // Of what is lent only a future has an answer that goes on, and that is the caller's.
            Use::Goes(_) if self.is_lent => {
                self.perhaps.push((
                    spot,
                    "a function that it is lent to waits for it".to_owned(),
                ));
            }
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

    /// The same of a use that is a look at it.
    fn look(&mut self, lies: &Lies<'f>, spot: Spot) {
        self.stop(lies, spot);
        if !lies.perhaps {
            self.sure.insert(spot);
        }
    }

    /// The caller has it: what was lent goes back to where it was lent, and a copy of the answer is handed on.
    fn out(&mut self, lies: Lies<'f>, spot: Spot, why: String) {
        if self.is_lent {
            self.outs.push((spot, lies.holds, lies.within));
            return;
        }
        let holds = match lies.holds {
            As::Borrow => As::Answer,
            holds => holds,
        };
        self.goes.push((spot, Goes::Out(why, holds, lies.within)));
    }
}
