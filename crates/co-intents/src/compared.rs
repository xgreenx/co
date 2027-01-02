//! How a value stands to a limit at a place: what the branches on each way to it, and how it is made, say of that.
//!
//! A value is followed by plain copies alone, and so is the limit. Whatever is worked out of either is another value, and
//! what a comparison says of that one is not known of the first.

mod looks;
mod sides;

pub(crate) use sides::{
    Limit,
    Sides,
};

use crate::{
    bound::Left,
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
        proves,
        short,
    },
    origin::{
        Part,
        Rounds as _,
        Thing,
    },
    program::{
        Code,
        Program,
        Spot,
    },
    truth::Ways,
};
use looks::{
    HOLDS,
    Look,
    Looks,
    MadeOf,
};
use sides::Stands;
use std::{
    cell::RefCell,
    cmp::Ordering,
    collections::{
        BTreeSet,
        HashMap,
        HashSet,
    },
    hash::{
        Hash,
        Hasher,
    },
    rc::Rc,
};

/// How many ways to a block that differ in what they say are told apart.
const MOST: usize = 64;

/// What is asked of a value.
pub(crate) enum Wanted<'f> {
    /// That each way took a branch by it.
    Looked {
        /// Whether something else decides what becomes of it, as the length does of an index: one that the code fixes may be
        /// wrong too then.
        beside: bool,
    },
    /// That it stands so to the limit.
    Stands(Sides, Limit<'f>),
}

/// What is known of a value on one way.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Came {
    /// How it may stand to the limit.
    sides: Sides,
    /// Whether the way took a branch by it.
    looked: bool,
    from: Since,
    open: Open,
}

/// Since when the value is what it is.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Since {
    /// Its function was given it.
    Start,
    /// It was made there.
    Made(Spot),
}

/// Why more may be known of it than is told. Two ways are alike where both have a reason.
#[derive(Clone, Default)]
struct Open(Option<Rc<str>>);

impl Hash for Open {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.is_some().hash(state);
    }
}

impl PartialEq for Open {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}

impl Eq for Open {}

impl PartialOrd for Open {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Open {
    fn cmp(&self, other: &Self) -> Ordering {
        self.0.is_some().cmp(&other.0.is_some())
    }
}

impl Open {
    /// What `ways` say, and what waits to be asked of them, where no way may lead there for this reason.
    fn of<'p, 'f>(&self, ways: Ways<'p, 'f>, todo: &mut [Item<'f>]) -> Ways<'p, 'f> {
        let Some(why) = &self.0 else {
            return ways;
        };
        for one in todo {
            one.perhaps = self.clone();
        }
        let why = Rc::clone(why);
        ways.perhaps(move || why.to_string())
    }
}

impl Came {
    fn since(from: Since) -> Self {
        Self {
            sides: Sides::ANY,
            looked: false,
            from,
            open: Open::default(),
        }
    }

    fn opened(mut self, why: &Rc<str>) -> Self {
        self.open.0.get_or_insert_with(|| Rc::clone(why));
        self
    }

    /// The same behind a look at the value.
    fn behind(mut self, look: &Look) -> Self {
        match look {
            Look::Looked(sides) => {
                self.looked = true;
                self.sides = self.sides.and(*sides);
                self
            }
            Look::Untold(why) => self.opened(why),
        }
    }
}

/// A place of which it is asked what is known of a value there.
#[derive(Clone, PartialEq, Eq, Hash)]
struct Item<'f> {
    spot: Spot,
    place: Place<&'f str>,
    /// What is known already from behind that place.
    sides: Sides,
    /// Whether its function may run later than at that place.
    later: bool,
    /// Why no way may lead on to it, where one of a trait's function does.
    perhaps: Open,
}

/// What can happen to a value in a block.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    /// It is given something as a whole.
    Made,
    /// A part of it is, or whoever has a borrow of it may change it.
    Perhaps,
}

/// What a function of ours that is given a value does with it.
enum Inside {
    Nothing,
    /// Each of its ways takes a branch by it.
    Looks,
    Untold(Rc<str>),
}

/// The ways of one body for one value.
type Entered = Rc<Vec<BTreeSet<Came>>>;

/// A place in a body, as a key.
type At<'f> = (usize, Place<&'f str>);

/// What is known of values against one limit, for one line of a check.
pub(crate) struct Compared<'p, 'f> {
    program: &'p Program<'f>,
    wanted: Wanted<'f>,
    bound: Rc<Left>,
    looks: Looks<'p, 'f>,
    entered: RefCell<HashMap<At<'f>, Entered>>,
    /// What each function does inside with what it is given; none while that is worked out.
    inside: RefCell<HashMap<At<'f>, Option<Rc<Inside>>>>,
}

impl<'p, 'f> Compared<'p, 'f> {
    pub(crate) fn new(
        program: &'p Program<'f>,
        wanted: Wanted<'f>,
        bound: Rc<Left>,
    ) -> Self {
        Self {
            program,
            wanted,
            bound,
            looks: Looks::new(program),
            entered: RefCell::default(),
            inside: RefCell::default(),
        }
    }

    /// What all ways to `spot` say of `thing` there.
    pub(crate) fn of(&self, spot: Spot, thing: Thing<'p, 'f>) -> Ways<'p, 'f> {
        let mut todo = Vec::new();
        let mut ways = match (thing, self.program.to(spot)) {
            (Thing::Value(value, steps), _) => {
                self.part_of(spot, value, (&steps, Sides::ANY), &mut todo)
            }
            (Thing::Written, Some(to)) => self.made(spot, to, Sides::ANY, &mut todo),
            (Thing::Written, None) => {
                Ways::open(|| "the facts do not tell what it is given".to_owned())
            }
        };
        let mut asked = HashSet::new();
        while let Some(item) = todo.pop() {
            if !asked.insert(item.clone()) {
                continue;
            }
            self.bound
                .take(1 + self.program.bodies[item.spot.body].blocks().len() / 64);
            if self.bound.is_over() {
                ways.add(Ways::open(|| Left::WHY.to_owned()));
                return ways;
            }
            ways.add(self.item(&item, &mut todo));
        }
        ways
    }

    /// What is known of a value at a place, which waits in `todo` where it lies in one.
    fn value(
        &self,
        spot: Spot,
        value: &Value<&'f str>,
        sides: Sides,
        todo: &mut Vec<Item<'f>>,
    ) -> Ways<'p, 'f> {
        match value {
            Value::Place(place) => {
                todo.push(Item {
                    spot,
                    place: place.clone(),
                    sides,
                    later: false,
                    perhaps: Open::default(),
                });
                Ways::default()
            }
            Value::Fixed(_) | Value::Named(_) => self.fixed(spot, value, sides),
            Value::Function(_) | Value::Untold(_) => {
                Ways::open(|| "the facts do not tell what it is".to_owned())
            }
        }
    }

    /// The same of one that the code fixes.
    fn fixed(&self, spot: Spot, value: &Value<&'f str>, sides: Sides) -> Ways<'p, 'f> {
        let told = match value {
            Value::Fixed(text) => (*text).to_owned(),
            Value::Named(path) => short(path),
            _ => String::new(),
        };
        let (asked, limit) = match &self.wanted {
            Wanted::Looked { beside: false } => {
                return Ways::yes(move || format!("it is the fixed value {told}"));
            }
            Wanted::Looked { beside: true } => {
                return Ways::open(move || {
                    format!("it is the fixed value {told}, and something else decides")
                });
            }
            Wanted::Stands(asked, limit) => (asked, limit),
        };
        match self.looks.stands(spot, value, limit) {
            Stands::So(own) if own.and(sides).is_within(*asked) => {
                Ways::yes(move || format!("it is the fixed value {told}"))
            }
            Stands::So(_) => Ways::no(move || format!("it is the fixed value {told}")),
            Stands::Untold => {
                Ways::open(move || format!("how {told} stands to the limit is not told"))
            }
        }
    }

    fn is_met(&self, came: &Came) -> bool {
        match &self.wanted {
            Wanted::Looked { .. } => came.looked,
            Wanted::Stands(asked, _) => came.sides.is_within(*asked),
        }
    }

    fn item(&self, item: &Item<'f>, todo: &mut Vec<Item<'f>>) -> Ways<'p, 'f> {
        let links = self.program.copies(item.spot, item.place.clone());
        let is_limit = match &self.wanted {
            Wanted::Looked { .. } => false,
            Wanted::Stands(_, limit) => links.iter().any(|one| limit.lies_in(&one.place)),
        };
        // What may change is asked for by the copy of it, and what it was before that by the write that made the copy.
        let place = links.iter().rev().find(|one| one.is_settled());
        let place = place.map_or_else(|| item.place.clone(), |one| one.place.clone());
        let at = item.spot;
        let changes = self.changes(at.body, &place);
        let mut all = Ways::default();
        let first = todo.len();
        for came in &self.entered(at.body, &place)[at.block] {
            let mut came = came.clone();
            for (spot, change) in &changes {
                if spot.block == at.block && spot.at < at.at {
                    came = self.changed(came, *spot, *change);
                }
            }
            came.sides = came.sides.and(item.sides);
            if is_limit {
                came.sides = came.sides.and(Sides::SAME);
            }
            if self.is_met(&came) {
                all.add(Ways::yes(|| "each way to it says so".to_owned()));
                continue;
            }
            if let Some(why) = came.open.0 {
                all.add(Ways::open(move || why.to_string()));
                continue;
            }
            if let Wanted::Stands(asked, _) = &self.wanted
                && came.sides.without(Sides::NEITHER).is_within(*asked)
            {
                all.add(Ways::open(|| {
                    "it may be neither less nor more, as a float that is no number"
                        .to_owned()
                }));
                continue;
            }
            let before = todo.len();
            let ways = match came.from {
                Since::Start => self.given(at.body, &place, came.sides, todo),
                Since::Made(spot) => self.made(spot, &place, came.sides, todo),
            };
            for one in &mut todo[before..] {
                one.later |= item.later;
            }
            all.add(match item.later {
                true => ways.doubted(|| {
                    "a closure takes it, and may run behind a look at it".to_owned()
                }),
                false => ways,
            });
        }
        item.perhaps.of(all, &mut todo[first..])
    }

    /// Where a place of a body may become another value, in the order of the code.
    fn changes(&self, body: usize, place: &Place<&'f str>) -> Vec<(Spot, Change)> {
        let code = &self.program.bodies[body];
        let mut changes = Vec::new();
        for (block, at) in code.given_at(place.local).iter().copied() {
            let spot = Spot { body, block, at };
            if let Some(to) = self.program.to(spot).filter(|to| to.meets(place)) {
                let whole = to.steps.len() <= place.steps.len()
                    && !to.steps.contains(&Step::Element);
                changes.push((spot, if whole { Change::Made } else { Change::Perhaps }));
            }
        }
        for (block, at, write) in code.writes() {
            let to = code.borrowed(&write.to);
            if to.is_some_and(|to| to.meets(place)) {
                changes.push((Spot { body, block, at }, Change::Perhaps));
            }
        }
        let lent = code.lent().iter().filter(|lent| lent.place.meets(place));
        changes.extend(lent.map(|lent| (code.end_of(body, lent.block), Change::Perhaps)));
        let perhaps = code.perhaps(place.local).iter();
        let perhaps = perhaps.filter(|(_, of)| of.meets(place));
        changes.extend(perhaps.map(|(at, _)| (Spot { body, ..*at }, Change::Perhaps)));
        changes.sort_by_key(|(spot, _)| *spot);
        changes
    }

    fn changed(&self, came: Came, spot: Spot, change: Change) -> Came {
        match change {
            Change::Made => Came::since(Since::Made(spot)),
            Change::Perhaps => {
                let at = self.program.told(spot);
                let why = format!("it may be changed at {at}");
                Came::since(came.from).opened(&why.into())
            }
        }
    }

    /// What the ways of a body say of `place` at the start of each block.
    fn entered(&self, body: usize, place: &Place<&'f str>) -> Entered {
        let key = (body, place.clone());
        if let Some(known) = self.entered.borrow().get(&key) {
            return Rc::clone(known);
        }
        let code = &self.program.bodies[body];
        self.bound.take(1 + code.blocks().len() / 64);
        let changes = self.changes(body, place);
        let limit = match &self.wanted {
            Wanted::Looked { .. } => None,
            Wanted::Stands(_, limit) => Some(limit),
        };
        let start = Spot {
            body,
            block: 0,
            at: 0,
        };
        let links = self.program.copies(start, place.clone()).into_iter();
        let sources = links.skip(1).map(|one| {
            let changes = self.changes(body, &one.place);
            (one, changes)
        });
        let sources: Vec<_> = sources.collect();
        let turns = self.looks.turns(body, (place, &changes), limit, &sources);
        let mut all = vec![BTreeSet::new(); code.blocks().len()];
        let first = Came::since(Since::Start);
        all[0].insert(first.clone());
        let mut todo = vec![(0, first)];
        while let Some((block, mut came)) = todo.pop() {
            let here = changes.iter().filter(|(spot, _)| spot.block == block);
            let end = code.blocks()[block].writes.len();
            let (writes, call): (Vec<(Spot, Change)>, Vec<_>) =
                here.copied().partition(|(at, _)| at.at < end);
            for (spot, change) in writes {
                came = self.changed(came, spot, change);
            }
            came = self.past_call(body, block, place, came);
            for (spot, change) in call {
                came = self.changed(came, spot, change);
            }
            if !turns.is_empty()
                && let Some(why) = self.looks.keeps(body, block)
            {
                came = came.opened(&why);
            }
            for next in code.next(block) {
                let came = match turns.get(&(block, next)) {
                    Some(look) => came.clone().behind(look),
                    None => came.clone(),
                };
                let came = match all[next].len() >= MOST && !all[next].contains(&came) {
                    true => Came::since(Since::Start)
                        .opened(&"too many ways lead to it".into()),
                    false => came,
                };
                if all[next].insert(came.clone()) {
                    todo.push((next, came));
                }
            }
        }
        let all = Rc::new(all);
        self.entered.borrow_mut().insert(key, Rc::clone(&all));
        all
    }

    /// The same way behind the call at the end of a block, which may look at the value inside.
    fn past_call(
        &self,
        body: usize,
        block: usize,
        place: &Place<&'f str>,
        came: Came,
    ) -> Came {
        let code = &self.program.bodies[body];
        let End::Call(call) = &code.blocks()[block].end else {
            return came;
        };
        let spot = code.end_of(body, block);
        if is_language(call.real) && !call.dynamic {
            let of = call.args.first().filter(|_| proves(call.real).is_some());
            let Some(Value::Place(of)) = of else {
                return came;
            };
            // What lies in the case is no look at it, what the case was worked out of is one.
            let is_by = !of.meets(place)
                && self.looks.is_of(body, &Value::Place(of.clone()), place);
            return match is_by {
                true => {
                    let (name, at) = (short(call.real), self.program.told(spot));
                    came.opened(&format!("{name} may end the program by it, {at}").into())
                }
                false => came,
            };
        }
        call.args.iter().enumerate().fold(came, |came, (at, arg)| {
            match &*self.looked_at_in(spot, call, at, (arg, place)) {
                Inside::Nothing => came,
                Inside::Looks => came.behind(&Look::Looked(Sides::ANY)),
                Inside::Untold(why) => came.opened(why),
            }
        })
    }

    /// What a call does with `place`, which its argument with this number may be or hold.
    fn looked_at_in(
        &self,
        spot: Spot,
        call: &Call<&'f str>,
        at: usize,
        (arg, place): (&Value<&'f str>, &Place<&'f str>),
    ) -> Rc<Inside> {
        let program = self.program;
        let given = match arg {
            Value::Place(arg) => program.given_from(spot, arg.clone()),
            _ => return Rc::new(Inside::Nothing),
        };
        let (given, borrowed) = given;
        let untold = |what: &str| {
            let why = format!("{} {what}, {}", short(call.real), program.told(spot));
            Rc::new(Inside::Untold(why.into()))
        };
        if !given.meets(place) {
            return match self.looks.is_of(spot.body, arg, place) {
                true => {
                    untold("is given something worked out of it, and may look at that")
                }
                false => Rc::new(Inside::Nothing),
            };
        }
        let Some(rest) = place.steps.get(given.steps.len()..) else {
            return untold("is given a part of it, and may look at that");
        };
        let Some(body) = program.body(spot.body, call.real) else {
            return untold("is given it, and was not read");
        };
        let code = &program.bodies[body];
        if call.dynamic || code.is_closure() || program.is_async(body) {
            return untold("is given it, and may look at it");
        }
        let behind = borrowed.then_some(Step::Behind);
        let inner = Place {
            local: at + 1,
            steps: behind.into_iter().chain(rest.iter().cloned()).collect(),
        };
        self.inside(body, inner)
    }

    /// What a function of ours does with what it is given as `place`.
    fn inside(&self, body: usize, place: Place<&'f str>) -> Rc<Inside> {
        let untold = || {
            let name = short(self.program.bodies[body].facts.path);
            let why = format!(
                "{name} looks at it inside, and what comes of that is not followed"
            );
            Rc::new(Inside::Untold(why.into()))
        };
        let key = (body, place);
        let known = self.inside.borrow().get(&key).cloned();
        match known {
            Some(Some(known)) => return known,
            // It runs itself.
            Some(None) => return untold(),
            None => {}
        }
        if self.bound.is_over() {
            return untold();
        }
        self.inside.borrow_mut().insert(key.clone(), None);
        let entered = self.entered(body, &key.1);
        let code = &self.program.bodies[body];
        let blocks = code.blocks().iter().zip(&*entered);
        let ends = blocks.filter(|(block, _)| matches!(block.end, End::Return));
        let ends: Vec<&Came> = ends.flat_map(|(_, came)| came).collect();
        let looked = |came: &Came| {
            came.looked || came.sides != Sides::ANY || came.open.0.is_some()
        };
        let any =
            entered.iter().flatten().any(looked) || self.looks.compares(body, &key.1);
        let each = ends.iter().all(|came| came.looked && came.open.0.is_none());
        let inside = match &self.wanted {
            _ if !any => Rc::new(Inside::Nothing),
            Wanted::Looked { .. } if each => Rc::new(Inside::Looks),
            _ => untold(),
        };
        self.inside
            .borrow_mut()
            .insert(key, Some(Rc::clone(&inside)));
        inside
    }

    /// What is known of something that a body is given.
    fn given(
        &self,
        body: usize,
        place: &Place<&'f str>,
        sides: Sides,
        todo: &mut Vec<Item<'f>>,
    ) -> Ways<'p, 'f> {
        let program = self.program;
        let code = &program.bodies[body];
        if place.local == 0 || place.local > code.facts.args {
            return Ways::open(|| "it is set nowhere that the facts show".to_owned());
        }
        if code.is_closure() {
            return self.taken(body, place, sides, todo);
        }
        let name = short(code.facts.path);
        let (callers, unseen) = program.runs_of(body);
        if let Some(why) = unseen {
            return Ways::open(move || why.clone());
        }
        if callers.is_empty() {
            let given = code.given(place.local);
            return Ways::no(move || {
                format!("{name} is given {given}, and no way to it says so")
            });
        }
        let mut all = Ways::default();
        for &caller in callers.sure.iter().chain(&callers.perhaps) {
            let args = program.call(caller).map_or(&[][..], |call| &call.args);
            let first = todo.len();
            let ways = match args.get(place.local - 1) {
                Some(arg) => self.part_of(caller, arg, (&place.steps, sides), todo),
                None => {
                    Ways::open(|| "the facts do not tell what it is given".to_owned())
                }
            };
            let by = callers.perhaps.contains(&caller);
            let by = Open(by.then(|| program.by_trait(caller, body).into()));
            all.add(by.of(ways, &mut todo[first..]));
        }
        all
    }

    /// What is known of `steps` into a value.
    fn part_of(
        &self,
        spot: Spot,
        value: &Value<&'f str>,
        (steps, sides): (&[Step<&'f str>], Sides),
        todo: &mut Vec<Item<'f>>,
    ) -> Ways<'p, 'f> {
        match value {
            Value::Place(place) => {
                let steps = [&place.steps, steps].concat();
                let place = Place {
                    local: place.local,
                    steps,
                };
                let place = place.without_rounds();
                self.value(spot, &Value::Place(place), sides, todo)
            }
            value => self.value(spot, value, sides, todo),
        }
    }

    /// What is known of something that a closure or a future took from around it.
    fn taken(
        &self,
        closure: usize,
        place: &Place<&'f str>,
        sides: Sides,
        todo: &mut Vec<Item<'f>>,
    ) -> Ways<'p, 'f> {
        let program = self.program;
        let code = &program.bodies[closure];
        let steps = place.steps.strip_prefix(&[Step::Behind]);
        let steps = steps.unwrap_or(&place.steps);
        let made = program.maker(closure);
        let made = made.and_then(|spot| Some((spot, program.write(spot)?)));
        let ([Step::Part(at), rest @ ..], 1, Some((spot, write))) =
            (steps, place.local, made)
        else {
            let why = match code.facts.kind {
                Kind::Async => "whoever waits for the future gives it",
                _ => "whoever runs the closure gives it",
            };
            return Ways::open(move || why.to_owned());
        };
        let Some(value) = write.of.get(*at).filter(|_| !code.sets(place)) else {
            return Ways::open(|| {
                "an earlier run of the closure may have changed it".to_owned()
            });
        };
        let before = todo.len();
        let ways = self.part_of(spot, value, (rest, sides), todo);
        for one in &mut todo[before..] {
            one.later = true;
        }
        ways
    }

    /// What is known of `place` by how it was made at `spot`.
    fn made(
        &self,
        spot: Spot,
        place: &Place<&'f str>,
        sides: Sides,
        todo: &mut Vec<Item<'f>>,
    ) -> Ways<'p, 'f> {
        let program = self.program;
        let Some(write) = program.write(spot) else {
            return match program.call(spot) {
                Some(call) => self.answered(spot, call, (place, sides), todo),
                None => Ways::open(|| "the facts do not tell how it is made".to_owned()),
            };
        };
        let rest = &place.steps[write.to.steps.len()..];
        match (&write.makes, rest, write.of.as_slice()) {
            (Makes::Borrow, [Step::Behind, rest @ ..], [value])
            | (Makes::Same | Makes::Borrow, rest, [value]) => {
                return self.part_of(spot, value, (rest, sides), todo);
            }
            (Makes::Tuple, [Step::Part(at), rest @ ..], of) if *at < of.len() => {
                return self.part_of(spot, &of[*at], (rest, sides), todo);
            }
            (Makes::Made(path), [_, ..], of) => match program.part(path, rest) {
                Part::At(at, rest) if at < of.len() => {
                    return self.part_of(spot, &of[at], (rest, sides), todo);
                }
                // No way comes here with another variant.
                Part::Another => return Ways::default(),
                Part::At(..) | Part::Whole => {}
            },
            _ => {}
        }
        let mut of = self.looks.made_of(spot.body, &write.of);
        of.calculated |= write.makes == Makes::Computed;
        self.worked_out(spot, &of)
    }

    /// The same of what a call answers.
    fn answered(
        &self,
        spot: Spot,
        call: &Call<&'f str>,
        (place, sides): (&Place<&'f str>, Sides),
        todo: &mut Vec<Item<'f>>,
    ) -> Ways<'p, 'f> {
        let rest = &place.steps[call.result.steps.len()..];
        if let Wanted::Stands(asked, limit) = &self.wanted {
            let own = match rest {
                [] if limit.is_answer(call) => Sides::SAME,
                [] => self.looks.held(spot, call, limit),
                _ => self.looks.counted(spot, call, limit),
            };
            if own.and(sides).is_within(*asked) {
                let made = short(call.real);
                return Ways::yes(move || format!("{made} makes it so"));
            }
        }
        let holds = HOLDS.iter().any(|name| fits(name, call.to));
        if holds && rest.is_empty() && matches!(self.wanted, Wanted::Looked { .. }) {
            return Ways::yes(|| "it is the smaller or the larger of two".to_owned());
        }
        // A number in a larger type is the same number, and what a type of ours makes of it may be another one.
        let copies = ["Clone::clone", "From::from", "Into::into"];
        let copies = copies.iter().any(|name| fits(name, call.to));
        let copies = copies && is_language(call.real) && call.types.is_empty();
        if let ([arg], true) = (call.args.as_slice(), copies) {
            let behind = fits("Clone::clone", call.to).then_some(Step::Behind);
            let rest: Vec<_> = behind.into_iter().chain(rest.iter().cloned()).collect();
            return self.part_of(spot, arg, (&rest, sides), todo);
        }
        // The smaller of two that nothing bounds is as free as they are.
        let of = match holds && rest.is_empty() {
            true => self.looks.made_of(spot.body, &call.args),
            false => self.looks.answer_of(spot.body, call),
        };
        self.worked_out(spot, &of)
    }

    /// What is known of something that is worked out of others: nothing where nobody looked at those either.
    fn worked_out(&self, spot: Spot, of: &MadeOf<'f>) -> Ways<'p, 'f> {
        let program = self.program;
        let at = program.told(spot);
        if let Some(by) = &of.untold {
            let why = format!("{by}, which may have looked at it, {at}");
            return Ways::open(move || why.clone());
        }
        if of.is_fixed() {
            return match self.wanted {
                Wanted::Looked { beside: false } => {
                    Ways::yes(|| "it is worked out of fixed values".to_owned())
                }
                Wanted::Looked { beside: true } | Wanted::Stands(..) => {
                    Ways::open(move || {
                        format!(
                            "it is worked out at {at}, and what it comes to is not told"
                        )
                    })
                }
            };
        }
        let is_bound = match self.wanted {
            Wanted::Looked { .. } => of.held,
            Wanted::Stands(..) => of.held || of.calculated,
        };
        if is_bound {
            return Ways::open(move || {
                format!("it is worked out at {at}, and what it comes to is not told")
            });
        }
        let (callers, unseen) = program.runs_of(spot.body);
        if of.given && (unseen.is_some() || !callers.is_empty()) {
            return Ways::open(move || {
                format!("it is worked out at {at} of what its function is given")
            });
        }
        if let Some(look) = self.looks.any_at(spot, of) {
            let look = program.told(look);
            return Ways::open(move || {
                format!("it is worked out at {at} of something that is looked at, {look}")
            });
        }
        Ways::no(move || format!("it is made at {at}, and no way from there says so"))
    }
}

impl<'f> Code<'f> {
    /// Whether what lies in a place is the same as long as its local is.
    pub(crate) fn lasts(&self, place: &Place<&'f str>) -> bool {
        if self.written_once(place.local).is_none() {
            return false;
        }
        let behind = place.steps.iter().position(|step| *step == Step::Behind);
        match behind {
            None => true,
            // Behind a borrow that changes nothing all stays, whatever lies between.
            Some(0) => !self.locals()[place.local].may_change,
            Some(_) => false,
        }
    }
}

/// A place that holds the same value as another one that is a plain copy of it, or that other one itself.
pub(crate) struct Copied<'f> {
    pub(crate) place: Place<&'f str>,
    /// The last spot at which that is known to be the same.
    pub(crate) read: Spot,
    /// Whether it never becomes another value.
    pub(crate) lasts: bool,
}

impl Copied<'_> {
    /// Whether it holds one value as long as its function runs: which element of a list is meant is not told.
    fn is_settled(&self) -> bool {
        self.lasts && !self.place.is_any_element()
    }
}

trait AnyElement {
    /// Whether it may be one element of a list as well as another.
    fn is_any_element(&self) -> bool;
}

impl AnyElement for Place<&str> {
    fn is_any_element(&self) -> bool {
        self.steps.contains(&Step::Element)
    }
}

impl<'f> Program<'f> {
    /// `place` at `spot`, then what that is a plain copy of, and so on, as far as each stays what it is.
    pub(crate) fn copies(&self, spot: Spot, place: Place<&'f str>) -> Vec<Copied<'f>> {
        let code = &self.bodies[spot.body];
        let first = Copied {
            lasts: code.lasts(&place),
            place,
            read: spot,
        };
        let (mut all, mut at) = (vec![first], spot);
        // Each local is written once here, so a way through more of them than there are leads in a circle.
        for _ in code.locals() {
            let Some(last) = all.last().filter(|last| last.lasts) else {
                break;
            };
            let Some((written, place)) = self.copy(at, &last.place) else {
                break;
            };
            // What a borrow leads to stays as it is while somebody has the borrow, and may change once a copy was made of it.
            let read = match last.place.steps.first() {
                Some(Step::Behind) => last.read,
                _ => written,
            };
            let lasts = code.lasts(&place);
            all.push(Copied { place, read, lasts });
            at = written;
        }
        all
    }

    /// The last one of [`Program::copies`].
    pub(crate) fn copied_from(&self, spot: Spot, place: Place<&'f str>) -> Copied<'f> {
        let last = self.copies(spot, place.clone()).pop();
        last.unwrap_or(Copied {
            place,
            read: spot,
            lasts: false,
        })
    }

    /// The write that makes `place` a copy of another one, and that one.
    fn copy(&self, at: Spot, place: &Place<&'f str>) -> Option<(Spot, Place<&'f str>)> {
        let code = &self.bodies[at.body];
        let (block, behind) = code.written_once(place.local)?;
        let spot = Spot {
            block,
            at: behind.checked_sub(1)?,
            ..at
        };
        let write = self.write(spot)?;
        let steps = place.steps.as_slice();
        let (value, rest) = match (&write.makes, steps, write.of.as_slice()) {
            (Makes::Borrow, [Step::Behind, rest @ ..], [value])
            | (Makes::Same, rest, [value]) => (value, rest),
            (Makes::Tuple, [Step::Part(at), rest @ ..], of) => (of.get(*at)?, rest),
            (Makes::Made(path), [_, ..], of) => match self.part(path, steps) {
                Part::At(at, rest) => (of.get(at)?, rest),
                Part::Another | Part::Whole => return None,
            },
            _ => return None,
        };
        let Value::Place(from) = value else {
            return None;
        };
        let steps = [from.steps.as_slice(), rest].concat();
        let local = from.local;
        Some((spot, Place { local, steps }))
    }

    /// The place that is given where `place` is, also as a borrow of it, and whether it is one.
    fn given_from(&self, spot: Spot, place: Place<&'f str>) -> (Place<&'f str>, bool) {
        let place = self.copied_from(spot, place).place;
        let code = &self.bodies[spot.body];
        let borrowed = || {
            let (block, behind) = code.written_once(place.local)?;
            let at = behind.checked_sub(1)?;
            let spot = Spot { block, at, ..spot };
            let write = self.write(spot)?;
            match (&write.makes, write.of.as_slice()) {
                (Makes::Borrow, [Value::Place(of)]) if place.steps.is_empty() => {
                    Some(self.copied_from(spot, of.clone()).place)
                }
                _ => None,
            }
        };
        match borrowed() {
            Some(of) => (of, true),
            None => (place, false),
        }
    }
}
