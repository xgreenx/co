//! Which case of its answer a function of ours gives only where a step that it does gave the one that is asked for.

use super::{
    Behind,
    Came,
    Free,
    INSIDE,
    MOST,
    Turn,
};
use crate::{
    cases::{
        Case,
        KNOWN,
        swapped,
    },
    facts::{
        Call,
        End,
        Kind,
        Makes,
        Place,
        Value,
    },
    names::{
        self,
        Passes,
        fits,
        last,
    },
    program::{
        Code,
        Program,
        Spot,
    },
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    rc::Rc,
};

/// What the ways through a function of ours say of the steps.
#[derive(Default)]
pub(crate) struct Helped {
    /// Where one of its ways has done one of them.
    pub(crate) done: Option<Spot>,
    /// Whether one of them has done none.
    pub(crate) free: bool,
    /// Whether that is not known of one.
    pub(crate) open: bool,
    /// The call that names no function and may have done one, where one has done none beside it.
    pub(crate) behind: Option<Rc<str>>,
    /// The cases that it gives only where it has done one.
    pub(crate) when: Vec<When>,
}

/// A case that a function gives only where it has done a step.
pub(crate) struct When {
    pub(crate) case: Case,
    /// Whether it may have done one where it gives another case too.
    pub(crate) others: bool,
}

impl Helped {
    fn open() -> Self {
        Self {
            open: true,
            ..Self::default()
        }
    }
}

/// What a function answers on one of its ways.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Said<'f> {
    /// This case.
    Is(&'f str),
    /// What the call at the end of this block answered.
    Of {
        block: usize,
        /// Whether what lies in its case is the same too.
        whole: bool,
        /// Whether an `Option` was made of its `Result`, or the other way round.
        turned: bool,
    },
    /// What the function was given as its argument of this number, from 0.
    Given {
        arg: usize,
        whole: bool,
        turned: bool,
    },
    Untold,
}

/// Where the case of an answer is asked for in a body.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Site {
    pub(crate) block: usize,
    /// The number of the step that is called there; none where a function of ours is that does one.
    pub(crate) step: Option<usize>,
}

impl<'f> Behind<'_, 'f> {
    /// The calls of a body whose answer's case counts. Each has a bit of its own by its place.
    pub(crate) fn sites(&self, body: usize) -> Rc<[Site]> {
        if let Some(sites) = self.sites.borrow().get(&body) {
            return Rc::clone(sites);
        }
        let mut sites = BTreeSet::new();
        for (number, one) in self.steps.iter().enumerate() {
            if one.gave.is_none() {
                continue;
            }
            let code = &self.program.bodies[body];
            for (block, _) in code.calls() {
                if one.order.is_one(body, block) {
                    let step = Some(number);
                    sites.insert(Site { block, step });
                } else if self.helper(body, block).is_some() {
                    sites.insert(Site { block, step: None });
                }
            }
        }
        let sites: Rc<[Site]> = sites.into_iter().collect();
        self.sites.borrow_mut().insert(body, Rc::clone(&sites));
        sites
    }

    /// The function of ours that the call at the end of a block runs, where that one does a step whose case is asked for.
    pub(crate) fn helper(&self, body: usize, block: usize) -> Option<usize> {
        let End::Call(call) = &self.program.bodies[body].blocks()[block].end else {
            return None;
        };
        let mut steps = self.steps.iter();
        if steps.any(|one| one.order.is_one(body, block)) {
            return None;
        }
        let asked = self.steps.iter().filter(|one| one.gave.is_some());
        let mut asked = asked.filter(|one| {
            let steps = one.order.steps(body);
            steps.sure.contains_key(&block) || steps.maybe.contains_key(&block)
        });
        asked.find_map(|one| one.order.looks_into(body, block, call))
    }

    /// What the ways through a function of ours say.
    pub(crate) fn helped(&self, body: usize) -> Rc<Helped> {
        if let Some(known) = self.helps.borrow().get(&body) {
            // One that runs itself is not followed again.
            return known.clone().unwrap_or_else(|| Rc::new(self.unknown(body)));
        }
        if self.begun.get() >= INSIDE {
            return Rc::new(self.unknown(body));
        }
        self.helps.borrow_mut().insert(body, None);
        self.begun.set(self.begun.get() + 1);
        let helped = Rc::new(self.work_out(body));
        self.begun.set(self.begun.get() - 1);
        self.helps
            .borrow_mut()
            .insert(body, Some(Rc::clone(&helped)));
        helped
    }

    /// What is said of a function that is not followed: where nothing in it names one that does a step, it hangs on a call
    /// that names none.
    fn unknown(&self, body: usize) -> Helped {
        let mut asked = self.steps.iter().map(|one| &one.order);
        let mut behind = None;
        let named = asked.any(|order| {
            behind = behind.take().or_else(|| order.unnamed_in(body));
            order.named.may[body]
        });
        match named || behind.is_none() {
            true => Helped::open(),
            false => Helped {
                behind,
                ..Helped::default()
            },
        }
    }

    fn work_out(&self, body: usize) -> Helped {
        for step in &self.steps {
            step.order.take_for(body);
            if step.order.bound.is_over() {
                return Helped::open();
            }
            if step.order.untold(body).is_some() {
                return self.unknown(body);
            }
        }
        let code = &self.program.bodies[body];
        if code.may_be_changed(0) {
            return self.unknown(body);
        }
        let sites = self.sites(body);
        let turns = self.turns(body, &sites);
        let mut exits = BTreeSet::new();
        let mut differ = vec![0; code.blocks().len()];
        let first = (0, Came::Free(Free::default()), Said::Untold);
        let mut seen = BTreeSet::from([first.clone()]);
        let mut todo = vec![first];
        while let Some((block, came, said)) = todo.pop() {
            differ[block] += 1;
            if differ[block] > MOST {
                return self.unknown(body);
            }
            let said = code.said(Some((self.program, body)), block).unwrap_or(said);
            let end = Spot {
                body,
                block,
                at: usize::MAX,
            };
            let came = self.go(end, came, &sites);
            if let End::Return = code.blocks()[block].end {
                exits.extend(came.into_iter().map(|came| (came, said)));
                continue;
            }
            for next in code.next(block) {
                let came = came.iter().cloned();
                let came = came.filter_map(|came| turns.turned((block, next), came));
                let ways = came.map(|came| (next, came, said));
                todo.extend(ways.filter(|one| seen.insert(one.clone())));
            }
        }
        self.told_by(body, &sites, &exits)
    }

    fn told_by(
        &self,
        body: usize,
        sites: &[Site],
        exits: &BTreeSet<(Came, Said<'f>)>,
    ) -> Helped {
        let mut helped = Helped::default();
        for (came, said) in exits {
            match came {
                Came::Done(at) => {
                    helped.done.get_or_insert(*at);
                }
                Came::Free(Free { asked: 0, behind }) => match &behind.0 {
                    Some(call) => {
                        helped.behind.get_or_insert_with(|| Rc::clone(call));
                    }
                    None => helped.free = true,
                },
                Came::Free(_) | Came::Open(_) => helped.open = true,
            }
            // Its caller asks for the case of that step.
            if let (Came::Free(free), Said::Of { block, .. }) = (came, said)
                && free.asked != 0
                && sites.iter().any(|site| site.block == *block)
            {
                helped
                    .done
                    .get_or_insert(self.program.bodies[body].end_of(body, *block));
            }
        }
        let others = helped.free || helped.open || helped.behind.is_some();
        if helped.done.is_none() || !others {
            return helped;
        }
        let known = KNOWN.iter().map(|name| Case(vec![(*name).to_owned()]));
        let asked = self.steps.iter().filter_map(|one| one.gave.clone());
        let asked = asked.filter(|case| case.0.len() > 1);
        helped.when = known
            .chain(asked)
            .filter_map(|case| {
                let others = self.only_where_done(body, sites, exits, &case)?;
                Some(When { case, others })
            })
            .collect();
        helped
    }

    /// Whether a step may be done where another case is given than `case`; none where `case` may be given without one.
    fn only_where_done(
        &self,
        body: usize,
        sites: &[Site],
        exits: &BTreeSet<(Came, Said<'f>)>,
        case: &Case,
    ) -> Option<bool> {
        let (mut some, mut others) = (false, false);
        for (came, said) in exits {
            let (may_be, is_it) = match said {
                Said::Is(name) => {
                    let asked = case.0[0].as_str();
                    let is = match *name {
                        // A `?` hands on a failure of either type.
                        "Break" => matches!(asked, "Err" | "None"),
                        name => name == asked,
                    };
                    (is, is && case.0.len() == 1)
                }
                Said::Of { .. } | Said::Given { .. } | Said::Untold => (true, false),
            };
            let gives = || match (came, said) {
                (Came::Done(_), _) => Some(!is_it),
                (
                    Came::Free(free),
                    Said::Of {
                        block,
                        whole,
                        turned,
                    },
                ) => {
                    let sites = sites.iter().enumerate();
                    let asked = sites.filter(|(bit, site)| {
                        site.block == *block && free.asked & (1 << bit) != 0
                    });
                    let case = match turned {
                        true => &case.swapped(),
                        false => case,
                    };
                    self.gives(body, asked.map(|(_, site)| site), *whole, case)
                }
                _ => None,
            };
            match may_be {
                true => {
                    others |= gives()?;
                    some = true;
                }
                false => others |= *came != Came::Free(Free::default()),
            }
        }
        some.then_some(others)
    }

    /// The same of a way that answers what one of these calls of the body answered.
    fn gives<'s>(
        &self,
        body: usize,
        mut asked: impl Iterator<Item = &'s Site>,
        whole: bool,
        case: &Case,
    ) -> Option<bool> {
        if !whole && case.0.len() > 1 {
            return None;
        }
        asked.find_map(|site| match site.step {
            Some(step) => (self.steps[step].gave.as_ref() == Some(case)).then_some(false),
            None => {
                let helped = self.helped(self.helper(body, site.block)?);
                let when = helped.when.iter().find(|when| when.case == *case)?;
                Some(when.others)
            }
        })
    }
}

impl<'f> Code<'f> {
    /// What a block sets as the answer of its function, if anything; `of` is that of the program, where an answer is
    /// followed through functions of ours too.
    pub(crate) fn said(
        &self,
        of: Option<(&Program<'f>, usize)>,
        block: usize,
    ) -> Option<Said<'f>> {
        let one = &self.blocks()[block];
        if let End::Call(call) = &one.end
            && call.result.local == 0
        {
            return Some(self.said_at(of, block, one.writes.len()));
        }
        let own = &one.writes[..one.writes.len() - self.wraps(block)];
        let at = own.iter().rposition(|write| write.to.local == 0)?;
        Some(self.said_at(of, block, at))
    }

    /// Which case lies in what is given at a place of a block.
    fn said_at(
        &self,
        of: Option<(&Program<'f>, usize)>,
        block: usize,
        at: usize,
    ) -> Said<'f> {
        let (mut block, mut at) = (block, at);
        let (mut whole, mut turned) = (true, false);
        // Each local that leads on is given once, so as many steps are enough.
        for _ in self.locals() {
            let one = &self.blocks()[block];
            let (to, from) = match (one.writes.get(at), &one.end) {
                (Some(write), _) => match (&write.makes, write.of.as_slice()) {
                    _ if !write.to.steps.is_empty() => return Said::Untold,
                    (Makes::Made(path), _) => {
                        return Said::Is(match turned {
                            true => swapped(last(path)),
                            false => last(path),
                        });
                    }
                    (Makes::Same, [Value::Fixed(text @ ("true" | "false"))]) => {
                        return Said::Is(text);
                    }
                    (Makes::Same, [Value::Place(from)]) => (&write.to, from),
                    _ => return Said::Untold,
                },
                (None, End::Call(call)) if call.result.steps.is_empty() => {
                    if fits("FromResidual::from_residual", call.to) {
                        return Said::Is("Break");
                    }
                    let mut passes = Passes::of(call.to);
                    if let (Passes::Not, Some((program, body))) = (passes, of) {
                        passes = program.passes(body, call, 0);
                    }
                    match (passes, call.args.first()) {
                        (Passes::Whole | Passes::Case, Some(Value::Place(from))) => {
                            whole &= passes == Passes::Whole;
                            turned ^= names::swaps(call.to);
                            (&call.result, from)
                        }
                        _ => {
                            return Said::Of {
                                block,
                                whole,
                                turned,
                            };
                        }
                    }
                }
                _ => return Said::Untold,
            };
            let Place { local, steps } = from;
            if let Some(asked) = self.asked_by(from) {
                // A function of ours is called where it is waited for, another one where it stands.
                let made =
                    of.and_then(|(program, body)| match program.waited(body, asked) {
                        Some(_) => None,
                        None => program.made_for(body, asked),
                    });
                return Said::Of {
                    block: made.map_or(asked, |made| made.block),
                    whole,
                    turned,
                };
            }
            if !steps.is_empty() || *local == to.local || self.may_be_changed(*local) {
                return Said::Untold;
            }
            (block, at) = match self.given_at(*local) {
                [] if (1..=self.facts.args).contains(local) => {
                    let arg = local - 1;
                    return Said::Given { arg, whole, turned };
                }
                [one] if *local > self.facts.args => *one,
                _ => return Said::Untold,
            };
        }
        Said::Untold
    }
}

impl<'f> Program<'f> {
    /// What of a case goes through a function of ours that is given it as its argument `arg`.
    pub(crate) fn passes(&self, from: usize, call: &Call<&'f str>, arg: usize) -> Passes {
        let called = self.body(from, call.real).filter(|_| !call.dynamic);
        let Some(code) = called.map(|body| &self.bodies[body]) else {
            return Passes::Not;
        };
        if code.facts.kind != Kind::Function || code.may_be_changed(0) {
            return Passes::Not;
        }
        let mut all = Passes::Whole;
        let mut any = false;
        for said in (0..code.blocks().len()).filter_map(|block| code.said(None, block)) {
            match said {
                Said::Given {
                    arg: of,
                    whole,
                    turned: false,
                } if of == arg => {
                    any = true;
                    if !whole {
                        all = Passes::Case;
                    }
                }
                _ => return Passes::Not,
            }
        }
        match any {
            true => all,
            false => Passes::Not,
        }
    }
}

/// What the branches of a body say, each of the bit of a call.
#[derive(Default)]
pub(crate) struct Turns(BTreeMap<(usize, usize), Vec<(u64, Turn)>>);

impl Turns {
    /// Takes in what the branches say of the call with this bit.
    pub(crate) fn add(&mut self, bit: u64, edges: Vec<((usize, usize), Turn)>) {
        for (way, turn) in edges {
            self.0.entry(way).or_default().push((bit, turn));
        }
    }

    /// How a way that came so goes on from one block to the next; none where it cannot.
    pub(crate) fn turned(&self, way: (usize, usize), came: Came) -> Option<Came> {
        let mut turns = self.0.get(&way).into_iter().flatten();
        turns.try_fold(came, |came, (bit, turn)| match (turn, came) {
            (_, came @ Came::Done(_)) => Some(came),
            // Only that call's answer can be this case there, and the way has none or saw that it is another.
            (Turn::Right(_), Came::Free(free)) if free.asked & bit == 0 => None,
            (_, Came::Free(free)) if free.asked & bit == 0 => Some(Came::Free(free)),
            (Turn::Right(at), _) => Some(Came::Done(*at)),
            (Turn::Wrong, Came::Free(mut free)) => {
                free.asked &= !bit;
                Some(Came::Free(free))
            }
            (Turn::Open(why), Came::Free(_)) => Some(Came::Open(Rc::clone(why))),
            (_, came @ Came::Open(_)) => Some(came),
        })
    }
}
