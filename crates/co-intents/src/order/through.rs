//! What the ways through a function of ours come to, settled together with all functions that it runs: those may run one
//! another.

use super::{
    Comes,
    Maybe,
    Order,
};
use crate::{
    facts::End,
    program::Spot,
};
use std::{
    collections::{
        BTreeSet,
        HashMap,
        HashSet,
    },
    mem,
};

impl Order<'_, '_> {
    /// What the ways through a function come to.
    pub(super) fn through(&self, body: usize) -> Comes {
        if let Some(known) = self.throughs.borrow().get(&body) {
            return known.clone();
        }
        self.settle_from(body).unwrap_or_else(Comes::open)
    }

    /// The same of the ways through what may do the step at one place.
    pub(super) fn comes_of(&self, maybe: &Maybe) -> Comes {
        self.comes_by(maybe, |body| self.through(body))
    }

    fn comes_by(&self, maybe: &Maybe, through: impl FnOnce(usize) -> Comes) -> Comes {
        match maybe.inside {
            Some(body) if maybe.given => through(body).handed_it(),
            Some(body) => through(body),
            None => maybe.comes.clone(),
        }
    }

    /// Works it out for `body` and for each function that it runs and that is not known yet; none where the bound ends it.
    fn settle_from(&self, body: usize) -> Option<Comes> {
        let all = self.not_known_from(body);
        let places = all.iter().enumerate().map(|(at, body)| (*body, at));
        let places: HashMap<usize, usize> = places.collect();
        let mut above = vec![Vec::new(); all.len()];
        for (at, body) in all.iter().enumerate() {
            for inside in self.runs_inside(*body) {
                if let Some(below) = places.get(&inside) {
                    above[*below].push(at);
                }
            }
        }
        // A function grows a few times at most, so this ends. Those that are run come first.
        let mut comes = vec![Comes::default(); all.len()];
        let mut todo: BTreeSet<usize> = (0..all.len()).collect();
        while let Some(at) = todo.pop_first() {
            self.take_for(all[at]);
            if self.bound.is_over() {
                return None;
            }
            let new = self.once_through(all[at], |body| match places.get(&body) {
                Some(at) => comes[*at].clone(),
                None => self.through(body),
            });
            if comes[at].add(&new) {
                todo.extend(&above[at]);
            }
        }
        let last = comes.last().cloned();
        self.throughs
            .borrow_mut()
            .extend(all.into_iter().zip(comes));
        last
    }

    /// `body` and the functions that it runs, as far as they are not known: each behind those that it runs, but for
    /// functions that run one another.
    fn not_known_from(&self, body: usize) -> Vec<usize> {
        let mut all = Vec::new();
        let mut seen = HashSet::from([body]);
        let mut open = vec![(body, self.runs_inside(body))];
        while let Some((body, inside)) = open.last_mut() {
            match inside.pop() {
                Some(next) => {
                    if !self.throughs.borrow().contains_key(&next) && seen.insert(next) {
                        open.push((next, self.runs_inside(next)));
                    }
                }
                None => {
                    all.push(*body);
                    open.pop();
                }
            }
        }
        all
    }

    /// The functions that may do the step where `body` runs them.
    fn runs_inside(&self, body: usize) -> Vec<usize> {
        if self.untold(body).is_some() {
            return Vec::new();
        }
        let steps = self.steps(body);
        let maybe = steps.maybe.values().flatten();
        maybe.filter_map(|maybe| maybe.inside).collect()
    }

    /// What the ways through `body` come to, where `through` tells that of each function that it runs.
    fn once_through(&self, body: usize, through: impl Fn(usize) -> Comes) -> Comes {
        if self.untold(body).is_some() {
            if self.named.may[body] {
                return Comes::open();
            }
            let behind = self.unnamed_in(body);
            return Comes {
                free: behind.is_none(),
                behind,
                ..Comes::default()
            };
        }
        let code = &self.program.bodies[body];
        let steps = self.steps(body);
        let mut comes = Comes::default();
        // Of each block whether a way came there, and whether one came behind a call that names no function.
        let mut seen = vec![[false; 2]; code.blocks().len()];
        let mut todo = vec![(0, None)];
        while let Some((block, behind)) = todo.pop() {
            let lane = usize::from(behind.is_some());
            if mem::replace(&mut seen[block][lane], true) {
                continue;
            }
            if let Some(sure) = steps.sure.get(&block) {
                comes.done.get_or_insert(Spot {
                    body,
                    block,
                    at: sure.first,
                });
                continue;
            }
            let maybe = steps.maybe.get(&block).into_iter().flatten();
            let maybe = maybe.map(|maybe| (maybe, self.comes_by(maybe, &through)));
            let way = comes.take_in(maybe, behind);
            let ways = way.free.then_some(None);
            for behind in ways.into_iter().chain(way.behind.map(Some)) {
                if matches!(code.blocks()[block].end, End::Return) {
                    comes.free |= behind.is_none();
                    comes.behind = comes.behind.take().or_else(|| behind.clone());
                }
                let next = code.next(block).into_iter();
                todo.extend(next.map(|next| (next, behind.clone())));
            }
        }
        comes
    }
}
