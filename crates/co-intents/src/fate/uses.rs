//! What one use does with an answer.

use super::{
    Walk,
    lies::{
        As,
        Given,
        In,
        Lies,
        Meets,
        To,
    },
    reach::From,
};
use crate::{
    facts::{
        Call,
        End,
        Makes,
        Place,
        Step,
        Value,
        Write,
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
        Used,
    },
};
use std::collections::BTreeSet;

/// Where the answer itself goes.
pub(crate) enum Goes<'f> {
    On(Lies<'f>),
    /// Into a function of ours, by the call at this spot.
    Into(Given<'f>, Spot),
    /// To the caller: it, or what was said of it, behind these steps of what the function answers.
    Out(String, As, Vec<In<'f>>),
    /// Its failure is gone.
    Lost(String),
    /// It is looked at, or kept in something that stays.
    Used(String),
    Open(String),
}

/// What one use does.
pub(crate) enum Use<'f> {
    /// Nothing that is a look at it.
    Nothing,
    /// It asks a future whether the answer is there.
    Polled,
    Look(String),
    /// Something that is not known has it.
    Perhaps(String),
    /// It, or something of it, lies there too.
    Lies(Lies<'f>),
    /// A function of ours is lent it.
    Runs(Given<'f>),
    /// The caller has it by a `?`.
    HandedOn(String),
    Goes(Goes<'f>),
}

impl<'f> Walk<'_, 'f> {
    /// What `used` does with what `lies` in its body.
    pub(crate) fn use_of(&self, lies: &Lies<'f>, spot: Spot, used: &Used) -> Use<'f> {
        let code = &self.program.bodies[spot.body];
        let at = self.program.told(spot);
        let place = used.place(code);
        let block = &code.blocks()[spot.block];
        // What an `.await` waits for lies in `Ready`.
        let is_ready = matches!(
            place.steps.as_slice(),
            [Step::Variant("Ready"), Step::Field(_)]
        );
        if is_ready && lies.within.is_empty() && lies.holds != As::Says {
            return self.ready(lies, spot);
        }
        let copied;
        let lies = match lies.holds == As::Answer && self.is_used_again(lies, spot) {
            true => {
                copied = Lies {
                    holds: As::Borrow,
                    may_change: false,
                    ..lies.clone()
                };
                &copied
            }
            false => lies,
        };
        let rest = match self.program.meets(&place.steps, &lies.within) {
            Meets::Holds(rest) => rest,
            Meets::Part => return Use::Look(format!("looked at, {at}")),
            Meets::Apart => return Use::Nothing,
            Meets::Untold => {
                return lies.open(format!("a part is used that may be it, {at}"));
            }
        };
        match (used.by, &block.end) {
            (By::Value(number), _) => {
                let write = &block.writes[spot.at];
                self.written(lies, spot, (write, number), rest)
            }
            (By::Arg(arg), End::Call(call)) => {
                self.given_to(lies, spot, (call, arg), rest)
            }
            (By::Arg(_) | By::Switch, _) => {
                // A branch has no line of its own.
                let at = lies.put.map_or(at, |put| self.program.told(put));
                Use::Look(format!("looked at, {at}"))
            }
        }
    }

    /// Whether the same lies there still behind a use, which was given a copy then.
    fn is_used_again(&self, lies: &Lies<'f>, spot: Spot) -> bool {
        let code = &self.program.bodies[spot.body];
        let [_, _, ..] = code.uses(lies.local) else {
            return false;
        };
        let puts = self.puts(spot.body, lies);
        let behind = self.reach(spot.body, From::Use(spot), &BTreeSet::new(), &puts);
        code.uses(lies.local).iter().any(|used| {
            let at = Spot {
                block: used.block,
                at: used.at,
                ..spot
            };
            let steps = &used.place(code).steps;
            at != spot
                && behind.has(at)
                && matches!(self.program.meets(steps, &lies.within), Meets::Holds(_))
        })
    }

    /// What a future was asked for is there: that is the answer itself, also where the future is lent to be asked.
    fn ready(&self, lies: &Lies<'f>, spot: Spot) -> Use<'f> {
        let Some(write) = self.program.write(spot) else {
            return lies.open(format!("used at {}", self.program.told(spot)));
        };
        let lies = Lies {
            holds: As::Answer,
            may_change: false,
            ..lies.clone()
        };
        self.passed(&lies, spot, &write.to, Vec::new())
    }

    /// What becomes of it in a write, which is given it as its value `number`, behind the steps of `rest`.
    fn written(
        &self,
        lies: &Lies<'f>,
        spot: Spot,
        (write, number): (&Write<&'f str>, usize),
        mut rest: Vec<In<'f>>,
    ) -> Use<'f> {
        let at = self.program.told(spot);
        match &write.makes {
            Makes::Same => self.passed(lies, spot, &write.to, rest),
            Makes::Borrow => {
                let to = &self.program.bodies[spot.body].locals()[write.to.local];
                let lent = Lies {
                    holds: lies.holds.lent(),
                    may_change: to.may_change || !write.to.steps.is_empty(),
                    ..lies.clone()
                };
                self.put(&lent, spot, &write.to, rest)
            }
            Makes::Made(path) => {
                rest.insert(0, In::Field(path, number));
                self.passed(lies, spot, &write.to, rest)
            }
            Makes::Tuple => {
                rest.insert(0, In::Part(number));
                self.passed(lies, spot, &write.to, rest)
            }
            Makes::VariantOf(of) if fits("Poll", of) => Use::Polled,
            // Which case holds it says nothing of it, and nor does a branch whose ways do the same.
            Makes::VariantOf(_) if !rest.is_empty() => Use::Nothing,
            Makes::VariantOf(_)
                if self.program.bodies[spot.body].decides_nothing(spot.block, write) =>
            {
                Use::Nothing
            }
            Makes::VariantOf(_) => Use::Look(format!("looked at, {at}")),
            Makes::Compared { .. } | Makes::Not | Makes::Computed => {
                self.put(&lies.said(), spot, &write.to, Vec::new())
            }
            Makes::Closure(_) => lies.open(format!("a closure takes it, {at}")),
            Makes::Untold => lies.open(format!("what is made of it is not told, {at}")),
        }
    }

    /// It is put into `to` as it is.
    fn passed(
        &self,
        lies: &Lies<'f>,
        spot: Spot,
        to: &Place<&'f str>,
        within: Vec<In<'f>>,
    ) -> Use<'f> {
        if lies.holds != As::Answer {
            return self.put(lies, spot, to, within);
        }
        let at = self.program.told(spot);
        Use::Goes(match self.program.goes_to(spot.body, to, within) {
            To::Local(local, within) => Goes::On(Lies {
                local,
                within,
                put: Some(spot),
                ..lies.clone()
            }),
            To::Stays => Goes::Used(format!("kept at {at}")),
            To::Untold => {
                Goes::Open(format!("kept at {at}, in something that is not followed"))
            }
        })
    }

    /// What `lies` is put into `to`, which stays where it is beside that.
    pub(crate) fn put(
        &self,
        lies: &Lies<'f>,
        spot: Spot,
        to: &Place<&'f str>,
        within: Vec<In<'f>>,
    ) -> Use<'f> {
        let at = self.program.told(spot);
        match self.program.goes_to(spot.body, to, within) {
            To::Local(local, within) => Use::Lies(Lies {
                local,
                within,
                put: Some(spot),
                ..lies.clone()
            }),
            To::Stays if lies.holds == As::Says => Use::Look(format!("kept at {at}")),
            To::Stays | To::Untold => {
                Use::Perhaps(format!("kept at {at}, in something that is not followed"))
            }
        }
    }

    /// What becomes of it in the call at `spot`, which is given it as its argument `arg`, behind the steps of `rest`.
    fn given_to(
        &self,
        lies: &Lies<'f>,
        spot: Spot,
        (call, arg): (&Call<&'f str>, usize),
        rest: Vec<In<'f>>,
    ) -> Use<'f> {
        let code = &self.program.bodies[spot.body];
        let (name, at) = (short(call.to), self.program.told(spot));
        let is_answer = lies.holds == As::Answer;
        let keeps = Keeps::of(call);
        match (keeps, arg) {
            (Keeps::Ended, 0) if !rest.is_empty() && self.program.ends_by_ours(call) => {
                lies.open(format!("{name} ends what it lies in by code of ours, {at}"))
            }
            (Keeps::Ended, 0) => {
                Use::lost(is_answer, || format!("{name} drops its failure, {at}"))
            }
            (Keeps::Put, 1..) => self.put_into(lies, spot, call),
            _ if !is_language(call.real) && keeps == Keeps::Untold => {
                self.runs_with(lies, spot, (call, arg), rest)
            }
            _ if lies.holds == As::Says => Use::Look(format!("given to {name}, {at}")),
            _ if !rest.is_empty() => {
                lies.open(format!("{name} has something that it lies in, {at}"))
            }
            (Keeps::Lost, 0) => {
                Use::lost(is_answer, || format!("{name} drops its failure, {at}"))
            }
            (Keeps::All, 0) => self.passed(lies, spot, &call.result, Vec::new()),
            (Keeps::Said, _) => self.put(&lies.said(), spot, &call.result, Vec::new()),
            (Keeps::Handed, _)
                if code.is_closure() && self.program.caller_of(spot.body).is_none() =>
            {
                lies.open(format!("a `?` hands it to whoever runs the closure, {at}"))
            }
            (Keeps::Handed, _) => {
                let why = format!("a `?` hands it on, {at}");
                match is_answer {
                    true => Use::Goes(Goes::Out(why, As::Answer, Vec::new())),
                    false => Use::HandedOn(why),
                }
            }
            (Keeps::Decided, 0) => {
                lies.open(format!("{name} runs a closure that decides, {at}"))
            }
            (Keeps::Looked, 0) => Use::Look(format!("given to {name}, {at}")),
            (
                Keeps::Ended
                | Keeps::Lost
                | Keeps::All
                | Keeps::Decided
                | Keeps::Looked
                | Keeps::Put
                | Keeps::Untold,
                _,
            ) => lies.open(format!(
                "{name} has it, and no rule tells what that does with a failure, {at}"
            )),
        }
    }

    /// What becomes of it in a call that puts it into its first argument.
    fn put_into(&self, lies: &Lies<'f>, spot: Spot, call: &Call<&'f str>) -> Use<'f> {
        let (name, at) = (short(call.to), self.program.told(spot));
        let stays = match call.args.first() {
            Some(Value::Named(_)) => true,
            Some(Value::Place(place)) => self.program.bodies[spot.body].stays(place),
            _ => false,
        };
        match (stays, lies.holds) {
            (true, As::Answer) => Use::Goes(Goes::Used(format!("kept by {name}, {at}"))),
            (true, As::Says) => Use::Look(format!("kept by {name}, {at}")),
            (false, _) | (true, As::Borrow) => lies.open(format!(
                "{name} puts it into something that is not followed, {at}"
            )),
        }
    }

    /// What becomes of it in a call of a function that no rule is about.
    fn runs_with(
        &self,
        lies: &Lies<'f>,
        spot: Spot,
        (call, arg): (&Call<&'f str>, usize),
        rest: Vec<In<'f>>,
    ) -> Use<'f> {
        let (name, at) = (short(call.to), self.program.told(spot));
        if call.dynamic {
            return lies.open(format!("{name} is a trait's function, {at}"));
        }
        let body = self.program.body(spot.body, call.real);
        let body = body.filter(|body| !self.program.bodies[*body].is_closure());
        let Some(body) = body else {
            return lies.open(format!("{name} has it, whose code is not told, {at}"));
        };
        let given = Given {
            body,
            local: arg + 1,
            within: rest,
            holds: lies.holds,
            may_change: lies.may_change,
        };
        match lies.holds {
            As::Answer => Use::Goes(Goes::Into(given, spot)),
            As::Borrow | As::Says => Use::Runs(given),
        }
    }
}

impl As {
    /// What a borrow of it is.
    fn lent(self) -> Self {
        match self {
            Self::Answer | Self::Borrow => Self::Borrow,
            Self::Says => Self::Says,
        }
    }
}

impl<'f> Lies<'f> {
    /// What something says of it.
    fn said(&self) -> Self {
        Self {
            holds: As::Says,
            may_change: false,
            ..self.clone()
        }
    }

    /// It is not known what becomes of it.
    pub(crate) fn open(&self, why: String) -> Use<'f> {
        match self.holds {
            As::Answer => Use::Goes(Goes::Open(why)),
            As::Borrow | As::Says => Use::Perhaps(why),
        }
    }
}

impl Use<'_> {
    /// Its failure is gone where that is the answer itself; what becomes of a borrow says nothing of it.
    fn lost(is_answer: bool, why: impl FnOnce() -> String) -> Self {
        match is_answer {
            true => Self::Goes(Goes::Lost(why())),
            false => Self::Nothing,
        }
    }
}

impl Program<'_> {
    /// Whether a type of ours that a function of the language is given runs code of ours at its end.
    fn ends_by_ours(&self, call: &Call<&str>) -> bool {
        let ends = self.implementing(END).into_iter();
        let mut types = ends.filter_map(|end| self.bodies[end].facts.of_type);
        types.any(|of| !of.is_empty() && call.types.contains(&of))
    }
}

/// The function that runs where a value ends.
const END: &str = "core::ops::drop::Drop::drop";

impl Code<'_> {
    /// Whether the branch at the end of a block, by the number of a variant that `write` takes, leads to one place on each
    /// way, past nothing but the ends of values: so the compiler ends a value of which a part was taken out.
    fn decides_nothing(&self, block: usize, write: &Write<&str>) -> bool {
        let End::Switch { on, .. } = &self.blocks()[block].end else {
            return false;
        };
        if !matches!(on, Value::Place(place) if *place == write.to) {
            return false;
        }
        let mut seen = BTreeSet::new();
        let mut ends = BTreeSet::new();
        let mut todo = self.next(block);
        while let Some(block) = todo.pop() {
            let one = &self.blocks()[block];
            match one.end {
                End::Drop { .. } | End::Go(_) | End::Switch { .. }
                    if one.writes.is_empty() =>
                {
                    if seen.insert(block) {
                        todo.extend(self.next(block));
                    }
                }
                // No way goes on from there.
                End::Dead => {}
                _ => {
                    ends.insert(block);
                }
            }
        }
        ends.len() == 1
    }
}
