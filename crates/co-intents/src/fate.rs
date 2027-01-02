//! What becomes of an answer that may be a failure, followed forwards and into our own functions.

use crate::{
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
use std::collections::BTreeSet;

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
    Used(String),
    Open(String),
    /// It goes on there.
    On(Held),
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
    /// The calls by which the walk came into this body, the last one behind the others.
    calls: Vec<Spot>,
}

/// How many functions an answer is followed into.
const DEEP: usize = 20;

impl<'f> Program<'f> {
    /// Whether the answer of the call at `spot` has this end, on each of its ways.
    pub(crate) fn fate<'w>(&'w self, spot: Spot, asked: Fate) -> Ways<'w, 'f> {
        let Some(call) = self.call(spot) else {
            return Ways::open(|| "its answer is not told".to_owned());
        };
        if !call.result.steps.is_empty() {
            return self.ended(Ends::Used(format!("kept at {}", self.told(spot))), asked);
        }
        if !self.bodies[spot.body].locals()[call.result.local].tells {
            return Ways::no(|| "its answer tells of no failure".to_owned());
        }
        let mut all = Ways::default();
        let mut seen = BTreeSet::new();
        let mut todo = vec![Held {
            body: spot.body,
            local: call.result.local,
            put: Some(spot),
            lent: false,
            calls: Vec::new(),
        }];
        while let Some(held) = todo.pop() {
            if !seen.insert(held.clone()) {
                continue;
            }
            for end in self.ends_of(&held) {
                match self.goes_out(end, &held) {
                    Ends::On(next) => todo.push(next),
                    end => {
                        all.add(self.ended(end, asked));
                    }
                }
            }
        }
        all
    }

    /// What becomes of it in the body where it lies.
    fn ends_of(&self, held: &Held) -> Vec<Ends> {
        let code = &self.bodies[held.body];
        let from = || match held.put {
            Some(put) => self.told(put),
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
        let mut looks = BTreeSet::new();
        let mut is_polled = false;
        for used in code.uses(held.local) {
            let spot = Spot {
                body: held.body,
                block: used.block,
                at: used.at,
            };
            match self.end_of_use(held, spot, used.by, &used.place(code).steps) {
                Ends::Passed => is_polled = true,
                end => {
                    looks.insert(spot);
                    ends.push(end);
                }
            }
        }
        if looks.is_empty() {
            let why = format!("nothing looks at it at {}", from());
            ends.push(Ends::Is(Fate::Lost, why));
        } else if !held.lent && code.passes_by(held, &looks, is_polled) {
            let why = format!("a way from {} looks at it nowhere", from());
            ends.push(Ends::Is(Fate::Lost, why));
        }
        ends
    }

    /// What goes to the caller goes on at the call by which the walk came in; where it began in this function, it is handed
    /// on.
    fn goes_out(&self, end: Ends, held: &Held) -> Ends {
        let Ends::Out(why) = end else {
            return end;
        };
        let Some((spot, calls)) = held.calls.split_last() else {
            return Ends::Is(Fate::HandedOn, why);
        };
        match self.call(*spot) {
            Some(call) if call.result.steps.is_empty() => Ends::On(Held {
                body: spot.body,
                local: call.result.local,
                put: Some(*spot),
                lent: held.lent,
                calls: calls.to_vec(),
            }),
            _ => Ends::Used(format!("kept at {}", self.told(*spot))),
        }
    }

    fn ended<'w>(&'w self, end: Ends, asked: Fate) -> Ways<'w, 'f> {
        match end {
            Ends::Is(fate, why) if fate == asked => Ways::yes(move || why.clone()),
            Ends::Is(_, why) | Ends::Used(why) => Ways::no(move || why.clone()),
            Ends::Open(why) => Ways::open(move || why.clone()),
            Ends::On(_) | Ends::Out(_) | Ends::Passed => Ways::default(),
        }
    }

    fn end_of_use(&self, held: &Held, spot: Spot, by: By, steps: &[Step<&str>]) -> Ends {
        let at = self.told(spot);
        let code = &self.bodies[spot.body];
        // What an `.await` waits for lies in `Ready`.
        let waited = matches!(steps, [Step::Variant("Ready"), Step::Field(_)]);
        if !waited && steps.iter().any(|step| *step != Step::Behind) {
            return Ends::Used(format!("looked at, {at}"));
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
                    _ => Ends::Used(format!("looked at, {at}")),
                }
            }
            (By::Arg(arg), End::Call(call)) => {
                let name = short(call.to);
                let answer = || match call.result.steps.is_empty() {
                    true => into(call.result.local, held.lent),
                    false => Ends::Used(format!("kept at {at}")),
                };
                match (Keeps::of(call.to), arg) {
                    (Keeps::Lost, 0) => {
                        Ends::Is(Fate::Lost, format!("{name} drops its failure, {at}"))
                    }
                    // What stands in for a failure is the answer then.
                    (Keeps::Lost, _) | (Keeps::All, 0) => answer(),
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
                    (Keeps::Handed, _) if code.is_closure() => Ends::Open(format!(
                        "a `?` hands it to whoever runs the closure, {at}"
                    )),
                    (Keeps::Handed, _) => Ends::Out(format!("a `?` hands it on, {at}")),
                    (Keeps::Decided, _) => {
                        Ends::Open(format!("{name} runs a closure that decides, {at}"))
                    }
                    (Keeps::All | Keeps::Untold, _) => {
                        self.given_to(held, spot, arg, call)
                    }
                }
            }
            (By::Arg(_) | By::Switch, _) => Ends::Used(format!("looked at, {at}")),
        }
    }

    /// What becomes of it in a function that no rule is about, which is given it as its argument `arg`.
    fn given_to(&self, held: &Held, spot: Spot, arg: usize, call: &Call<&str>) -> Ends {
        let (name, at) = (short(call.to), self.told(spot));
        if call.dynamic {
            return Ends::Open(format!("{name} is a trait's function, {at}"));
        }
        let body = self.body(spot.body, call.real);
        match body.filter(|body| !self.bodies[*body].is_closure()) {
            Some(_) if held.calls.contains(&spot) || held.calls.len() == DEEP => {
                Ends::Open(format!("{name} is not followed again, {at}"))
            }
            Some(body) => Ends::On(Held {
                body,
                local: arg + 1,
                put: None,
                lent: held.lent,
                calls: [held.calls.as_slice(), &[spot]].concat(),
            }),
            None if is_language(call.real) => {
                Ends::Used(format!("given to {name}, {at}"))
            }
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
}
