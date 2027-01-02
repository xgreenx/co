//! Where a body branches by a value, and what each way out of the branch says of it.

use super::{
    AnyElement as _,
    Change,
    Copied,
    sides::{
        Limit,
        Sides,
        Stands,
    },
};
use crate::{
    facts::{
        Block,
        Call,
        End,
        Makes,
        Place,
        Step,
        Test,
        Value,
    },
    names::{
        asks,
        fits,
        is_language,
        last,
        short,
    },
    program::{
        Code,
        Program,
        Spot,
    },
};
use std::{
    cell::RefCell,
    collections::{
        BTreeSet,
        HashMap,
        hash_map::Entry,
    },
    rc::Rc,
};

/// The functions of the language by which two values are compared that are no numbers.
const TESTS: [(&str, Test); 6] = [
    ("PartialEq::eq", Test::Same),
    ("PartialEq::ne", Test::Other),
    ("PartialOrd::ge", Test::AtLeast),
    ("PartialOrd::gt", Test::More),
    ("PartialOrd::le", Test::AtMost),
    ("PartialOrd::lt", Test::Less),
];

/// What one way out of a branch says of a value.
pub(crate) enum Look {
    /// The branch is by it, and it stands so to the limit there.
    Looked(Sides),
    /// The branch is by something of it, and what that says is not told.
    Untold(Rc<str>),
}

/// What something is worked out of in its own body.
#[derive(Default)]
pub(crate) struct MadeOf<'f> {
    places: BTreeSet<Place<&'f str>>,
    /// Whether something is from what the body is given.
    pub(crate) given: bool,
    /// The function that was not looked into and made a part of it.
    pub(crate) untold: Option<String>,
    /// Whether a part of it comes from outside, as the time does.
    called: bool,
    /// Whether something in it was given more than one value, as what a loop counts.
    several: bool,
    /// Whether a comparison or a closure decided something on the way.
    decided: bool,
    /// Whether something was calculated on the way, so that it may be bound by that.
    pub(crate) calculated: bool,
    /// Whether the smaller or the larger of two is a part of it, or what a range gives.
    pub(crate) held: bool,
}

impl MadeOf<'_> {
    /// Whether all of it stands in the code.
    pub(crate) fn is_fixed(&self) -> bool {
        !self.several && !self.called && !self.given && self.untold.is_none()
    }

    fn meets(&self, other: &Place<&str>) -> bool {
        self.places.iter().any(|place| place.meets(other))
    }
}

/// What a branch is by.
enum By<'p, 'f> {
    /// How two values stand to each other, or the opposite.
    Test {
        test: Test,
        total: bool,
        two: [(&'p Value<&'f str>, bool); 2],
        at: Spot,
        turned: bool,
    },
    /// The value that lies in a place, or in what that is a plain copy of.
    Value(Vec<Copied<'f>>),
    /// Which variant of an enum lies there.
    Variant(Vec<Copied<'f>>),
    Untold,
}

/// The functions that calculate, where the code does not do so by itself: a borrowed number is added by a call.
const CALCULATES: [&str; 20] = [
    "Add::add",
    "AddAssign::add_assign",
    "Sub::sub",
    "SubAssign::sub_assign",
    "Mul::mul",
    "MulAssign::mul_assign",
    "Div::div",
    "DivAssign::div_assign",
    "Rem::rem",
    "RemAssign::rem_assign",
    "Neg::neg",
    "BitAnd::bitand",
    "BitAndAssign::bitand_assign",
    "BitOr::bitor",
    "BitXor::bitxor",
    "Shl::shl",
    "ShlAssign::shl_assign",
    "Shr::shr",
    "ShrAssign::shr_assign",
    "Iterator::sum",
];

/// The functions that answer one of those that they are given.
pub(crate) const HOLDS: [&str; 5] =
    ["Ord::min", "Ord::max", "Ord::clamp", "cmp::min", "cmp::max"];

/// Whether what was copied is the value that is asked about.
#[derive(Clone, Copy, PartialEq, Eq)]
enum IsIt {
    Yes,
    No,
    /// It may be, as one element of a list may be the one that is asked about.
    Perhaps,
}

/// What happens to a place between two spots.
enum Between {
    Nothing,
    /// It is given another value.
    Another,
    Perhaps,
    /// More than one way leads from the one to the other, or none does.
    Untold,
}

/// A range that a loop goes through.
struct Ranged<'p, 'f> {
    /// Where it is made.
    spot: Spot,
    start: &'p Value<&'f str>,
    end: Option<&'p Value<&'f str>>,
    /// Whether it gives its end too.
    with_end: bool,
}

/// The branches of all bodies, as they are asked about.
pub(crate) struct Looks<'p, 'f> {
    program: &'p Program<'f>,
    made: RefCell<HashMap<(usize, usize), Rc<MadeOf<'f>>>>,
}

impl<'p, 'f> Looks<'p, 'f> {
    pub(crate) fn new(program: &'p Program<'f>) -> Self {
        Self {
            program,
            made: RefCell::default(),
        }
    }

    /// What each way out of a branch of `body` says of `place`, which may be another value behind each of `changes`, as may be
    /// each of the `sources` that it is a copy of.
    pub(crate) fn turns(
        &self,
        body: usize,
        (place, changes): (&Place<&'f str>, &[(Spot, Change)]),
        limit: Option<&Limit<'f>>,
        sources: &[(Copied<'f>, Vec<(Spot, Change)>)],
    ) -> HashMap<(usize, usize), Look> {
        let code = &self.program.bodies[body];
        let mut turns = HashMap::new();
        for (block, one) in code.blocks().iter().enumerate() {
            let End::Switch { on, values, other } = &one.end else {
                continue;
            };
            let asked = Asked {
                place,
                limit,
                changes,
                sources,
                end: code.end_of(body, block),
            };
            let by = self.by(asked.end, on);
            let is_no = |number: &str| number == "0";
            let ways = values.iter().map(|(number, to)| (Some(*number), *to));
            for (number, to) in ways.chain([(None, *other)]) {
                // Of a `bool` the way without a number is that of the other one.
                let named = || values.iter().any(|(number, _)| is_no(number));
                let holds = number.map_or_else(named, |number| !is_no(number));
                let Some(look) = self.look(&asked, &by, holds, number) else {
                    continue;
                };
                match turns.entry((block, to)) {
                    Entry::Vacant(new) => {
                        new.insert(look);
                    }
                    Entry::Occupied(mut known) => {
                        let both = known.get().or(&look);
                        known.insert(both);
                    }
                }
            }
        }
        turns
    }

    /// What one way out of a branch says, that by `number` where it has one; none where it is by something else.
    fn look(
        &self,
        asked: &Asked<'_, 'f>,
        by: &By<'p, 'f>,
        holds: bool,
        number: Option<&str>,
    ) -> Option<Look> {
        let program = self.program;
        let body = asked.end.body;
        let told = |what: &str| {
            let on = program.branch_told(asked.end);
            Some(Look::Untold(format!("{what} at {on}").into()))
        };
        let derived = "something that is worked out of it is looked at";
        match by {
            By::Test {
                test,
                total,
                two,
                at,
                turned,
            } => {
                let (all, yes) = (Sides::all(*total), Sides::from(*test));
                let sides = match holds != *turned {
                    true => all.and(yes),
                    false => all.without(yes),
                };
                for (which, (value, behind)) in two.iter().enumerate() {
                    match self.is_it(asked, value, *behind, *at) {
                        IsIt::Yes => {}
                        IsIt::No => continue,
                        IsIt::Perhaps => {
                            return told(
                                "another element, or an earlier value, may be looked at",
                            )
                        }
                    }
                    let Some(limit) = asked.limit else {
                        return Some(Look::Looked(Sides::ANY));
                    };
                    let sides = if which == 0 { sides } else { sides.turned() };
                    let (other, behind) = two[1 - which];
                    return match self.stands_behind(*at, other, behind, limit) {
                        Stands::So(other) => Some(Look::Looked(sides.through(other))),
                        Stands::Untold => told("it is compared with something else"),
                    };
                }
                let values = two.iter().map(|(value, _)| *value);
                let mut of = values.map(|value| self.made_of_one(body, value));
                match of.any(|of| of.meets(asked.place)) {
                    true => told(derived),
                    false => None,
                }
            }
            By::Value(copies) => match asked.is_it(program, copies) {
                IsIt::Yes => {
                    let sides = match (number, asked.limit) {
                        (Some(number), Some(limit)) => {
                            limit.stands_number(program, number)
                        }
                        _ => return Some(Look::Looked(Sides::ANY)),
                    };
                    match sides == Sides::ANY {
                        true => told("it is one number there"),
                        false => Some(Look::Looked(sides)),
                    }
                }
                IsIt::Perhaps => told(derived),
                IsIt::No => {
                    let place = &copies.last()?.place;
                    let of = self.made_from(body, place);
                    of.meets(asked.place).then(|| told(derived))?
                }
            },
            By::Variant(copies) => match asked.is_it(program, copies) {
                IsIt::Yes => Some(Look::Looked(Sides::ANY)),
                IsIt::Perhaps => told(derived),
                IsIt::No => {
                    let place = &copies.last()?.place;
                    let of = self.made_from(body, place);
                    let depth = asked.place.steps.len();
                    let is_part = place.meets(asked.place) && place.steps.len() >= depth;
                    // That a case is there says nothing of what lies in it.
                    let is_of = of.meets(asked.place)
                        && (of.decided || !place.meets(asked.place));
                    (is_part || is_of).then(|| told(derived))?
                }
            },
            By::Untold => None,
        }
    }

    /// Whether a value, or what it borrows where `behind` says so, is the one that is asked about.
    fn is_it(
        &self,
        asked: &Asked<'_, 'f>,
        value: &Value<&'f str>,
        behind: bool,
        at: Spot,
    ) -> IsIt {
        let Value::Place(place) = value else {
            return IsIt::No;
        };
        let copies = self.program.copies(at, place.behind(behind));
        asked.is_it(self.program, &copies)
    }

    /// What the branch at the end of a block is by.
    fn by(&self, end: Spot, on: &'p Value<&'f str>) -> By<'p, 'f> {
        let program = self.program;
        let (mut at, mut on, mut turned) = (end, on, false);
        let code = &program.bodies[end.body];
        // Each local is written once here, so a way through more of them than there are leads in a circle.
        for _ in code.locals() {
            let Value::Place(place) = on else {
                return By::Untold;
            };
            let copies = program.copies(at, place.clone());
            let whole = copies.last().filter(|last| last.place.steps.is_empty());
            let defined =
                whole.and_then(|one| program.defined(one.read, one.place.local));
            let Some(spot) = defined else {
                return By::Value(copies);
            };
            let (makes, of) = match (program.write(spot), program.call(spot)) {
                (Some(write), _) => (&write.makes, write.of.as_slice()),
                (None, Some(call)) => {
                    let test = TESTS.iter().find(|(name, _)| fits(name, call.to));
                    return match (test, call.args.as_slice()) {
                        (Some((_, test)), [one, other]) => By::Test {
                            test: *test,
                            total: false,
                            two: [(one, true), (other, true)],
                            at: spot,
                            turned,
                        },
                        _ => By::Value(copies),
                    };
                }
                (None, None) => return By::Untold,
            };
            match (makes, of) {
                (Makes::Not, [of]) => (at, on, turned) = (spot, of, !turned),
                (Makes::Compared { test, total }, [one, other]) => {
                    return By::Test {
                        test: *test,
                        total: *total,
                        two: [(one, false), (other, false)],
                        at: spot,
                        turned,
                    };
                }
                (Makes::VariantOf(_), [Value::Place(of)]) => {
                    return By::Variant(program.copies(spot, of.clone()));
                }
                _ => return By::Value(copies),
            }
        }
        By::Untold
    }

    /// Why a way through the branch at the end of a block may be none at all: it is by something that the ways before it
    /// set, each in its own way, and a look at the value may have picked the way.
    pub(crate) fn keeps(&self, body: usize, block: usize) -> Option<Rc<str>> {
        let program = self.program;
        let code = &program.bodies[body];
        let End::Switch { on, .. } = &code.blocks()[block].end else {
            return None;
        };
        let end = code.end_of(body, block);
        let often = |place: &Place<&str>| code.given_at(place.local).len() > 1;
        let kept = match self.by(end, on) {
            By::Test { two, at, .. } => two.iter().any(|(value, behind)| match value {
                Value::Place(place) => {
                    often(&program.copied_from(at, place.behind(*behind)).place)
                }
                _ => false,
            }),
            By::Value(copies) | By::Variant(copies) => {
                copies.last().is_some_and(|last| often(&last.place))
            }
            By::Untold => false,
        };
        kept.then(|| {
            let at = program.branch_told(end);
            format!("what was looked at may be kept in a value that is asked at {at}")
                .into()
        })
    }

    /// What a value is worked out of.
    fn made_of_one(&self, body: usize, value: &Value<&'f str>) -> Rc<MadeOf<'f>> {
        match value {
            Value::Place(place) => self.made_from(body, place),
            _ => Rc::default(),
        }
    }

    /// What lies in a place and all that it is worked out of.
    fn made_from(&self, body: usize, place: &Place<&'f str>) -> Rc<MadeOf<'f>> {
        let known = self.made.borrow().get(&(body, place.local)).cloned();
        let of = known.unwrap_or_else(|| {
            let of = Rc::new(self.all_made_of(body, place.local));
            self.made
                .borrow_mut()
                .insert((body, place.local), Rc::clone(&of));
            of
        });
        match of.places.contains(place) {
            true => of,
            false => {
                let mut with = MadeOf::default();
                with.take(&of);
                with.places.insert(place.clone());
                Rc::new(with)
            }
        }
    }

    fn all_made_of(&self, body: usize, local: usize) -> MadeOf<'f> {
        let program = self.program;
        let code = &program.bodies[body];
        let mut of = MadeOf::default();
        let mut seen = BTreeSet::from([local]);
        let mut todo = vec![local];
        while let Some(local) = todo.pop() {
            of.given |= (1..=code.facts.args).contains(&local);
            let given = code.given_at(local).iter().copied();
            // A call that is lent it may put something in.
            let lent = code.lent().iter().filter(|lent| lent.place.local == local);
            let lent =
                lent.map(|lent| (lent.block, code.blocks()[lent.block].writes.len()));
            let given: Vec<_> = given.chain(lent).collect();
            of.several |= given.len() > 1;
            for (block, at) in given {
                let values = of.takes_in(program, &code.blocks()[block], at);
                let places = values.iter().filter_map(|value| match value {
                    Value::Place(place) => Some(place),
                    _ => None,
                });
                for place in places {
                    of.places.insert(place.clone());
                    todo.extend(seen.insert(place.local).then_some(place.local));
                }
            }
        }
        of
    }

    /// What these values are worked out of.
    pub(crate) fn made_of(&self, body: usize, values: &[Value<&'f str>]) -> MadeOf<'f> {
        let mut all = MadeOf::default();
        for value in values {
            all.take(&self.made_of_one(body, value));
        }
        all.takes_values(values);
        all
    }

    /// What a call answers, as it is worked out of what it is given.
    pub(crate) fn answer_of(&self, body: usize, call: &Call<&'f str>) -> MadeOf<'f> {
        let mut all = self.made_of(body, call.worked_with());
        all.takes_call(self.program, call);
        all
    }

    /// Where a body branches by one of the things that what is made at a spot is worked out of.
    pub(crate) fn any_at(&self, made: Spot, of: &MadeOf<'f>) -> Option<Spot> {
        let body = made.body;
        let to = self.program.to(made);
        // That a case is there says nothing of what lies in it.
        let lies_in = |place: &Place<&'f str>| {
            of.meets(place) || to.is_some_and(|to| to.meets(place))
        };
        let code = &self.program.bodies[body];
        let ends = code.blocks().iter().enumerate();
        let mut ends = ends.filter_map(|(block, one)| match &one.end {
            End::Switch { on, .. } => Some((code.end_of(body, block), on)),
            _ => None,
        });
        let meets = |other: &MadeOf<'f>| of.places.iter().any(|place| other.meets(place));
        ends.find(|(end, on)| match self.by(*end, on) {
            By::Test { two, .. } => {
                let mut two = two.iter().map(|(value, _)| self.made_of_one(body, value));
                two.any(|one| meets(&one))
            }
            By::Value(copies) => {
                let last = copies.last();
                last.is_some_and(|last| meets(&self.made_from(body, &last.place)))
            }
            By::Variant(copies) => {
                copies.last().is_some_and(|Copied { place, .. }| {
                    let one = self.made_from(body, place);
                    (one.decided || !lies_in(place)) && meets(&one)
                })
            }
            By::Untold => false,
        })
        .map(|(end, _)| end)
    }

    /// Whether a body compares something that is worked out of `place`, whatever comes of that.
    pub(crate) fn compares(&self, body: usize, place: &Place<&'f str>) -> bool {
        let code = &self.program.bodies[body];
        let meets = |values: &[Value<&'f str>]| {
            let mut of = values.iter().map(|one| self.made_of_one(body, one));
            of.any(|of| of.meets(place))
        };
        let writes = code.writes().map(|(_, _, write)| write);
        let mut writes =
            writes.filter(|write| matches!(write.makes, Makes::Compared { .. }));
        // What tells how something ended may tell whether the value fits.
        let mut calls = code
            .calls()
            .filter(|(_, call)| call.decides() || code.locals()[call.result.local].tells);
        writes.any(|write| meets(&write.of)) || calls.any(|(_, call)| meets(&call.args))
    }

    /// Whether what a call is given as `arg` is worked out of `place`.
    pub(crate) fn is_of(
        &self,
        body: usize,
        arg: &Value<&'f str>,
        place: &Place<&'f str>,
    ) -> bool {
        self.made_of_one(body, arg).meets(place)
    }

    /// How a value stands to the limit, as far as plain copies lead to what the code fixes or the check names.
    pub(crate) fn stands(
        &self,
        spot: Spot,
        value: &Value<&'f str>,
        limit: &Limit<'f>,
    ) -> Stands {
        self.stands_behind(spot, value, false, limit)
    }

    fn stands_behind(
        &self,
        spot: Spot,
        value: &Value<&'f str>,
        behind: bool,
        limit: &Limit<'f>,
    ) -> Stands {
        let program = self.program;
        let Value::Place(place) = value else {
            return limit.stands(program, value);
        };
        let copies = program.copies(spot, place.behind(behind));
        if copies.iter().any(|one| limit.lies_in(&one.place)) {
            return Stands::So(Sides::SAME);
        }
        let Some(Copied { place, read, .. }) = copies.last() else {
            return Stands::Untold;
        };
        let Some(made) = program.defined(*read, place.local) else {
            return Stands::Untold;
        };
        match (program.write(made), place.steps.as_slice()) {
            (Some(write), steps) => match (&write.makes, steps, write.of.as_slice()) {
                (Makes::Same, [], [value]) | (Makes::Borrow, [Step::Behind], [value]) => {
                    match value {
                        Value::Place(_) => Stands::Untold,
                        value => limit.stands(program, value),
                    }
                }
                _ => Stands::Untold,
            },
            (None, [])
                if program.call(made).is_some_and(|call| limit.is_answer(call)) =>
            {
                Stands::So(Sides::SAME)
            }
            (None, _) => Stands::Untold,
        }
    }

    /// How what the next turn of a loop gives stands to the limit, where the loop goes through a range.
    pub(crate) fn counted(
        &self,
        spot: Spot,
        call: &Call<&'f str>,
        limit: &Limit<'f>,
    ) -> Sides {
        let Some(range) = self.range_of(spot, call) else {
            return Sides::ANY;
        };
        let by = |value, within: Sides| match self.stands(range.spot, value, limit) {
            Stands::So(other) => within.through(other),
            Stands::Untold => Sides::ANY,
        };
        let below = if range.with_end {
            Sides::AT_MOST
        } else {
            Sides::LESS
        };
        let below = range.end.map_or(Sides::ANY, |end| by(end, below));
        below.and(by(range.start, Sides::AT_LEAST))
    }

    /// The range that a call takes the next number of; none where something else may have been done with it.
    fn range_of(&self, spot: Spot, call: &Call<&'f str>) -> Option<Ranged<'p, 'f>> {
        let program = self.program;
        let code = &program.bodies[spot.body];
        let is_next = |call: &Call<&str>| {
            fits("Iterator::next", call.to)
                && is_language(call.real)
                && call.types.is_empty()
        };
        let [Value::Place(lent)] = call.args.as_slice() else {
            return None;
        };
        let taken = code.borrowed(&lent.behind(true))?;
        if !is_next(call) || !taken.steps.is_empty() {
            return None;
        }
        let mut lent = code.lent().iter();
        let is_taken_alone = lent.all(|lent| {
            let end = code.end_of(spot.body, lent.block);
            lent.place.local != taken.local || program.call(end).is_some_and(is_next)
        });
        let [(block, at)] = code.given_at(taken.local) else {
            return None;
        };
        let mut made = Spot {
            block: *block,
            at: *at,
            ..spot
        };
        // Each local is written once here, so a way through more of them than there are leads in a circle.
        for _ in code.locals().iter().filter(|_| is_taken_alone) {
            let of = match (program.write(made), program.call(made)) {
                (Some(write), _) => match (&write.makes, write.of.as_slice()) {
                    (Makes::Made(path), [start, end @ ..]) if path.is_range() => {
                        return Some(Ranged {
                            spot: made,
                            start,
                            end: end.first(),
                            with_end: false,
                        });
                    }
                    (Makes::Same, [of]) => of,
                    _ => return None,
                },
                (None, Some(call)) if !is_language(call.real) => return None,
                (None, Some(call)) => match call.args.as_slice() {
                    [start, end] if fits("RangeInclusive::new", call.real) => {
                        return Some(Ranged {
                            spot: made,
                            start,
                            end: Some(end),
                            with_end: true,
                        });
                    }
                    [of] if ["IntoIterator::into_iter", "Iterator::rev"]
                        .iter()
                        .any(|name| fits(name, call.to)) =>
                    {
                        of
                    }
                    _ => return None,
                },
                (None, None) => return None,
            };
            let Value::Place(of) = of else {
                return None;
            };
            let from = program.copied_from(made, of.clone());
            if !from.place.steps.is_empty() {
                return None;
            }
            made = program.defined(from.read, from.place.local)?;
        }
        None
    }

    /// How the answer of a call stands to the limit that holds its answer within one that it is given.
    pub(crate) fn held(
        &self,
        spot: Spot,
        call: &Call<&'f str>,
        limit: &Limit<'f>,
    ) -> Sides {
        let named = |names: [&str; 2]| names.iter().any(|name| fits(name, call.to));
        let (above, below): (&[usize], &[usize]) = match () {
            () if named(["Ord::min", "cmp::min"]) => (&[], &[0, 1]),
            () if named(["Ord::max", "cmp::max"]) => (&[0, 1], &[]),
            () if fits("Ord::clamp", call.to) => (&[1], &[2]),
            () => return Sides::ANY,
        };
        let by = |at: &[usize], within: Sides| {
            let args = at.iter().filter_map(|at| call.args.get(*at));
            args.fold(Sides::ANY, |sides, arg| {
                sides.and(match self.stands(spot, arg, limit) {
                    Stands::So(other) => within.through(other),
                    Stands::Untold => Sides::ANY,
                })
            })
        };
        by(below, Sides::AT_MOST).and(by(above, Sides::AT_LEAST))
    }
}

/// What the branches are asked.
struct Asked<'a, 'f> {
    place: &'a Place<&'f str>,
    limit: Option<&'a Limit<'f>>,
    /// Where the value may become another one.
    changes: &'a [(Spot, Change)],
    /// The places that it is a copy of, each with where that may become another one.
    sources: &'a [(Copied<'f>, Vec<(Spot, Change)>)],
    /// The end of the block that branches.
    end: Spot,
}

impl<'f> Asked<'_, 'f> {
    /// Whether a value is the one that is asked about, and is so still at the branch, by what it is a copy of.
    fn is_it(&self, program: &Program<'f>, copies: &[Copied<'f>]) -> IsIt {
        let mut is_it = IsIt::No;
        for copied in copies {
            let code = &program.bodies[copied.read.body];
            if copied.place == *self.place {
                let stays = || {
                    let between = code.between((copied.read, self.end), self.changes);
                    matches!(between, Between::Nothing)
                };
                let is_one = !self.place.is_any_element();
                match is_one && (copied.lasts || stays()) {
                    true => return IsIt::Yes,
                    false => is_it = IsIt::Perhaps,
                }
            }
            for (source, changes) in self.sources {
                if copied.place != source.place {
                    continue;
                }
                let own = match copied.place.is_any_element() {
                    true => IsIt::Perhaps,
                    false if copied.lasts => IsIt::Yes,
                    false => code.is_same_at(source.read, copied.read, changes),
                };
                match own {
                    IsIt::Yes => return IsIt::Yes,
                    IsIt::Perhaps => is_it = IsIt::Perhaps,
                    IsIt::No => {}
                }
            }
        }
        is_it
    }
}

impl Code<'_> {
    /// Whether what lies in a place at one spot is what lies there at another one, whichever of them comes first.
    fn is_same_at(&self, one: Spot, other: Spot, changes: &[(Spot, Change)]) -> IsIt {
        let between = match self.between((one, other), changes) {
            Between::Untold => self.between((other, one), changes),
            between => between,
        };
        match between {
            Between::Nothing => IsIt::Yes,
            Between::Another => IsIt::No,
            Between::Perhaps | Between::Untold => IsIt::Perhaps,
        }
    }

    /// What happens to a place on the one way from a spot to another, by where it changes.
    fn between(&self, (from, to): (Spot, Spot), changes: &[(Spot, Change)]) -> Between {
        let (mut block, mut perhaps) = (to.block, false);
        for _ in self.blocks() {
            let is_first = block == from.block && (block != to.block || from.at <= to.at);
            let here = changes.iter().filter(|(at, _)| {
                at.block == block
                    && (block != to.block || at.at < to.at)
                    && (!is_first || at.at >= from.at)
            });
            for (_, change) in here {
                match change {
                    Change::Made => return Between::Another,
                    Change::Perhaps => perhaps = true,
                }
            }
            if is_first {
                return match perhaps {
                    true => Between::Perhaps,
                    false => Between::Nothing,
                };
            }
            let [before] = self.before(block) else {
                return Between::Untold;
            };
            block = *before;
        }
        Between::Untold
    }
}

impl Look {
    /// What both say together of a way that is out of either branch.
    fn or(&self, other: &Self) -> Self {
        match (self, other) {
            (Self::Looked(one), Self::Looked(other)) => Self::Looked(one.or(*other)),
            (Self::Untold(why), _) | (_, Self::Untold(why)) => {
                Self::Untold(Rc::clone(why))
            }
        }
    }
}

impl<'f> MadeOf<'f> {
    fn take(&mut self, other: &Self) {
        self.places.extend(other.places.iter().cloned());
        self.given |= other.given;
        self.called |= other.called;
        self.several |= other.several;
        self.decided |= other.decided;
        self.calculated |= other.calculated;
        self.held |= other.held;
        if self.untold.is_none() {
            self.untold.clone_from(&other.untold);
        }
    }

    fn takes_values(&mut self, values: &[Value<&'f str>]) {
        if values.iter().any(|value| matches!(value, Value::Untold(_))) {
            self.untold = Some("the facts do not tell what it is".to_owned());
        }
    }

    /// Takes in the write at a place of a block or the call at its end, and answers the values that it is given.
    fn takes_in<'c>(
        &mut self,
        program: &Program<'f>,
        block: &'c Block<&'f str>,
        at: usize,
    ) -> &'c [Value<&'f str>] {
        let values = match (block.writes.get(at), &block.end) {
            (Some(write), _) => {
                self.decided |= matches!(write.makes, Makes::Compared { .. });
                self.calculated |= write.makes == Makes::Computed;
                self.held |= matches!(write.makes, Makes::Made(path) if path.is_range());
                if write.makes == Makes::Untold {
                    self.untold = Some("the facts do not tell how it is made".to_owned());
                }
                &write.of
            }
            (None, End::Call(call)) => {
                self.takes_call(program, call);
                call.worked_with()
            }
            _ => return &[],
        };
        self.takes_values(values);
        values
    }

    fn takes_call(&mut self, program: &Program<'f>, call: &Call<&'f str>) {
        let rules = program.rules(call.real);
        // The language works the same out of the same, but where it asks somebody else or the clock.
        let alone = call.args.is_empty() && !fits("mem::size_of", call.to);
        self.called |= alone || rules.cell || rules.outside;
        self.decided |= call.decides() || !call.run.is_empty();
        let named = |names: &[&str]| names.iter().any(|name| fits(name, call.to));
        let of_numbers = call.real.split("::").nth(1) == Some("num");
        self.calculated |= of_numbers || named(&CALCULATES);
        self.held |= named(&HOLDS) || fits("RangeInclusive::new", call.real);
        // A conversion may run what a type of ours has for that.
        let ours = asks(call.real).is_none()
            && call.types.iter().any(|of| {
                of.is_empty() || program.run_by_others(of, call).next().is_some()
            });
        if call.dynamic || !is_language(call.real) || !call.run.is_empty() || ours {
            let name = if call.real.is_empty() {
                "a function that was handed on".to_owned()
            } else {
                short(call.real)
            };
            self.untold.get_or_insert(format!("{name} makes it"));
        }
    }
}

trait IsRange {
    /// Whether it names a range that ends before its end, by a path.
    fn is_range(&self) -> bool;
}

impl IsRange for &str {
    fn is_range(&self) -> bool {
        is_language(self) && ["Range", "RangeFrom"].contains(&last(self))
    }
}

trait Works<'f> {
    /// Whether it compares what it is given.
    fn decides(&self) -> bool;
    /// What its answer is worked out of: what lies at an index says nothing of that.
    fn worked_with(&self) -> &[Value<&'f str>];
}

impl<'f> Works<'f> for Call<&'f str> {
    fn worked_with(&self) -> &[Value<&'f str>] {
        let looks_up = ["Index::index", "IndexMut::index_mut"];
        match looks_up.iter().any(|name| fits(name, self.to)) {
            true => self.args.get(..1).unwrap_or_default(),
            false => &self.args,
        }
    }

    fn decides(&self) -> bool {
        let names = ["Ord::cmp", "PartialOrd::partial_cmp"];
        let tests = TESTS.iter().map(|(name, _)| *name);
        tests.chain(names).any(|name| fits(name, self.to))
    }
}

trait Lent {
    /// What it borrows, where `behind` asks for that.
    fn behind(&self, behind: bool) -> Self;
}

impl Lent for Place<&str> {
    fn behind(&self, behind: bool) -> Self {
        let mut place = self.clone();
        place.steps.extend(behind.then_some(Step::Behind));
        place
    }
}

impl Program<'_> {
    /// Where the one value that a local ever has is put into it.
    fn defined(&self, at: Spot, local: usize) -> Option<Spot> {
        let code = &self.bodies[at.body];
        code.written_once(local)?;
        let [(block, put)] = code.given_at(local) else {
            return None;
        };
        Some(Spot {
            block: *block,
            at: *put,
            ..at
        })
    }

    /// File and line of the branch at the end of a block.
    fn branch_told(&self, end: Spot) -> String {
        let before = end.at.checked_sub(1).map(|at| Spot { at, ..end });
        let start = Spot { at: 0, ..end };
        let calls = self.bodies[end.body].before(end.block);
        let call = calls
            .first()
            .map(|block| self.bodies[end.body].end_of(end.body, *block));
        let spots = [before, call, Some(start)].into_iter().flatten();
        let spot = spots.into_iter().find(|spot| self.line(*spot).is_some());
        self.told(spot.unwrap_or(end))
    }
}
