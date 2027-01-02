//! What becomes of an answer that may be a failure, followed forwards and into our own functions.

use crate::{
    bound::Left,
    facts::{
        Call,
        End,
        Kind,
        Makes,
        Step,
    },
    names::{
        Keeps,
        fits,
        is_language,
        short,
    },
    program::{
        By,
        Code,
        Program,
        Spot,
    },
    truth::Ways,
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    ops::Bound::{
        Excluded,
        Included,
    },
};

/// What is asked of an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Fate {
    /// Its failure is dropped or turned into something else.
    Lost,
    /// It goes to the caller.
    HandedOn,
}

/// What one use does with it.
enum Ends {
    Is(Fate, String),
    /// It is used up there.
    Used(String),
    /// It is looked at, and stays where it is.
    Looked(String),
    /// Something that is not known has a borrow of it, and it stays where it is.
    Perhaps(String),
    Open(String),
    /// It goes on there.
    On(Held),
    /// It goes into a function of ours, by the call at this spot.
    Into(Given, Spot),
    /// Whoever called this function has it.
    Out(String),
    /// Nothing that matters.
    Passed,
}

/// Where an answer lies.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Held {
    body: usize,
    local: usize,
    /// Where it is put there; none for what the body is given.
    put: Option<Spot>,
    /// Whether it is a borrow: another may still do something with the answer itself.
    lent: bool,
    /// What the walk came into this body by; none where it began in it.
    given: Option<Given>,
}

/// An argument of a function of ours that holds an answer or a borrow of it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Given {
    body: usize,
    local: usize,
    lent: bool,
}

/// A walk from one place where an answer lies, which looks at a function once for each argument.
struct Walk<'w, 'f> {
    program: &'w Program<'f>,
    bound: &'w Left,
    todo: Vec<Held>,
    /// The calls that lead into a function, each with what the walk came into the caller by.
    callers: BTreeMap<Given, BTreeSet<(Spot, Option<Given>)>>,
    /// The functions that hand back what they are given.
    outs: BTreeSet<Given>,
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
        if !call.result.steps.is_empty() {
            let why = format!("kept at {}", self.told(spot));
            return Ways::no(move || why.clone());
        }
        if !self.bodies[spot.body].locals()[call.result.local].tells {
            return Ways::no(|| "its answer tells of no failure".to_owned());
        }
        let first = Held {
            body: spot.body,
            local: call.result.local,
            put: Some(spot),
            lent: false,
            given: None,
        };
        let mut all = Ways::default();
        for end in Walk::new(self, bound).ends_from(first) {
            all.add(match end {
                Ends::Is(fate, why) if fate == asked => Ways::yes(move || why.clone()),
                Ends::Is(_, why) | Ends::Used(why) | Ends::Looked(why) => {
                    Ways::no(move || why.clone())
                }
                Ends::Open(why) | Ends::Perhaps(why) => Ways::open(move || why.clone()),
                Ends::On(_) | Ends::Into(..) | Ends::Out(_) | Ends::Passed => continue,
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
            outs: BTreeSet::new(),
            ends: Vec::new(),
        }
    }

    /// All that becomes of it from `first` on. Where that is a borrow, the walk ends where the answer itself comes out of
    /// it again.
    fn ends_from(mut self, first: Held) -> Vec<Ends> {
        let is_lent = first.lent;
        let mut seen = BTreeSet::new();
        self.todo.push(first);
        while let Some(held) = self.todo.pop() {
            if !seen.insert(held.clone()) {
                continue;
            }
            self.bound
                .take(1 + self.program.bodies[held.body].blocks().len() / 64);
            if self.bound.is_over() {
                self.ends.push(Ends::Open(Left::WHY.to_owned()));
                break;
            }
            for end in self.ends_of(&held) {
                match end {
                    Ends::On(next) if next.lent == is_lent => self.todo.push(next),
                    Ends::Into(given, spot) => self.goes_into(given, spot, held.given),
                    Ends::Out(why) => self.goes_out(why, held.given),
                    Ends::Passed => {}
                    end => self.ends.push(end),
                }
            }
        }
        self.ends
    }

    /// Follows it into a function, and out again where that hands it back.
    fn goes_into(&mut self, given: Given, spot: Spot, from: Option<Given>) {
        self.callers.entry(given).or_default().insert((spot, from));
        self.todo.push(Held {
            body: given.body,
            local: given.local,
            put: None,
            lent: given.lent,
            given: Some(given),
        });
        if self.outs.contains(&given) {
            self.comes_back(given, spot, from);
        }
    }

    /// What goes to the caller goes on at each call by which the walk came in; where it began in this function, it is
    /// handed on.
    fn goes_out(&mut self, why: String, given: Option<Given>) {
        let Some(given) = given else {
            self.ends.push(Ends::Is(Fate::HandedOn, why));
            return;
        };
        if !self.outs.insert(given) {
            return;
        }
        let callers = self.callers.get(&given).cloned().unwrap_or_default();
        for (spot, from) in callers {
            self.comes_back(given, spot, from);
        }
    }

    fn comes_back(&mut self, by: Given, spot: Spot, from: Option<Given>) {
        match self.program.call(spot) {
            Some(call) if call.result.steps.is_empty() => self.todo.push(Held {
                body: spot.body,
                local: call.result.local,
                put: Some(spot),
                lent: by.lent,
                given: from,
            }),
            _ => self
                .ends
                .push(Ends::Used(format!("kept at {}", self.program.told(spot)))),
        }
    }

    /// What becomes of it in the body where it lies.
    fn ends_of(&self, held: &Held) -> Vec<Ends> {
        let code = &self.program.bodies[held.body];
        let from = || match held.put {
            Some(put) => self.program.told(put),
            None => format!("the start of {}", short(code.facts.item)),
        };
        if held.local == 0 {
            return vec![match code.facts.kind {
                Kind::Closure => {
                    Ends::Open(format!("the closure behind {} hands it back", from()))
                }
                _ => Ends::Out(format!("{} hands it back", short(code.facts.item))),
            }];
        }
        let mut ends = Vec::new();
        // Where the answer itself goes on, and where it is only looked at.
        let mut goes = BTreeSet::new();
        let mut looks = Vec::new();
        let mut is_polled = false;
        for used in code.uses(held.local) {
            let spot = Spot {
                body: held.body,
                block: used.block,
                at: used.at,
            };
            let end = self.end_of_use(held, spot, used.by, &used.place(code).steps);
            let all = match end {
                Ends::On(next) if next.lent && !held.lent => self.looked_at(held, next),
                end => vec![end],
            };
            for end in all {
                match end {
                    Ends::Passed => is_polled = true,
                    // What nobody does with a borrow says nothing of the answer.
                    Ends::Is(Fate::Lost, _) if held.lent => {}
                    end if held.lent => ends.push(end),
                    end @ (Ends::Looked(_) | Ends::Perhaps(_)) => looks.push((spot, end)),
                    end => {
                        goes.insert(spot);
                        ends.push(end);
                    }
                }
            }
        }
        if held.lent {
            return ends;
        }
        let mut all = goes.clone();
        all.extend(looks.iter().map(|(spot, _)| *spot));
        // A look decides only where the answer goes nowhere behind it.
        let last = looks.into_iter();
        ends.extend(
            last.filter(|(spot, _)| code.ends_at(held, *spot, &goes, is_polled))
                .map(|(_, end)| end),
        );
        if all.is_empty() {
            let why = format!("nothing looks at it at {}", from());
            ends.push(Ends::Is(Fate::Lost, why));
        } else if code.passes_by(held, &all, is_polled) {
            let why = format!("a way from {} looks at it nowhere", from());
            ends.push(Ends::Is(Fate::Lost, why));
        }
        ends
    }

    /// What is done with `borrow`, which is one of the answer that `held` holds.
    fn looked_at(&self, held: &Held, borrow: Held) -> Vec<Ends> {
        let borrow = Held {
            given: None,
            ..borrow
        };
        let ends = Walk::new(self.program, self.bound).ends_from(borrow);
        let ends = ends.into_iter().map(|end| match end {
            Ends::On(next) if next.given.is_none() => Ends::On(Held {
                given: held.given,
                ..next
            }),
            Ends::On(next) => {
                let code = &self.program.bodies[next.body].facts;
                Ends::Open(format!("{} waits for it", short(code.item)))
            }
            Ends::Is(Fate::HandedOn, why) => Ends::Out(why),
            Ends::Used(why) => Ends::Looked(why),
            Ends::Open(why) => Ends::Perhaps(why),
            end => end,
        });
        ends.collect()
    }

    fn end_of_use(&self, held: &Held, spot: Spot, by: By, steps: &[Step<&str>]) -> Ends {
        let at = self.program.told(spot);
        let code = &self.program.bodies[spot.body];
        // What an `.await` waits for lies in `Ready`.
        let waited = matches!(steps, [Step::Variant("Ready"), Step::Field(_)]);
        if !waited && steps.iter().any(|step| *step != Step::Behind) {
            return Ends::Looked(format!("looked at, {at}"));
        }
        let block = &code.blocks()[spot.block];
        let into = |local, lent| {
            Ends::On(Held {
                local,
                put: Some(spot),
                lent,
                ..held.clone()
            })
        };
        match (by, &block.end) {
            (By::Value(_), _) => {
                let write = &block.writes[spot.at];
                match &write.makes {
                    Makes::Same if write.to.steps.is_empty() => {
                        into(write.to.local, held.lent && !waited)
                    }
                    Makes::Borrow if write.to.steps.is_empty() => {
                        into(write.to.local, true)
                    }
                    Makes::VariantOf(of) if fits("Poll", of) => Ends::Passed,
                    Makes::Closure(_) => Ends::Open(format!("a closure takes it, {at}")),
                    Makes::VariantOf(_) | Makes::Computed => {
                        Ends::Looked(format!("looked at, {at}"))
                    }
                    _ => Ends::Used(format!("looked at, {at}")),
                }
            }
            (By::Arg(arg), End::Call(call)) => self.given_to(held, spot, arg, call),
            (By::Arg(_) | By::Switch, _) => Ends::Looked(format!("looked at, {at}")),
        }
    }

    /// What becomes of it in the call at `spot`, which is given it as its argument `arg`.
    fn given_to(&self, held: &Held, spot: Spot, arg: usize, call: &Call<&str>) -> Ends {
        let code = &self.program.bodies[spot.body];
        let (name, at) = (short(call.to), self.program.told(spot));
        let answer = || match call.result.steps.is_empty() {
            true => Ends::On(Held {
                local: call.result.local,
                put: Some(spot),
                ..held.clone()
            }),
            false => Ends::Used(format!("kept at {at}")),
        };
        match (Keeps::of(call), arg) {
            (Keeps::Lost, 0) => {
                Ends::Is(Fate::Lost, format!("{name} drops its failure, {at}"))
            }
            // What stands in for a failure is the answer then.
            (Keeps::Lost | Keeps::Both, _) | (Keeps::All, 0) => answer(),
            (Keeps::Said, _) => {
                let result = &call.result;
                let looks = result.local == 0
                    || !result.steps.is_empty()
                    || !code.uses(result.local).is_empty();
                match looks {
                    true => Ends::Used(format!("{name} is asked of it, {at}")),
                    false => Ends::Is(
                        Fate::Lost,
                        format!("nothing looks at what {name} says, {at}"),
                    ),
                }
            }
            (Keeps::Handed, _) if code.is_closure() => {
                Ends::Open(format!("a `?` hands it to whoever runs the closure, {at}"))
            }
            (Keeps::Handed, _) => Ends::Out(format!("a `?` hands it on, {at}")),
            (Keeps::Decided, _) => {
                Ends::Open(format!("{name} runs a closure that decides, {at}"))
            }
            (Keeps::Used, _) => Ends::Used(format!("given to {name}, {at}")),
            (Keeps::All | Keeps::Untold, _) => self.runs_with(held, spot, arg, call),
        }
    }

    /// The same of a function that no rule is about.
    fn runs_with(&self, held: &Held, spot: Spot, arg: usize, call: &Call<&str>) -> Ends {
        let (name, at) = (short(call.to), self.program.told(spot));
        if call.dynamic {
            return Ends::Open(format!("{name} is a trait's function, {at}"));
        }
        let body = self.program.body(spot.body, call.real);
        match body.filter(|body| !self.program.bodies[*body].is_closure()) {
            Some(body) => Ends::Into(
                Given {
                    body,
                    local: arg + 1,
                    lent: held.lent,
                },
                spot,
            ),
            None if is_language(call.real) => Ends::Open(format!(
                "{name} has it, and no rule tells what that does with a failure, {at}"
            )),
            None => Ends::Open(format!("{name} has it, whose code is not told, {at}")),
        }
    }
}

impl Code<'_> {
    /// Whether a way from where it is put comes to the end of the function, or to where another value is put in its place,
    /// past all these looks. While it is `polled` it is asked for again until it is there.
    fn passes_by(&self, held: &Held, looks: &BTreeSet<Spot>, polled: bool) -> bool {
        let stops: BTreeSet<usize> = looks.iter().map(|look| look.block).collect();
        let from = match held.put {
            None => vec![0],
            Some(put) if looks.range(put..).any(|look| look.block == put.block) => {
                return false;
            }
            Some(put) => self.next(put.block).into_iter().collect(),
        };
        let reached = self.reached(&from, &stops);
        let mut passed =
            (0..reached.len()).filter(|one| reached[*one] && !stops.contains(one));
        let puts = self.given_at(held.local).iter().filter(|_| !polled);
        let puts: BTreeSet<usize> = puts.map(|(block, _)| *block).collect();
        passed.any(|block| {
            puts.contains(&block) || matches!(self.blocks()[block].end, End::Return)
        })
    }

    /// Whether a way comes from where it is put to the look at `spot` and ends behind that, and the answer `goes` on
    /// nowhere on it.
    fn ends_at(
        &self,
        held: &Held,
        spot: Spot,
        goes: &BTreeSet<Spot>,
        polled: bool,
    ) -> bool {
        let start = Spot { at: 0, ..spot };
        let clear = |from| {
            let mut between = goes.range((from, Excluded(spot)));
            between.next().is_none()
        };
        let comes = match held.put {
            Some(put) if put.block == spot.block && put < spot => clear(Excluded(put)),
            put => {
                let from = put.map_or_else(|| vec![0], |put| self.next(put.block));
                let stops = goes.iter().map(|one| one.block).collect();
                self.reached(&from, &stops)[spot.block] && clear(Included(start))
            }
        };
        let behind = Held {
            put: Some(spot),
            ..held.clone()
        };
        comes && self.passes_by(&behind, goes, polled)
    }
}
