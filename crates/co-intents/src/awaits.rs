//! Where async code waits for a future, and which call or block made that one.
//!
//! An `.await` asks the future until it answers. What the future does in between is all that runs there, so the whole of it
//! counts as one call of its code, which comes back once the answer is there. A future that is asked in another way, such as
//! by `select!`, by hand or by who was handed it, is not followed.

use crate::{
    above::Up,
    facts::{
        Call,
        End,
        Kind,
        Makes,
        Place,
        Step,
        Value,
    },
    names::{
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
};
use std::rc::Rc;

/// An `.await`.
pub(crate) struct Wait {
    /// The block whose call asks the future.
    pub(crate) poll: usize,
    /// The way that the code takes to ask again: from a block to the next.
    pub(crate) again: (usize, usize),
    /// Where the future was made, by block and place there, if that one comes to this `.await` and nowhere else.
    made: Option<(usize, usize)>,
}

/// A future of ours that an `.await` runs to its end.
pub(crate) struct Waited {
    /// The body with its steps.
    pub(crate) body: usize,
    /// The call or the write that made it, where that is followed.
    pub(crate) made: Option<Spot>,
}

/// A place as the answer of a future.
trait Answer {
    /// Whether it is what lies in the `Poll::Ready` that a future answered.
    fn is_ready(&self) -> bool;
}

impl Answer for Place<&str> {
    fn is_ready(&self) -> bool {
        matches!(self.steps.as_slice(), [Step::Variant("Ready"), Step::Field(path)]
            if fits("Poll::Ready::0", path))
    }
}

/// What the language calls between two questions of an `.await`.
const BETWEEN: [&str; 2] = ["Pin::new_unchecked", "future::get_context"];

impl<'f> Code<'f> {
    fn wait_at(&self, block: usize) -> Option<&Wait> {
        self.waits().iter().find(|wait| wait.poll == block)
    }

    /// Where it waits; `waits` keeps that.
    pub(crate) fn all_waits(&self) -> Vec<Wait> {
        match self.facts.kind {
            Kind::Async => self.calls().filter_map(|at| self.wait(at)).collect(),
            Kind::Function | Kind::Closure | Kind::Constant => Vec::new(),
        }
    }

    fn wait(&self, (poll, call): (usize, &Call<&'f str>)) -> Option<Wait> {
        if !fits("Future::poll", call.to) || !call.result.steps.is_empty() {
            return None;
        }
        let answer = call.result.local;
        let numbers = self.uses(answer).iter().filter_map(|used| {
            let write = self.blocks()[used.block].writes.get(used.at)?;
            matches!(write.makes, Makes::VariantOf(_)).then_some(&write.to)
        });
        let numbers: Vec<_> = numbers.collect();
        let [number] = numbers.as_slice() else {
            return None;
        };
        let ([_], [_], [asked], []) = (
            self.given_at(answer),
            self.given_at(number.local),
            self.uses(number.local),
            number.steps.as_slice(),
        ) else {
            return None;
        };
        let End::Switch { values, other, .. } = &self.blocks()[asked.block].end else {
            return None;
        };
        // `Ready` is the first case of `Poll`, `Pending` the second.
        let [ready, pending] = ["0", "1"].map(|number| {
            let named = values.iter().find(|(one, _)| *one == number);
            named.map_or(*other, |(_, to)| *to)
        });
        (ready != pending && self.asks_again(pending, poll, answer)).then(|| Wait {
            poll,
            again: (asked.block, pending),
            made: self.made_for(call),
        })
    }

    /// Whether the way from `block` on does nothing but to ask for the `answer` again at `poll`.
    fn asks_again(&self, mut block: usize, poll: usize, answer: usize) -> bool {
        for _ in self.blocks() {
            let one = &self.blocks()[block];
            // The context is given anew each time.
            let own = |local: usize| {
                local > self.facts.args && self.locals()[local].name.is_some()
            };
            if block != poll && one.writes.iter().any(|write| own(write.to.local)) {
                return false;
            }
            block = match &one.end {
                _ if block == poll => return true,
                End::Go(next) => *next,
                // No answer lies there, so nothing ends with it.
                End::Drop { of, runs, next, .. }
                    if of.local == answer || runs.is_empty() =>
                {
                    *next
                }
                End::Call(call) if BETWEEN.iter().any(|name| fits(name, call.to)) => {
                    let Some(next) = call.next else { return false };
                    next
                }
                End::Call(_)
                | End::Drop { .. }
                | End::Switch { .. }
                | End::Return
                | End::Dead => return false,
            };
        }
        false
    }

    /// Where the future was made that a call asks, if each local on its way there is given once and used once.
    fn made_for(&self, call: &Call<&'f str>) -> Option<(usize, usize)> {
        let mut value = call.args.first()?;
        // So each local is come by once at most.
        for _ in self.locals() {
            let Value::Place(place) = value else {
                return None;
            };
            let (&[(block, at)], [_], [] | [Step::Behind]) = (
                self.given_at(place.local),
                self.uses(place.local),
                place.steps.as_slice(),
            ) else {
                return None;
            };
            let one = &self.blocks()[block];
            value = match (one.writes.get(at), &one.end) {
                (Some(write), _) if write.to.steps.is_empty() => {
                    match (&write.makes, write.of.as_slice()) {
                        (Makes::Closure(_), _) => return Some((block, at)),
                        (Makes::Same | Makes::Borrow, [value]) => value,
                        _ => return None,
                    }
                }
                (None, End::Call(call)) if call.result.steps.is_empty() => {
                    match call.hands_on() {
                        true => call.args.first()?,
                        false => return Some((block, at)),
                    }
                }
                _ => return None,
            };
        }
        None
    }

    /// The locals into which the answer is put that the future gave which was made at this place, or is asked there; none
    /// where no `.await` of it is followed.
    pub(crate) fn answers_of(&self, block: usize) -> Option<Vec<usize>> {
        let end = (block, self.blocks()[block].writes.len());
        let mut waits = self.waits().iter();
        let wait = waits.find(|wait| wait.poll == block || wait.made == Some(end))?;
        let End::Call(call) = &self.blocks()[wait.poll].end else {
            return None;
        };
        let used = self.uses(call.result.local).iter();
        let puts = used.filter(|used| {
            matches!(used.by, By::Value(_)) && used.place(self).is_ready()
        });
        let puts = puts.filter_map(|used| {
            let write = &self.blocks()[used.block].writes[used.at];
            (write.makes == Makes::Same && write.to.steps.is_empty())
                .then_some(write.to.local)
        });
        Some(puts.collect())
    }

    /// The block that asks for the answer which a place reads, where that is an `.await`.
    pub(crate) fn asked_by(&self, place: &Place<&'f str>) -> Option<usize> {
        let [(block, _)] = self.given_at(place.local) else {
            return None;
        };
        (place.is_ready() && self.wait_at(*block).is_some()).then_some(*block)
    }

    /// How many writes at the end of a block put the answer of async code into the `Poll::Ready` in which whoever asks gets
    /// it.
    pub(crate) fn wraps(&self, block: usize) -> usize {
        let one = &self.blocks()[block];
        let of_async = self.facts.kind == Kind::Async && matches!(one.end, End::Return);
        let wraps = of_async
            && one.writes.last().is_some_and(|write| {
                matches!(&write.makes, Makes::Made(path) if fits("Poll::Ready", path))
                    && write.to.local == 0
            });
        if wraps { 2 } else { 0 }
    }
}

/// What the language does with a future on its way to an `.await`.
pub(crate) trait HandsOn {
    /// Whether the call answers the future that it is given, and runs nothing of it.
    fn hands_on(&self) -> bool;
}

impl HandsOn for Call<&str> {
    fn hands_on(&self) -> bool {
        fits("Pin::new_unchecked", self.to)
            || (fits("IntoFuture::into_future", self.to) && is_language(self.real))
    }
}

impl<'f> Program<'f> {
    /// The body of the future that a function answers, where the function does nothing else than to make it.
    pub(crate) fn future_of(&self, function: usize) -> Option<usize> {
        let code = &self.bodies[function];
        if code.facts.kind != Kind::Function {
            return None;
        }
        let quiet = code.blocks().iter().all(|block| match &block.end {
            End::Go(_) | End::Return => true,
            End::Drop { runs, .. } => runs.is_empty(),
            End::Call(_) | End::Switch { .. } | End::Dead => false,
        });
        let mut made = None;
        for (_, _, write) in code.writes().filter(|_| quiet) {
            match &write.makes {
                Makes::Closure(path) if write.to.local == 0 && made.is_none() => {
                    made = Some(*path);
                }
                Makes::Same | Makes::Borrow if write.to.local != 0 => {}
                _ => return None,
            }
        }
        let body = self.body(function, made?)?;
        (self.bodies[body].facts.kind == Kind::Async).then_some(body)
    }

    /// The function that is called for this async body, where it does nothing else than to make it.
    pub(crate) fn caller_of(&self, body: usize) -> Option<usize> {
        if self.bodies[body].facts.kind != Kind::Async {
            return None;
        }
        let function = self.maker(body)?.body;
        (self.future_of(function) == Some(body)).then_some(function)
    }

    /// The future of ours that the end of a block waits for.
    pub(crate) fn waited(&self, body: usize, block: usize) -> Option<Waited> {
        let wait = self.bodies[body].wait_at(block)?;
        let end = self.bodies[body].end_of(body, block);
        let call = self.call(end).filter(|call| !call.dynamic)?;
        let runs = self.body(body, call.real)?;
        if self.bodies[runs].facts.kind != Kind::Async {
            return None;
        }
        let made = wait.made.map(|(block, at)| Spot { body, block, at });
        Some(Waited {
            body: runs,
            made: made.filter(|spot| self.made_at(*spot) == Some(runs)),
        })
    }

    /// The call or the write that made the future which the end of a block waits for, whosever it is.
    pub(crate) fn made_for(&self, body: usize, block: usize) -> Option<Spot> {
        let (block, at) = self.bodies[body].wait_at(block)?.made?;
        Some(Spot { body, block, at })
    }

    /// The async body whose future is made at a spot.
    fn made_at(&self, spot: Spot) -> Option<usize> {
        if let Some(write) = self.write(spot) {
            return match &write.makes {
                Makes::Closure(path) => self.body(spot.body, path),
                _ => None,
            };
        }
        let call = self.call(spot).filter(|call| !call.dynamic)?;
        self.future_of(self.body(spot.body, call.real)?)
    }

    /// The `.await` that runs the future of ours which is made at a spot; none where it may go elsewhere.
    pub(crate) fn wait_for(&self, spot: Spot) -> Option<Spot> {
        let code = &self.bodies[spot.body];
        let mut waits = code.waits().iter();
        let wait = waits.find(|wait| wait.made == Some((spot.block, spot.at)))?;
        self.waited(spot.body, wait.poll)?.made?;
        Some(code.end_of(spot.body, wait.poll))
    }

    /// Where an async body runs: each `.await` of its future, and why there may be others.
    pub(crate) fn waits_for(&self, body: usize) -> Rc<Up> {
        let code = &self.bodies[body];
        Rc::clone(code.waited_by(|| Rc::new(self.all_waits_for(body))))
    }

    fn all_waits_for(&self, body: usize) -> Up {
        let Some(made) = self.maker(body) else {
            return Up {
                open: Some("where its future is made is not told".to_owned()),
                ..Up::default()
            };
        };
        let (from, unseen): (Vec<&Spot>, _) = match self.caller_of(body) {
            Some(function) => {
                let (runs, unseen) = self.runs_of(function);
                // Which future a call by a trait makes is not known, so it is one that is not waited for.
                (runs.all().collect(), unseen)
            }
            None => (vec![&made], None),
        };
        let mut up = Up {
            open: unseen.cloned(),
            ..Up::default()
        };
        for spot in from {
            match self.wait_for(*spot) {
                Some(wait) => {
                    up.places.insert(wait);
                }
                None => {
                    up.open.get_or_insert_with(|| {
                        format!(
                            "the future of {} that is made at {} is not waited for there",
                            short(self.bodies[body].facts.item),
                            self.told(*spot)
                        )
                    });
                }
            }
        }
        up
    }
}
