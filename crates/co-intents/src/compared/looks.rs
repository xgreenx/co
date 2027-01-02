//! Where a body branches by a value, and what each way out of the branch says of it.

use super::{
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
        fits,
        is_language,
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
    /// The value that lies in a place.
    Value(Copied<'f>),
    /// Which variant of an enum lies there.
    Variant(Copied<'f>),
    Untold,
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

    /// What each way out of a branch of `body` says of `place`, which may be another value behind each of `changes`.
    pub(crate) fn turns(
        &self,
        body: usize,
        place: &Place<&'f str>,
        limit: Option<&Limit<'f>>,
        changes: &[Spot],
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
                    if !self.is_it(asked, value, *behind, *at) {
                        continue;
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
            By::Value(copied) if asked.is_same(program, copied) => {
                let sides = match (number, asked.limit) {
                    (Some(number), Some(limit)) => limit.stands_number(program, number),
                    _ => return Some(Look::Looked(Sides::ANY)),
                };
                match sides == Sides::ANY {
                    true => told("it is one number there"),
                    false => Some(Look::Looked(sides)),
                }
            }
            By::Variant(copied) if asked.is_same(program, copied) => {
                Some(Look::Looked(Sides::ANY))
            }
            By::Value(Copied { place, .. }) => {
                match self.made_from(body, place).meets(asked.place) {
                    true => told(derived),
                    false => None,
                }
            }
            By::Variant(Copied { place, .. }) => {
                let of = self.made_from(body, place);
                let depth = asked.place.steps.len();
                let is_part = place.meets(asked.place) && place.steps.len() >= depth;
                match is_part || (of.decided && of.meets(asked.place)) {
                    true => told(derived),
                    false => None,
                }
            }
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
    ) -> bool {
        let Value::Place(place) = value else {
            return false;
        };
        asked.is_same(
            self.program,
            &self.program.copied_from(at, place.behind(behind)),
        )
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
            let copied = program.copied_from(at, place.clone());
            let is_whole = copied.place.steps.is_empty();
            let defined = is_whole
                .then(|| program.defined(copied.read, copied.place.local))
                .flatten();
            let Some(spot) = defined else {
                return By::Value(copied);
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
                        _ => By::Value(copied),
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
                    return By::Variant(program.copied_from(spot, of.clone()));
                }
                _ => return By::Value(copied),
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
            By::Value(copied) | By::Variant(copied) => often(&copied.place),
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

    /// Where a body branches by one of the things that something is worked out of.
    pub(crate) fn any_at(&self, body: usize, of: &MadeOf<'f>) -> Option<Spot> {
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
            By::Value(Copied { place, .. }) => meets(&self.made_from(body, &place)),
            By::Variant(Copied { place, .. }) => {
                let one = self.made_from(body, &place);
                one.decided && meets(&one)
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
        let mut calls = code.calls().filter(|(_, call)| call.decides());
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
        let Copied { place, read, .. } = program.copied_from(spot, place.behind(behind));
        if limit.lies_in(&place) {
            return Stands::So(Sides::SAME);
        }
        let Some(made) = program.defined(read, place.local) else {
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
    changes: &'a [Spot],
    /// The end of the block that branches.
    end: Spot,
}

impl<'f> Asked<'_, 'f> {
    /// Whether what was copied is the value that is asked about, and is the same still at the branch.
    fn is_same(&self, program: &Program<'f>, copied: &Copied<'f>) -> bool {
        copied.place == *self.place
            && (copied.lasts
                || self.is_unchanged(&program.bodies[copied.read.body], copied))
    }

    /// Whether one way alone leads from where it was read to the branch, and nothing on it may change the value.
    fn is_unchanged(&self, code: &Code<'f>, copied: &Copied<'f>) -> bool {
        let Copied { read, .. } = copied;
        let mut block = self.end.block;
        for _ in code.blocks() {
            let first = if block == read.block { read.at } else { 0 };
            let mut here = self.changes.iter().filter(|at| at.block == block);
            if here.any(|at| at.at >= first) {
                return false;
            }
            if block == read.block {
                return true;
            }
            let [before] = code.before(block) else {
                return false;
            };
            block = *before;
        }
        false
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
        if call.dynamic || !is_language(call.real) || !call.run.is_empty() {
            let name = if call.real.is_empty() {
                "a function that was handed on".to_owned()
            } else {
                short(call.real)
            };
            self.untold.get_or_insert(format!("{name} makes it"));
        }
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
