//! What becomes of an answer that may be a failure, followed forwards and into our own functions.
//!
//! The answer itself lies in one place at a time, and the walk goes with it from each to the next. A borrow of it, a copy
//! and what is said of it lie beside it: a use of those is a look at it, and each way from where it is put has to come to
//! one. What no rule is about is not known.

mod lies;
mod seen;
mod uses;

use crate::{
    bound::Left,
    facts::{
        End,
        Kind,
    },
    names::short,
    program::{
        Code,
        Program,
        Spot,
    },
    truth::Ways,
};
use lies::{
    As,
    Given,
    Held,
    In,
    Lies,
    To,
};
use seen::Seen;
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ops::Bound::{
        Excluded,
        Included,
        Unbounded,
    },
};
use uses::Goes;

/// What is asked of an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fate {
    /// Its failure is dropped or turned into something else.
    Lost,
    /// It goes to the caller.
    HandedOn,
}

/// What becomes of it in the end.
enum Ends {
    Is(Fate, String),
    Looked(String),
    Open(String),
}

/// A walk from one place where an answer lies, which looks at a function once for each argument.
struct Walk<'w, 'f> {
    program: &'w Program<'f>,
    bound: &'w Left,
    todo: Vec<Held<'f>>,
    /// The calls that lead into a function, each with what the walk came into the caller by.
    callers: BTreeMap<Given<'f>, BTreeSet<(Spot, Option<Given<'f>>)>>,
    /// What the functions hand back of what they are given.
    outs: BTreeMap<Given<'f>, BTreeSet<(As, Vec<In<'f>>)>>,
    /// What our functions do with what is lent to them.
    seen: BTreeMap<Given<'f>, Seen<'f>>,
    ends: Vec<Ends>,
}

impl<'f> Program<'f> {
    /// Whether the answer of the call at `spot` has this end, on each of its ways.
    pub(crate) fn fate<'w>(
        &'w self,
        spot: Spot,
        asked: Fate,
        bound: &Left,
    ) -> Ways<'w, 'f> {
        let Some(call) = self.call(spot) else {
            return Ways::open(|| "its answer is not told".to_owned());
        };
        let at = self.told(spot);
        if !call.result.steps.is_empty() {
            return match self.goes_to(spot.body, &call.result, Vec::new()) {
                To::Stays => Ways::no(move || format!("kept at {at}")),
                To::Local(..) | To::Untold => Ways::open(move || {
                    format!("kept at {at}, in something that the function made")
                }),
            };
        }
        if !self.bodies[spot.body].locals()[call.result.local].tells {
            return Ways::no(|| "its answer tells of no failure".to_owned());
        }
        let first = Held {
            body: spot.body,
            local: call.result.local,
            within: Vec::new(),
            holds: As::Answer,
            put: Some(spot),
            given: None,
        };
        let mut all = Ways::default();
        for end in Walk::new(self, bound).ends_from(first) {
            all.add(match end {
                Ends::Is(fate, why) if fate == asked => Ways::yes(move || why.clone()),
                Ends::Is(_, why) | Ends::Looked(why) => Ways::no(move || why.clone()),
                Ends::Open(why) => Ways::open(move || why.clone()),
            });
        }
        match all.says() {
            true => all,
            false => Ways::open(|| "no way that it goes comes to an end".to_owned()),
        }
    }
}

impl<'w, 'f> Walk<'w, 'f> {
    fn new(program: &'w Program<'f>, bound: &'w Left) -> Self {
        Self {
            program,
            bound,
            todo: Vec::new(),
            callers: BTreeMap::new(),
            outs: BTreeMap::new(),
            seen: BTreeMap::new(),
            ends: Vec::new(),
        }
    }

    /// All that becomes of it from `first` on.
    fn ends_from(mut self, first: Held<'f>) -> Vec<Ends> {
        let mut seen = BTreeSet::new();
        self.todo.push(first);
        while let Some(held) = self.todo.pop() {
            if !seen.insert(held.clone()) {
                continue;
            }
            self.ends_of(&held);
            if self.bound.is_over() {
                self.ends.push(Ends::Open(Left::WHY.to_owned()));
                break;
            }
        }
        self.ends
    }

    /// What becomes of it in the body where it lies.
    fn ends_of(&mut self, held: &Held<'f>) {
        let code = &self.program.bodies[held.body];
        if held.local == 0 {
            let why = format!("{} hands it back", short(code.facts.item));
            return self.goes_out(why, held.holds, held.within.clone(), held);
        }
        let mut around = self.around(held);
        if self.bound.is_over() {
            return;
        }
        // Where it was looked at on each way, nobody has to ask what the function says of it besides.
        if !self.passes_by(held, &around.sure, around.polled) {
            let goes = &mut around.goes;
            goes.retain(|(_, goes)| !matches!(goes, Goes::Out(_, As::Says, _)));
        }
        let goes: BTreeSet<Spot> = around.goes.iter().map(|(spot, _)| *spot).collect();
        let sure = goes.union(&around.sure).copied().collect();
        // A look decides only where the answer goes nowhere behind it, and what is not known only without a look.
        for (spot, why) in &around.looks {
            if self.ends_at(held, *spot, &goes, around.polled) {
                self.ends.push(Ends::Looked(why.clone()));
            }
        }
        for (spot, why) in &around.perhaps {
            if self.ends_at(held, *spot, &sure, around.polled) {
                self.ends.push(Ends::Open(why.clone()));
            }
        }
        if self.passes_by(held, &around.stops, around.polled) {
            let from = self.start_of(held);
            self.ends.push(Ends::Is(
                Fate::Lost,
                match around.stops.is_empty() {
                    true => format!("nothing looks at it at {from}"),
                    false => format!("a way from {from} looks at it nowhere"),
                },
            ));
        }
        for (_, goes) in around.goes {
            match goes {
                Goes::On(next, spot) => self.todo.push(Held {
                    body: held.body,
                    local: next.local,
                    within: next.within,
                    holds: next.holds,
                    put: Some(spot),
                    given: held.given.clone(),
                }),
                Goes::Into(given, spot) => {
                    self.goes_into(given, spot, held.given.clone())
                }
                Goes::Out(why, holds, within) => self.goes_out(why, holds, within, held),
                Goes::Lost(why) => self.ends.push(Ends::Is(Fate::Lost, why)),
                Goes::Used(why) => self.ends.push(Ends::Looked(why)),
                Goes::Open(why) => self.ends.push(Ends::Open(why)),
            }
        }
    }

    fn start_of(&self, held: &Held) -> String {
        match held.put {
            Some(put) => self.program.told(put),
            None => {
                let item = self.program.bodies[held.body].facts.item;
                format!("the start of {}", short(item))
            }
        }
    }

    /// Follows it into a function, and out again where that hands it back.
    fn goes_into(&mut self, given: Given<'f>, spot: Spot, from: Option<Given<'f>>) {
        let callers = self.callers.entry(given.clone()).or_default();
        callers.insert((spot, from.clone()));
        let outs = self.outs.get(&given).cloned().unwrap_or_default();
        for (holds, within) in outs {
            self.comes_back(holds, within, spot, from.clone());
        }
        self.todo.push(Held::of(given));
    }

    /// What goes to the caller goes on at each call by which the walk came in; where it began in this function, it is
    /// handed on.
    fn goes_out(&mut self, why: String, holds: As, within: Vec<In<'f>>, held: &Held<'f>) {
        let Some(given) = held.given.clone() else {
            let code = &self.program.bodies[held.body].facts;
            self.ends.push(match holds {
                As::Answer if code.kind == Kind::Closure => Ends::Open(format!(
                    "the closure behind {} hands it back",
                    self.start_of(held)
                )),
                As::Answer => Ends::Is(Fate::HandedOn, why),
                As::Borrow | As::Says => Ends::Looked(why),
            });
            return;
        };
        let outs = self.outs.entry(given.clone()).or_default();
        if !outs.insert((holds, within.clone())) {
            return;
        }
        let callers = self.callers.get(&given).cloned().unwrap_or_default();
        for (spot, from) in callers {
            self.comes_back(holds, within.clone(), spot, from);
        }
    }

    fn comes_back(
        &mut self,
        holds: As,
        within: Vec<In<'f>>,
        spot: Spot,
        from: Option<Given<'f>>,
    ) {
        let Some(call) = self.program.call(spot) else {
            return;
        };
        let at = self.program.told(spot);
        match self.program.goes_to(spot.body, &call.result, within) {
            To::Local(local, within) => self.todo.push(Held {
                body: spot.body,
                local,
                within,
                holds,
                put: Some(spot),
                given: from,
            }),
            To::Stays => self.ends.push(Ends::Looked(format!("kept at {at}"))),
            To::Untold => self.ends.push(Ends::Open(format!(
                "kept at {at}, in something that is not followed"
            ))),
        }
    }

    /// Whether a way from where it is put comes to the end of the function, or to where another value is put in its place,
    /// past all these `looks`. While it is `polled` it is asked for again until it is there.
    fn passes_by(&self, held: &Held<'f>, looks: &BTreeSet<Spot>, polled: bool) -> bool {
        let code = &self.program.bodies[held.body];
        let from = match held.put {
            None => vec![0],
            Some(put) => {
                let mut behind = looks.range((Excluded(put), Unbounded));
                if behind.next().is_some_and(|look| look.block == put.block) {
                    return false;
                }
                if code.ends_in(put.block) {
                    return true;
                }
                code.next(put.block)
            }
        };
        let stops = looks.iter().map(|look| look.block).collect();
        let reached = code.reached(&from, &stops);
        let puts = match polled {
            true => BTreeSet::new(),
            false => {
                let puts = self.put_again(held.body, &held.lies());
                puts.iter().map(|put| put.block).collect()
            }
        };
        let mut passed =
            (0..reached.len()).filter(|one| reached[*one] && !stops.contains(one));
        passed.any(|block| puts.contains(&block) || code.ends_in(block))
    }

    /// Where something else is put in its place.
    fn put_again(&self, body: usize, lies: &Lies<'f>) -> BTreeSet<Spot> {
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

    /// Whether a way comes from where it is put to the look at `spot` and ends behind that, and comes to none of `others` on
    /// it.
    fn ends_at(
        &self,
        held: &Held<'f>,
        spot: Spot,
        others: &BTreeSet<Spot>,
        polled: bool,
    ) -> bool {
        let start = Spot { at: 0, ..spot };
        let clear = |from| {
            let mut between = others.range((from, Excluded(spot)));
            between.next().is_none()
        };
        let comes = match held.put {
            Some(put) if put.block == spot.block && put < spot => clear(Excluded(put)),
            put => {
                let code = &self.program.bodies[held.body];
                let from = put.map_or_else(|| vec![0], |put| code.next(put.block));
                let stops = others.iter().map(|one| one.block).collect();
                code.reached(&from, &stops)[spot.block] && clear(Included(start))
            }
        };
        let behind = Held {
            put: Some(spot),
            ..held.clone()
        };
        comes && self.passes_by(&behind, others, polled)
    }
}

impl Code<'_> {
    /// Whether a block ends with the function.
    fn ends_in(&self, block: usize) -> bool {
        matches!(self.blocks()[block].end, End::Return)
    }
}
