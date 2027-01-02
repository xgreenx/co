//! What becomes of an answer that may be a failure, followed forwards and into our own functions.

use crate::{
    facts::{
        End,
        Kind,
        Makes,
        Step,
    },
    names::{
        Keeps,
        fits,
        short,
    },
    program::{
        By,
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
    /// It lies in this local of this body then.
    On(usize, usize),
    /// Nothing that matters.
    Passed,
}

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
        let mut todo = vec![(spot.body, call.result.local, self.told(spot))];
        while let Some((body, local, from)) = todo.pop() {
            if !seen.insert((body, local)) {
                continue;
            }
            let code = &self.bodies[body];
            if local == 0 {
                let end = match code.facts.kind {
                    Kind::Closure => {
                        Ends::Open(format!("the closure behind {from} hands it back"))
                    }
                    _ => Ends::Is(
                        Fate::HandedOn,
                        format!("{} hands it back", short(code.facts.item)),
                    ),
                };
                all.add(self.ended(end, asked));
                continue;
            }
            let mut any = false;
            for used in code.uses(local) {
                let spot = Spot {
                    body,
                    block: used.block,
                    at: used.at,
                };
                match self.end_of_use(spot, used.by, &used.place(code).steps) {
                    Ends::On(body, local) => {
                        any = true;
                        todo.push((body, local, self.told(spot)));
                    }
                    Ends::Passed => {}
                    end => {
                        any = true;
                        all.add(self.ended(end, asked));
                    }
                }
            }
            if !any {
                let end = Ends::Is(Fate::Lost, format!("nothing looks at it at {from}"));
                all.add(self.ended(end, asked));
            }
        }
        all
    }

    fn ended<'w>(&'w self, end: Ends, asked: Fate) -> Ways<'w, 'f> {
        match end {
            Ends::Is(fate, why) if fate == asked => Ways::yes(move || why.clone()),
            Ends::Is(_, why) | Ends::Used(why) => Ways::no(move || why.clone()),
            Ends::Open(why) => Ways::open(move || why.clone()),
            Ends::On(..) | Ends::Passed => Ways::default(),
        }
    }

    fn end_of_use(&self, spot: Spot, by: By, steps: &[Step<&str>]) -> Ends {
        let at = self.told(spot);
        let code = &self.bodies[spot.body];
        // What an `.await` waits for lies in `Ready`.
        let waited = matches!(steps, [Step::Variant("Ready"), Step::Field(_)]);
        if !waited && steps.iter().any(|step| *step != Step::Behind) {
            return Ends::Used(format!("looked at, {at}"));
        }
        let block = &code.blocks()[spot.block];
        match (by, &block.end) {
            (By::Value(_), _) => {
                let write = &block.writes[spot.at];
                match &write.makes {
                    Makes::Same | Makes::Borrow if write.to.steps.is_empty() => {
                        Ends::On(spot.body, write.to.local)
                    }
                    Makes::VariantOf(of) if fits("Poll", of) => Ends::Passed,
                    // What is needed behind an `.await` lies in the future itself.
                    _ if code.facts.kind == Kind::Async => {
                        Ends::Open(format!("an async function keeps it, {at}"))
                    }
                    _ => Ends::Used(format!("looked at, {at}")),
                }
            }
            (By::Arg(arg), End::Call(call)) => {
                let name = short(call.to);
                if let Keeps::Lost = Keeps::of(call.to) {
                    return Ends::Is(
                        Fate::Lost,
                        format!("{name} drops its failure, {at}"),
                    );
                }
                if let Keeps::Said = Keeps::of(call.to) {
                    let result = &call.result;
                    let looks = result.local == 0
                        || !result.steps.is_empty()
                        || !code.uses(result.local).is_empty();
                    return match looks {
                        true => Ends::Used(format!("{name} is asked of it, {at}")),
                        false => Ends::Is(
                            Fate::Lost,
                            format!("nothing looks at what {name} says, {at}"),
                        ),
                    };
                }
                if let Keeps::Handed = Keeps::of(call.to) {
                    return match code.is_closure() {
                        true => Ends::Open(format!(
                            "a `?` hands it to whoever runs the closure, {at}"
                        )),
                        false => {
                            Ends::Is(Fate::HandedOn, format!("a `?` hands it on, {at}"))
                        }
                    };
                }
                if let Keeps::All = Keeps::of(call.to)
                    && arg == 0
                    && call.result.steps.is_empty()
                {
                    return Ends::On(spot.body, call.result.local);
                }
                match self.body(spot.body, call.real) {
                    _ if call.dynamic => {
                        Ends::Open(format!("{name} is a trait's function, {at}"))
                    }
                    Some(body) if !self.bodies[body].is_closure() => {
                        Ends::On(body, arg + 1)
                    }
                    _ => Ends::Used(format!("given to {name}, {at}")),
                }
            }
            (By::Arg(_) | By::Switch, _) => Ends::Used(format!("looked at, {at}")),
        }
    }
}
