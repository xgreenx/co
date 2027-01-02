//! Where an answer lies, and where a value goes that is put somewhere.

use crate::{
    facts::{
        Kind,
        Makes,
        Place,
        Step,
        Value,
    },
    program::{
        Code,
        Program,
        Spot,
    },
};

/// How many steps into something an answer is followed. A function that runs itself may wrap it once more in each run.
const DEEPEST: usize = 8;

/// What lies there of an answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum As {
    /// It itself.
    Answer,
    /// A borrow or a copy of it: another may still do something with the answer itself.
    Borrow,
    /// What something said of it, such as whether it is a failure.
    Says,
}

/// A step from a value into what it was put in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum In<'f> {
    /// The field with this number, of a struct or a variant.
    Field(&'f str, usize),
    Part(usize),
    /// Some element of a list.
    Element,
}

/// A local in which an answer lies, or something of it.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Lies<'f> {
    pub(crate) local: usize,
    /// The steps to it from that local; none where it is the local's own value.
    pub(crate) within: Vec<In<'f>>,
    pub(crate) holds: As,
    /// Where it is put there; none for what the body is given.
    pub(crate) put: Option<Spot>,
    /// Whether the answer may be changed through it.
    pub(crate) may_change: bool,
    /// Whether it may be something else: a function handed it back on some ways, and did nothing with it on others.
    pub(crate) perhaps: bool,
}

/// Where an answer lies.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Held<'f> {
    pub(crate) body: usize,
    pub(crate) local: usize,
    /// The steps to it from that local; none where it is the local's own value.
    pub(crate) within: Vec<In<'f>>,
    pub(crate) holds: As,
    /// Where it is put there; none for what the body is given.
    pub(crate) put: Option<Spot>,
    /// Whether the answer may be changed through it.
    pub(crate) may_change: bool,
    /// What the walk came into this body by; none where it began in it.
    pub(crate) given: Option<Given<'f>>,
}

/// An argument of a function of ours, and what lies in it.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Given<'f> {
    pub(crate) body: usize,
    pub(crate) local: usize,
    pub(crate) within: Vec<In<'f>>,
    pub(crate) holds: As,
    /// Whether the answer may be changed through it.
    pub(crate) may_change: bool,
}

impl<'f> Held<'f> {
    /// Where it lies at the start of a function that is given it.
    pub(crate) fn of(given: Given<'f>) -> Self {
        Self {
            body: given.body,
            local: given.local,
            within: given.within.clone(),
            holds: given.holds,
            put: None,
            may_change: given.may_change,
            given: Some(given),
        }
    }

    pub(crate) fn lies(&self) -> Lies<'f> {
        Lies {
            local: self.local,
            within: self.within.clone(),
            holds: self.holds,
            put: self.put,
            may_change: self.may_change,
            perhaps: false,
        }
    }

    /// Whether it was lent to this function, whose caller still has the answer.
    pub(crate) fn is_lent(&self) -> bool {
        self.given
            .as_ref()
            .is_some_and(|given| given.holds != As::Answer)
    }
}

/// Where a value goes that is put into a place.
pub(crate) enum To<'f> {
    /// Into this local of the function, behind these steps.
    Local(usize, Vec<In<'f>>),
    /// Into something that was there before the function ran and stays behind it.
    Stays,
    Untold,
}

/// How a place that is used lies to an answer.
pub(crate) enum Meets<'f> {
    /// The answer lies in it, behind these steps.
    Holds(Vec<In<'f>>),
    /// It is a part of the answer.
    Part,
    /// It is something else.
    Apart,
    Untold,
}

impl<'f> Program<'f> {
    /// The steps of a place without those that lead through a borrow or only name a variant; none where a field is not
    /// known.
    pub(crate) fn within(&self, steps: &[Step<&'f str>]) -> Option<Vec<In<'f>>> {
        let steps = steps.iter().filter_map(|step| match step {
            Step::Behind | Step::Variant(_) => None,
            Step::Part(at) => Some(Some(In::Part(*at))),
            Step::Element => Some(Some(In::Element)),
            Step::Field(path) => Some(self.field(path)),
        });
        steps.collect()
    }

    fn field(&self, path: &'f str) -> Option<In<'f>> {
        let (of, name) = path.rsplit_once("::")?;
        let named = || {
            let fields = self.fields_of(of);
            fields.iter().position(|field| *field == name)
        };
        let at = name.parse().ok().or_else(named)?;
        Some(In::Field(of, at))
    }

    /// How a place with these steps lies to what lies behind `within` in the same local.
    pub(crate) fn meets(&self, steps: &[Step<&'f str>], within: &[In<'f>]) -> Meets<'f> {
        let Some(steps) = self.within(steps) else {
            return match within {
                [] => Meets::Part,
                _ => Meets::Untold,
            };
        };
        for (step, to) in steps.iter().zip(within) {
            match (step, to) {
                _ if step == to && *step != In::Element => {}
                (In::Element, _) | (_, In::Element) => return Meets::Untold,
                _ => return Meets::Apart,
            }
        }
        match within.get(steps.len()..) {
            Some(rest) => Meets::Holds(rest.to_vec()),
            None => Meets::Part,
        }
    }

    /// Where something goes that is put into `to`, and lies behind `within` of what is put there.
    pub(crate) fn goes_to(
        &self,
        body: usize,
        to: &Place<&'f str>,
        within: Vec<In<'f>>,
    ) -> To<'f> {
        if to.steps.contains(&Step::Behind) {
            return match self.bodies[body].stays(to) {
                true => To::Stays,
                false => To::Untold,
            };
        }
        match self.within(&to.steps) {
            Some(mut steps) if steps.len() + within.len() <= DEEPEST => {
                steps.extend(within);
                To::Local(to.local, steps)
            }
            _ => To::Untold,
        }
    }
}

impl<'f> Code<'f> {
    /// Whether a place lies behind a borrow that the function was given, or is such a borrow.
    pub(crate) fn stays(&self, place: &Place<&'f str>) -> bool {
        // A closure has what it took from around it behind a borrow too, and that may end with the function around it.
        if self.facts.kind != Kind::Function {
            return false;
        }
        let mut local = place.local;
        let mut is_behind = place.steps.contains(&Step::Behind);
        let mut is_lent = !place.steps.is_empty();
        // Each round goes to another local, or the chain is not one.
        for _ in 0..self.locals().len() {
            if (1..=self.facts.args).contains(&local) {
                let of = &self.locals()[local];
                return (is_behind || !is_lent) && (of.holds || of.may_change);
            }
            let &[(block, at)] = self.given_at(local) else {
                return false;
            };
            let Some(write) = self.blocks()[block].writes.get(at) else {
                return false;
            };
            let of = match (&write.makes, write.of.as_slice()) {
                (Makes::Borrow, [Value::Named(_)]) => return true,
                (Makes::Borrow | Makes::Same, [Value::Place(of)])
                    if write.to.steps.is_empty() =>
                {
                    of
                }
                _ => return false,
            };
            is_lent |= write.makes == Makes::Borrow || !of.steps.is_empty();
            is_behind |= of.steps.contains(&Step::Behind);
            local = of.local;
        }
        false
    }
}
