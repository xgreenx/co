//! What a value is made of.
//!
//! Each place that a value goes through has a set of ways, which grows with what it is made from: a place that is written
//! in two branches has the ways of both, an argument those of all callers, a field those of all places that set it. All
//! sets start empty and grow until none does any more, so a loop or a recursion adds nothing of its own. What a set is made
//! from is looked at first, and no further than it takes to settle it; where that grows later, the set is made anew.

use co_facts::flow::CUT;

use crate::{
    answer::At,
    bound::Left,
    facts::{
        Call,
        End,
        Kind,
        Makes,
        Place,
        Step,
        Value,
        Write,
    },
    names::{
        self,
        Answers,
        Inside,
        Leaves,
        Rules,
        Runs,
        fits,
        is_language,
        short,
    },
    program::{
        Code,
        Program,
        Spot,
        Used,
    },
    text::Does,
    truth::{
        Steps,
        Ways,
    },
};
use indexmap::IndexSet;
use std::{
    collections::{
        BTreeSet,
        HashMap,
        HashSet,
    },
    ops::Range,
    rc::Rc,
};

/// How many looks may be begun inside of one another; what comes deeper waits for its turn.
const INSIDE: usize = 100;

/// What a check asks the source of.
#[derive(Clone)]
pub(crate) enum Thing<'p, 'f> {
    /// What the steps into a value lead to.
    Value(&'p Value<&'f str>, Vec<Step<&'f str>>),
    /// What is set at the spot.
    Written,
}

/// A function that a call is handed.
enum Handed<'p, 'f> {
    /// One that was read, and what it gives back.
    Read(Ways<'p, 'f>),
    /// One of the language.
    Language(&'f str, Rules),
    /// It is not told which one.
    Untold,
}

impl<'p, 'f: 'p> Handed<'p, 'f> {
    /// What it makes of `given`, which the function `by` of the language gives it.
    fn makes(self, by: &'f str, given: Ways<'p, 'f>) -> Ways<'p, 'f> {
        let mut back = match self {
            Self::Read(back) => back,
            Self::Language(path, rules) => {
                let why =
                    move || format!("{} answers what {} makes", short(by), short(path));
                return match rules.answers {
                    _ if rules.cell || rules.outside => Ways::open(why),
                    Answers::All | Answers::First => given,
                    Answers::Piece | Answers::One => given.one_piece(why),
                    Answers::Nothing | Answers::Untold => given.unsure(why),
                };
            }
            Self::Untold => {
                return Ways::open(move || {
                    format!("the function that {} is handed is not told", short(by))
                });
            }
        };
        let mixed = back.lacks() && (back.may_hold() || back.is_open());
        let given = match back.takes_a_piece() {
            true => given.one_piece(move || {
                format!("the closure of {} reads one piece", short(by))
            }),
            false => given,
        };
        if !back.take_given().is_empty() {
            back.fill(given);
        }
        match mixed {
            true => back.unsure_all(move || {
                format!("{} may answer what its closure makes", short(by))
            }),
            false => back,
        }
    }
}

/// Where a value may come from.
#[derive(Debug, Default)]
pub(crate) struct Source<'f> {
    /// The answer of one of these functions.
    calls: BTreeSet<&'f str>,
    /// One of these structs or variants.
    makes: BTreeSet<&'f str>,
    /// What is read from one of these fields.
    reads: BTreeSet<&'f str>,
    /// What is put into one of these fields, whatever it is made of.
    sets: BTreeSet<&'f str>,
    /// What one of these bodies is given as the local with the number beside it.
    given: BTreeSet<(usize, usize)>,
    /// What others set that the facts do not hold, as the check says: nothing here made it.
    set_outside: BTreeSet<(usize, usize)>,
    /// One of these constants.
    consts: BTreeSet<&'f str>,
    /// Any constant.
    fixed: bool,
}

impl<'f> Source<'f> {
    /// Takes in what is done to what has these paths.
    pub(crate) fn add(&mut self, does: Does, of: BTreeSet<&'f str>) {
        let known = match does {
            Does::Call => &mut self.calls,
            Does::Make => &mut self.makes,
            Does::Set => &mut self.sets,
            Does::Read => &mut self.reads,
        };
        known.extend(of);
    }

    /// The same, where whoever is not read sets these.
    pub(crate) fn beside(mut self, set_outside: &BTreeSet<(usize, usize)>) -> Self {
        self.set_outside.extend(set_outside);
        self
    }

    /// Takes in what bodies are given, each with the number of the local.
    pub(crate) fn give(&mut self, given: impl IntoIterator<Item = (usize, usize)>) {
        self.given.extend(given);
    }

    pub(crate) fn of_constants(consts: BTreeSet<&'f str>) -> Self {
        Self {
            consts,
            ..Self::default()
        }
    }

    pub(crate) fn fixed() -> Self {
        Self {
            fixed: true,
            ..Self::default()
        }
    }

    /// Takes in what another names.
    pub(crate) fn join(&mut self, other: Self) {
        let Self {
            calls,
            makes,
            reads,
            sets,
            given,
            set_outside,
            consts,
            fixed,
        } = other;
        self.calls.extend(calls);
        self.makes.extend(makes);
        self.reads.extend(reads);
        self.sets.extend(sets);
        self.given.extend(given);
        self.set_outside.extend(set_outside);
        self.consts.extend(consts);
        self.fixed |= fixed;
    }
}

impl Source<'_> {
    fn is_answer(&self, call: &Call<&str>) -> bool {
        self.calls.contains(call.to) || self.calls.contains(call.real)
    }
}

/// Who gives a body its arguments.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Given {
    /// Each of its callers.
    Callers,
    /// Whoever asks: the ways tell which arguments they hang on, and each call fills in its own.
    Asker,
}

/// A call, as it is asked about.
#[derive(Clone, Copy)]
struct Asker<'p, 'f> {
    frame: Frame,
    spot: Spot,
    call: &'p Call<&'f str>,
}

impl Inside {
    /// The way to the thing and `rest` into it.
    fn steps<'f>(&self, rest: &[Step<&'f str>]) -> Vec<Step<&'f str>> {
        let to = [Step::Variant(self.variant), Step::Field(self.field)];
        let behind = self.behind.then_some(Step::Behind);
        behind
            .into_iter()
            .chain(to)
            .chain(rest.iter().cloned())
            .collect()
    }
}

/// A body, and who gives it its arguments.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Frame {
    body: usize,
    given: Given,
}

pub(crate) trait Rounds {
    /// The same place, where a step into a field that comes again counts once: a type that holds itself is taken for one
    /// at each depth, or a way into it would have no end.
    fn without_rounds(self) -> Self;
}

impl Rounds for Place<&str> {
    fn without_rounds(mut self) -> Self {
        let mut at = 0;
        while let Some(step) = self.steps.get(at) {
            let again = match step {
                Step::Field(_) => self.steps.iter().rposition(|other| other == step),
                Step::Behind | Step::Variant(_) | Step::Part(_) | Step::Element => None,
            };
            if let Some(last) = again {
                self.steps.drain(at..last);
            }
            at += 1;
        }
        self
    }
}

/// What has a set of ways.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Look<'f> {
    /// What a check asks about one place, by its turn.
    Asked(usize),
    /// A place as it is at a spot, in a frame.
    Place(Frame, Spot, Place<&'f str>),
    /// A field in all places that set it, with the steps from there on.
    Field(&'f str, Vec<Step<&'f str>>),
}

/// All that is known of where values come from, for one source.
pub(crate) struct Origin<'p, 'f> {
    program: &'p Program<'f>,
    source: Source<'f>,
    /// Each has the number of its place here.
    looks: IndexSet<Look<'f>>,
    ways: Vec<Ways<'p, 'f>>,
    /// For each look those that are made from it.
    rests: Vec<Vec<usize>>,
    /// The look that is worked out.
    now: Option<usize>,
    todo: Vec<usize>,
    /// How many looks are begun and not ended.
    begun: usize,
    /// What is left for all that the check asks.
    bound: Rc<Left>,
    /// Whether a look waits in `todo`.
    waits: Vec<bool>,
    /// Whether a place is put together in its own body.
    near: HashMap<(Spot, Place<&'f str>), bool>,
    /// Where that goes which others give, once it is asked about.
    brought: Option<Brought<'f>>,
}

impl<'p, 'f> Origin<'p, 'f> {
    pub(crate) fn new(
        program: &'p Program<'f>,
        source: Source<'f>,
        bound: Rc<Left>,
    ) -> Self {
        Self {
            program,
            source,
            looks: IndexSet::new(),
            ways: Vec::new(),
            rests: Vec::new(),
            now: None,
            todo: Vec::new(),
            begun: 0,
            bound,
            waits: Vec::new(),
            near: HashMap::new(),
            brought: None,
        }
    }

    /// Takes in what another source names.
    pub(crate) fn join(&mut self, other: Self) {
        self.source.join(other.source);
    }

    /// The ways of `thing` as it is at `spot`.
    pub(crate) fn of(&mut self, spot: Spot, thing: Thing<'p, 'f>) -> Ways<'p, 'f> {
        if self.bound.is_over() {
            return Ways::open(|| Left::WHY.to_owned());
        }
        let frame = Frame {
            body: spot.body,
            given: Given::Callers,
        };
        let asked = self.looks.len();
        self.looks.insert(Look::Asked(asked));
        self.ways.push(Ways::default());
        self.rests.push(Vec::new());
        self.waits.push(false);
        self.now = Some(asked);
        self.thing(frame, spot, &thing);
        while !self.bound.is_over()
            && let Some(number) = self.todo.pop()
        {
            self.waits[number] = false;
            self.work_out(number);
        }
        let mut ways = self.thing(frame, spot, &thing);
        self.now = None;
        if self.hangs_on_undone(asked) {
            ways.add(Ways::open(|| Left::WHY.to_owned()));
        }
        ways
    }

    fn thing(&mut self, frame: Frame, spot: Spot, thing: &Thing<'p, 'f>) -> Ways<'p, 'f> {
        match thing {
            Thing::Value(value, steps) => self.value(frame, spot, value, steps),
            Thing::Written => match (self.program.write(spot), self.program.call(spot)) {
                (Some(write), _) => self.assigned(frame, spot, write, &[]),
                (None, Some(call)) => self.answered(frame, spot, call, &[]),
                (None, None) => {
                    Ways::open(|| "the facts do not tell what it is given".to_owned())
                }
            },
        }
    }

    /// Whether a look is made, also through others, from one that the bound left undone.
    fn hangs_on_undone(&self, asked: usize) -> bool {
        let mut seen = HashSet::new();
        let mut todo = self.todo.clone();
        while let Some(number) = todo.pop() {
            if seen.insert(number) {
                todo.extend(&self.rests[number]);
            }
        }
        seen.contains(&asked)
    }

    /// Adds to a look what it is made from, and has those made from it wait for their turn where that is new.
    fn work_out(&mut self, number: usize) {
        let before = self.now.replace(number);
        self.begun += 1;
        self.bound.take(1);
        let new = self.work(self.looks[number].clone());
        self.begun -= 1;
        self.now = before;
        if self.ways[number].add(new) {
            for rest in &self.rests[number] {
                if !self.waits[*rest] {
                    self.waits[*rest] = true;
                    self.todo.push(*rest);
                }
            }
        }
    }

    fn work(&mut self, look: Look<'f>) -> Ways<'p, 'f> {
        match look {
            Look::Asked(_) => Ways::default(),
            Look::Place(frame, at, place) => self.written(frame, at, &place),
            Look::Field(field, rest) => self.set(field, &rest),
        }
    }

    /// The ways that something has so far.
    fn look(&mut self, look: Look<'f>) -> Ways<'p, 'f> {
        let number = if let Some(number) = self.looks.get_index_of(&look) {
            number
        } else {
            let number = self.looks.len();
            self.looks.insert(look);
            self.ways.push(Ways::default());
            self.rests.push(Vec::new());
            let waits = self.begun >= INSIDE || self.bound.is_over();
            self.waits.push(waits);
            if waits {
                self.todo.push(number);
            } else {
                self.work_out(number);
            }
            number
        };
        if let Some(now) = self.now {
            // One that asks twice in a row stands here once; that it may stand here more often does no harm.
            let rests = &mut self.rests[number];
            if rests.last() != Some(&now) {
                rests.push(now);
            }
        }
        self.ways[number].clone()
    }

    fn code(&self, frame: Frame) -> &'p Code<'f> {
        &self.program.bodies[frame.body]
    }

    /// `steps` into `value`.
    fn value(
        &mut self,
        frame: Frame,
        at: Spot,
        value: &'p Value<&'f str>,
        steps: &[Step<&'f str>],
    ) -> Ways<'p, 'f> {
        match value {
            Value::Place(place) => {
                let place = Place {
                    local: place.local,
                    steps: [&place.steps, steps].concat(),
                };
                self.place(frame, at, place.without_rounds())
            }
            Value::Fixed(text) => {
                let why = move || format!("it is the fixed value {text}");
                let mut asked = self.source.consts.iter();
                let same = asked.any(|path| self.program.worth(path) == Some(text));
                match self.source.fixed {
                    false if same && text.ends_with(CUT) => Ways::open(move || {
                        format!("{} begins alike, and more of it is not told", why())
                    }),
                    false if !same => Ways::no(why),
                    _ => Ways::yes(why),
                }
            }
            Value::Named(path) => self.named(at, path, steps),
            Value::Function(path)
                if self.source.calls.contains(path)
                    || self.source.makes.contains(path) =>
            {
                Ways::yes(move || format!("{} makes it", short(path)))
            }
            Value::Function(path) => match self.program.body(at.body, path) {
                Some(body) => self.handed_back(body),
                None if is_language(path) => Ways::nothing(),
                None => Ways::open(move || format!("{} was not read", short(path))),
            },
            Value::Untold(_) => {
                Ways::open(|| "the facts do not tell what it is".to_owned())
            }
        }
    }

    /// What lies in a constant or a static, `rest` into it.
    fn named(&mut self, at: Spot, path: &'f str, rest: &[Step<&'f str>]) -> Ways<'p, 'f> {
        let why = move || format!("it is the constant {}", short(path));
        if self.source.fixed || self.source.consts.contains(path) {
            return Ways::yes(why);
        }
        match self.program.body(at.body, path) {
            Some(body) => self.given_back(body, rest).behind(why),
            // It may be worth the same as one that is asked about.
            None if !self.source.consts.is_empty() => {
                Ways::open(move || format!("{}, whose own value is not told", why()))
            }
            None => Ways::no(why),
        }
    }

    fn place(
        &mut self,
        frame: Frame,
        mut at: Spot,
        mut place: Place<&'f str>,
    ) -> Ways<'p, 'f> {
        let program = self.program;
        let code = self.code(frame);
        // Each local is written once here, so a way through more of them than there are leads in a circle.
        for _ in code.locals() {
            // What was last written there is read, by whichever name: that is so at the read, not where it was lent.
            if let Some(of) = code.lent_by(&place) {
                place = of.without_rounds();
            }
            // All that read a local which is written once see the same.
            let once = code.written_once(place.local);
            at = once.map_or(at, |(block, write)| Spot {
                block,
                at: write,
                ..at
            });
            if let Some(ways) = self.by_field(at, &place) {
                return ways;
            }
            // What is a copy of one other place is that place. A function is left to the look, which ends a circle of them.
            let written = once.and_then(|(_, behind)| behind.checked_sub(1));
            let from = written.and_then(|written| {
                let spot = Spot { at: written, ..at };
                let (from, rest) = self.copied(program.write(spot)?, &place.steps)?;
                let steps = [from.steps.as_slice(), rest].concat();
                let local = from.local;
                Some((spot, Place { local, steps }))
            });
            let Some((spot, from)) = from else {
                break;
            };
            at = spot;
            place = from.without_rounds();
        }
        self.look(Look::Place(frame, at, place))
    }

    /// The one place that `steps` into what this write makes lead to, where it makes nothing of its own, and the steps into
    /// that.
    fn copied<'s>(
        &self,
        write: &'p Write<&'f str>,
        steps: &'s [Step<&'f str>],
    ) -> Option<(&'p Place<&'f str>, &'s [Step<&'f str>])> {
        let asked = match &write.makes {
            Makes::Made(path) => self.source.makes.contains(path),
            _ => false,
        };
        if asked {
            return None;
        }
        let (value, rest) = match (&write.makes, steps, write.of.as_slice()) {
            (Makes::Borrow, [Step::Behind, rest @ ..], [value])
            | (Makes::Same | Makes::Borrow, rest, [value]) => (value, rest),
            (Makes::Tuple, [Step::Part(at), rest @ ..], of) => (of.get(*at)?, rest),
            (Makes::Made(path), [_, ..], of) => match self.program.part(path, steps) {
                Part::At(at, rest) => (of.get(at)?, rest),
                Part::Another | Part::Whole => return None,
            },
            _ => return None,
        };
        match value {
            Value::Place(place) => Some((place, rest)),
            Value::Function(_) | Value::Named(_) | Value::Fixed(_) | Value::Untold(_) => {
                None
            }
        }
    }

    /// The ways of a place that is a field, or lies in one, as far as the field alone tells them.
    fn by_field(&mut self, at: Spot, place: &Place<&'f str>) -> Option<Ways<'p, 'f>> {
        let fields = place.steps.iter().enumerate().rev();
        let fields = fields.filter_map(|(at, step)| match step {
            Step::Field(path) => Some((at, *path)),
            Step::Behind | Step::Variant(_) | Step::Part(_) | Step::Element => None,
        });
        let of = |path: &&'f str| self.source.reads.contains(path);
        if let Some(field) = fields.clone().map(|(_, path)| path).find(of) {
            return Some(Ways::yes(move || {
                format!("it is read from {}", short(field))
            }));
        }
        let mut ours = fields.filter(|(_, path)| !is_language(path));
        let may_be = match self.is_brought(at.body, place.local, ours.clone()) {
            // The places here that set a field do not tell of one that others set: only the way of the value does.
            IsBrought::Holds => return None,
            IsBrought::MayHold(field) => Some(field),
            IsBrought::No => None,
        };
        let (step, field) = ours.next()?;
        let key = (at, place.clone());
        let near = match self.near.get(&key) {
            Some(near) => *near,
            None => {
                let near = self.is_made_near(at, place, step);
                self.near.insert(key, near);
                near
            }
        };
        let rest = || place.steps[step + 1..].to_vec();
        if near {
            return None;
        }
        let mut ways = self.look(Look::Field(field, rest()));
        if let Some(field) = may_be {
            ways.add(Ways::open(move || {
                format!("it may be a {} that others give", short(holder(field)))
            }));
        }
        Some(ways)
    }

    /// Whether a local holds something that others give, or one of these fields may lie in that.
    fn is_brought(
        &mut self,
        body: usize,
        local: usize,
        fields: impl Iterator<Item = (usize, &'f str)>,
    ) -> IsBrought<'f> {
        if self.source.set_outside.is_empty() {
            return IsBrought::No;
        }
        let (program, given) = (self.program, &self.source.set_outside);
        let brought = self
            .brought
            .get_or_insert_with(|| program.brought_by(given.iter().copied()));
        if brought.held.contains(&(body, local)) {
            return IsBrought::Holds;
        }
        let mut fields = fields.map(|(_, field)| field);
        let field = fields.find(|field| brought.types.contains(holder(field)));
        field.map_or(IsBrought::No, IsBrought::MayHold)
    }

    /// Whether all that `place` holds at its step `step` is put together in this body, so that no other value of the same
    /// type has to be asked.
    fn is_made_near(&self, at: Spot, place: &Place<&'f str>, step: usize) -> bool {
        let code = &self.program.bodies[at.body];
        let reaching = Reaching::of(code, at, place);
        let near = |spot: &Spot| match self.program.write(*spot) {
            Some(write) => {
                write.to.steps.len() > step
                    || matches!(write.makes, Makes::Same | Makes::Borrow | Makes::Made(_))
            }
            None => self.program.call(*spot).is_some_and(|call| {
                call.result.steps.len() > step || self.source.is_answer(call)
            }),
        };
        !reaching.from_start
            && !reaching.whole.is_empty()
            && reaching.whole.iter().all(near)
            && code.lends(&reaching, at, place).next().is_none()
            && code.may_change(&reaching, at, place).next().is_none()
    }

    /// A field in all places that set it, whatever holds it.
    fn set(&mut self, field: &'f str, rest: &[Step<&'f str>]) -> Ways<'p, 'f> {
        let program = self.program;
        let (makers, at) = self.makers(field);
        let of = holder(field);
        let setters = program.setters(field);
        if let Some(&spot) = program.lenders(field).first() {
            return Ways::open(move || {
                format!("{} may be changed at {}", short(field), program.told(spot))
            });
        }
        if makers.len() + setters.len() == 0 {
            return Ways::open(move || {
                format!("{} is set nowhere that the facts show", short(field))
            });
        }
        let mut all = Ways::default();
        for spot in makers.into_iter().chain(setters) {
            let frame = Frame {
                body: spot.body,
                given: Given::Callers,
            };
            // Whoever has the field may have changed what lies behind it since then.
            if program.lends_at(spot, at) {
                all.add(Ways::open(move || {
                    let at = program.told(spot);
                    format!(
                        "{} is given a borrow at {at} by which it may be changed",
                        short(field)
                    )
                }));
                continue;
            }
            let one = match program.write(spot) {
                Some(write) if write.to.field() == Some(&field) => {
                    self.assigned(frame, spot, write, rest)
                }
                Some(write) => match write.of.get(at) {
                    Some(value) => self.value(frame, spot, value, rest),
                    None => {
                        Ways::open(|| "the facts do not tell what it is given".to_owned())
                    }
                },
                None => match program.call(spot) {
                    Some(call) => self.answered(frame, spot, call, rest),
                    None => Ways::default(),
                },
            };
            all.add(one.behind(move || {
                format!("{} is set at {}", short(field), program.told(spot))
            }));
        }
        if !program.knows(of) {
            all.add(Ways::open(move || {
                format!(
                    "{} is of a type that was not read, which may be made elsewhere",
                    short(field)
                )
            }));
        }
        for spot in program.handed(of) {
            all.add(Ways::open(move || {
                let at = program.told(spot);
                format!(
                    "whoever is handed {} at {at} gives {}",
                    short(of),
                    short(field)
                )
            }));
        }
        all
    }

    /// Where the type of a field is made, and which of the values there is the field's.
    fn makers(&self, field: &str) -> (Vec<Spot>, usize) {
        let program = self.program;
        let Some((of, last)) = field.rsplit_once("::") else {
            return (Vec::new(), 0);
        };
        let named = || {
            let fields = program.fields_of(of);
            fields.iter().position(|field| *field == last)
        };
        match last.parse().ok().or_else(named) {
            Some(at) => (program.makers(of), at),
            None => (Vec::new(), 0),
        }
    }

    /// What the writes give `place` that reach `at`.
    fn written(
        &mut self,
        frame: Frame,
        at: Spot,
        place: &Place<&'f str>,
    ) -> Ways<'p, 'f> {
        let code = self.code(frame);
        let program = self.program;
        let reaching = Reaching::of(code, at, place);
        let lent: Vec<_> = code.lends(&reaching, at, place).collect();
        // What was there may be gone, and something else there now.
        let untold = |call: &Call<&'f str>| {
            call.dynamic || program.rules(call.real).leaves == Leaves::Untold
        };
        if let Some(call) = lent
            .iter()
            .map(|(_, call, _)| *call)
            .find(|call| untold(call))
        {
            return Ways::open(move || {
                format!("{} may change it, line {}", short(call.real), call.line)
            });
        }
        if let Some(spot) = code.may_change(&reaching, at, place).next() {
            return Ways::open(move || {
                let at = program.told(spot);
                format!("it may be changed through a borrow at {at}")
            });
        }
        let mut all = Ways::default();
        for spot in &reaching.whole {
            all.add(self.write(frame, *spot, place));
        }
        if reaching.from_start {
            all.add(self.argument(frame, place));
        }
        if reaching.whole.is_empty() && !reaching.from_start {
            if reaching.parts.is_empty() && lent.is_empty() {
                return Ways::open(|| "it is set nowhere that the facts show".to_owned());
            }
            all = Ways::empty();
        }
        all = self.with_parts(all, frame, &reaching.parts, place);
        for (spot, call, lent) in lent {
            if program.rules(call.real).leaves == Leaves::Rest {
                all = all.one_piece(move || {
                    format!("{} takes one piece out of it", short(call.real))
                });
            }
            all = all.beside(self.given_beside(frame, spot, call, lent));
        }
        all
    }

    /// What `place` is made of once these spots gave it parts, where the whole was made of `all`.
    fn with_parts(
        &mut self,
        mut all: Ways<'p, 'f>,
        frame: Frame,
        parts: &BTreeSet<Spot>,
        place: &Place<&'f str>,
    ) -> Ways<'p, 'f> {
        let program = self.program;
        let again = move |spot: Spot| {
            move || format!("a part of it is set again at {}", program.told(spot))
        };
        let set: Vec<_> = parts
            .iter()
            .filter_map(|spot| Some((*spot, self.program.to(*spot)?)))
            .collect();
        let is_element = |to: &Place<&str>| to.steps.contains(&Step::Element);
        if let Some((spot, _)) = set.iter().find(|(_, to)| !is_element(to)) {
            all = all.unsure(again(*spot));
        }
        for &(spot, to) in &set {
            let one = self.write(frame, spot, place);
            if is_element(to) {
                // Which element it is that is read is not told.
                all = all.either(one, move || {
                    format!("one element is set at {}", program.told(spot))
                });
                continue;
            }
            let twice = set.iter().any(|(other, by)| *other != spot && by.meets(to));
            all = all.beside(match twice {
                true => one.unsure(again(spot)),
                false => one,
            });
        }
        all
    }

    /// What one write gives `place`.
    fn write(
        &mut self,
        frame: Frame,
        spot: Spot,
        place: &Place<&'f str>,
    ) -> Ways<'p, 'f> {
        let program = self.program;
        if let Some(write) = program.write(spot) {
            let through = self.program.bodies[spot.body].borrowed(&write.to);
            let to = through.as_ref().unwrap_or(&write.to);
            let rest = place.steps.get(to.steps.len()..).unwrap_or(&[]);
            return self.assigned(frame, spot, write, rest);
        }
        let Some(call) = program.call(spot) else {
            return Ways::default();
        };
        let rest = place.steps.get(call.result.steps.len()..).unwrap_or(&[]);
        self.answered(frame, spot, call, rest)
    }

    fn assigned(
        &mut self,
        frame: Frame,
        spot: Spot,
        write: &'p Write<&'f str>,
        rest: &[Step<&'f str>],
    ) -> Ways<'p, 'f> {
        if let Some(field) = write.to.field()
            && self.source.sets.contains(field)
        {
            return Ways::yes(move || format!("{} is set to it", short(field)));
        }
        if let Makes::Made(path) = &write.makes
            && self.source.makes.contains(path)
        {
            let program = self.program;
            return Ways::yes(move || {
                format!("{} is made at {}", short(path), program.told(spot))
            });
        }
        match (&write.makes, rest) {
            // What a borrow points to is what was borrowed.
            (Makes::Borrow, [Step::Behind, rest @ ..])
            | (Makes::Same | Makes::Borrow, rest) => {
                self.all(frame, spot, &write.of, rest)
            }
            (Makes::Untold, _) => {
                Ways::open(|| "the facts do not tell how it is made".to_owned())
            }
            (Makes::Tuple, [Step::Part(at), rest @ ..]) if *at < write.of.len() => {
                self.value(frame, spot, &write.of[*at], rest)
            }
            (Makes::Tuple, [Step::Element, rest @ ..]) => {
                let mut all: Option<Ways<'p, 'f>> = None;
                for value in &write.of {
                    let one = self.value(frame, spot, value, rest);
                    all = Some(match all {
                        Some(all) => all.either(one, || {
                            "its elements are made of several things".to_owned()
                        }),
                        None => one,
                    });
                }
                all.unwrap_or_else(Ways::nothing)
            }
            (Makes::Made(path), [_, ..]) => match self.program.part(path, rest) {
                Part::At(at, rest) if at < write.of.len() => {
                    self.value(frame, spot, &write.of[at], rest)
                }
                Part::Another => Ways::default(),
                Part::At(..) | Part::Whole => {
                    let all = self.all(frame, spot, &write.of, &[]);
                    all.one_piece(move || {
                        format!("which part of {} is read is not told", short(path))
                    })
                }
            },
            (Makes::Tuple, [_, ..]) => self
                .all(frame, spot, &write.of, &[])
                .one_piece(|| "which part of it is read is not told".to_owned()),
            (Makes::Closure(path), rest) => match self.program.body(spot.body, path) {
                Some(body) if self.program.bodies[body].facts.kind == Kind::Async => {
                    // A future stands for what it makes.
                    let back = self.given_back(body, rest);
                    self.taken_here(frame, back)
                }
                Some(body) => self.handed_back(body),
                None => Ways::open(|| "what its closure makes is not told".to_owned()),
            },
            // A sum is made of both, and so is whether there was too much for it.
            (Makes::Tuple | Makes::Made(_), [])
            | (
                Makes::Compared { .. }
                | Makes::Not
                | Makes::Computed
                | Makes::VariantOf(_),
                _,
            ) => self.all(frame, spot, &write.of, &[]),
        }
    }

    /// What is made of all these values.
    fn all(
        &mut self,
        frame: Frame,
        at: Spot,
        of: &'p [Value<&'f str>],
        steps: &[Step<&'f str>],
    ) -> Ways<'p, 'f> {
        let mut all: Option<Ways<'p, 'f>> = None;
        for value in of {
            let one = self.value(frame, at, value, steps);
            all = Some(match all {
                Some(all) => all.beside(one),
                None => one,
            });
        }
        all.unwrap_or_else(Ways::nothing)
    }

    /// What a function of the language makes of what it is given, `rest` into that.
    fn language_answers(
        &mut self,
        asker: Asker<'p, 'f>,
        rest: &[Step<&'f str>],
    ) -> Ways<'p, 'f> {
        let Asker { spot, call, .. } = asker;
        let (rest, succeeds) = match rest {
            [Step::Variant("Err" | "Break" | "Pending"), ..] => {
                return Ways::open(move || {
                    format!(
                        "what {} answers where it fails is not told",
                        short(call.real)
                    )
                });
            }
            // It answers that something failed, so nothing lies there.
            [Step::Variant(_), ..] if fits("FromResidual::from_residual", call.to) => {
                return Ways::default();
            }
            [
                Step::Variant("Ok" | "Some" | "Continue" | "Ready"),
                Step::Field(_),
                rest @ ..,
            ] => (rest, true),
            rest => (rest, false),
        };
        let rules = self.program.rules(call.real);
        if !succeeds && rules.may_fail {
            return Ways::open(move || {
                let real = short(call.real);
                format!("what lies where {real} fails is read with the rest")
            });
        }
        if rules.passes {
            return match call.args.first() {
                Some(future) => self.value(asker.frame, spot, future, rest),
                None => {
                    Ways::open(|| "the facts do not tell what it is given".to_owned())
                }
            };
        }
        let whole = rules.inside.is_some_and(|inside| inside.whole);
        let into = if whole { rest } else { &[] };
        let (functions, values): (Vec<_>, Vec<_>) =
            (0..call.args.len()).partition(|at| call.run.contains(at));
        let answer = match rules.runs {
            _ if functions.is_empty() => self.plain(asker, &values, into),
            Runs::Asks => self.plain(asker, &values, into),
            Runs::Makes => {
                let given = self.each(asker, &values, into, false);
                self.made_by(asker, &functions, &given)
            }
            Runs::FallsBack => {
                let given = self.each(asker, &values, into, false);
                let failed = Ways::open(move || {
                    format!(
                        "what {} is given where that fails is not told",
                        short(call.real)
                    )
                });
                let made = self.made_by(asker, &functions, &failed);
                given.either(made, move || {
                    format!("{} answers one of several things", short(call.real))
                })
            }
            Runs::Untold => Ways::open(move || {
                let real = short(call.real);
                format!(
                    "what {real} does with the function that it is handed is not told"
                )
            }),
        };
        // Which piece of it is read behind the call is told, but not which of them came from where.
        if !whole && rest.read_a_piece() {
            return answer.one_piece(move || {
                format!("one piece of what {} answers is read", short(call.real))
            });
        }
        answer
    }

    /// What a function of the language answers of these things that it is given, where it runs none of them.
    fn plain(
        &mut self,
        asker: Asker<'p, 'f>,
        values: &[usize],
        rest: &[Step<&'f str>],
    ) -> Ways<'p, 'f> {
        let real = asker.call.real;
        let first = values.get(..1).unwrap_or_default();
        match self.program.rules(real).answers {
            Answers::All => self.each(asker, values, rest, false),
            Answers::Piece => self.each(asker, first, rest, true),
            Answers::First => self.each(asker, first, rest, false),
            Answers::One => {
                let mut all: Option<Ways<'p, 'f>> = None;
                for at in values {
                    let one = self.each(asker, &[*at], rest, false);
                    all = Some(match all {
                        Some(all) => all.either(one, move || {
                            format!("{} answers one of several things", short(real))
                        }),
                        None => one,
                    });
                }
                all.unwrap_or_else(Ways::nothing)
            }
            Answers::Nothing => Ways::empty(),
            // It works with what it is given alone.
            Answers::Untold => self.each(asker, values, &[], false).unsure(move || {
                format!(
                    "which of what it is given {} answers is not told",
                    short(real)
                )
            }),
        }
    }

    /// What is made of these things that a function of the language is given; `piece`: of one piece of each.
    fn each(
        &mut self,
        asker: Asker<'p, 'f>,
        values: &[usize],
        rest: &[Step<&'f str>],
        piece: bool,
    ) -> Ways<'p, 'f> {
        let Asker { frame, spot, call } = asker;
        let inside = self.program.rules(call.real).inside;
        let mut all: Option<Ways<'p, 'f>> = None;
        for &at in values {
            let steps = match &inside {
                Some(inside) if at == 0 => inside.steps(rest),
                _ => Vec::new(),
            };
            let one = self.value(frame, spot, &call.args[at], &steps);
            let one = match piece {
                true => one.one_piece(move || {
                    format!("{} may answer something else in it", short(call.real))
                }),
                false => one,
            };
            all = Some(match all {
                Some(all) => all.beside(one),
                None => one,
            });
        }
        all.unwrap_or_else(Ways::nothing)
    }

    /// What the functions that a function of the language is handed make of what it gives them, `given`.
    fn made_by(
        &mut self,
        asker: Asker<'p, 'f>,
        functions: &[usize],
        given: &Ways<'p, 'f>,
    ) -> Ways<'p, 'f> {
        let real = asker.call.real;
        let mut all: Option<Ways<'p, 'f>> = None;
        for at in functions {
            let handed = self.handed(asker.spot, &asker.call.args[*at]);
            let one = handed.makes(real, given.clone());
            all = Some(match all {
                Some(all) => all.either(one, move || {
                    format!("{} answers one of several things", short(real))
                }),
                None => one,
            });
        }
        all.unwrap_or_else(Ways::nothing)
    }

    /// What a call answers.
    fn answered(
        &mut self,
        frame: Frame,
        spot: Spot,
        call: &'p Call<&'f str>,
        rest: &[Step<&'f str>],
    ) -> Ways<'p, 'f> {
        let program = self.program;
        if self.source.is_answer(call) {
            return Ways::yes(move || {
                format!("{} makes it at {}", short(call.real), program.told(spot))
            });
        }
        if let Some(asked) = self.awaited(frame, spot, rest) {
            return asked;
        }
        if let Some(body) = self.program.body(spot.body, call.real)
            && !call.dynamic
        {
            let back = self.given_back(body, rest);
            return self.filled(frame, spot, call, back);
        }
        if call.to.is_empty() {
            return Ways::open(|| "a function that was handed on makes it".to_owned());
        }
        let rules = program.rules(call.real);
        if !rules.language {
            let why = match program.bodies_of(call.real) {
                _ if call.dynamic => "a trait's function of some type",
                [] => "in a crate that was not read",
                _ => "and several functions have this path",
            };
            return Ways::open(move || format!("{} makes it, {why}", short(call.real)));
        }
        if rules.cell {
            return Ways::open(move || {
                let made = short(call.real);
                format!("{made} makes it, out of a cell or a lock, which others may fill")
            });
        }
        if rules.outside {
            return Ways::open(move || {
                format!("{} reads it from outside of the program", short(call.real))
            });
        }
        let mut given = self.language_answers(Asker { frame, spot, call }, rest);
        // A `?` takes the good case out, and runs nothing of the failure's type for that.
        let types = match names::asks(call.real) {
            Some(_) => &[][..],
            None => &call.types,
        };
        for of in types {
            let (other, from_there) = self.runs_otherwise(of, call);
            let why = move || {
                let real = short(call.real);
                format!("{real} may answer what a function of {} makes", short(of))
            };
            if other {
                given = given.unsure(why);
            }
            if from_there {
                given = given.doubted(why);
            }
        }
        match call.dynamic {
            true => given.unsure_all(move || {
                format!(
                    "{} makes it, a trait's function of some type",
                    short(call.real)
                )
            }),
            false => given,
        }
    }

    /// The function that `value` is.
    fn handed(&mut self, at: Spot, value: &'p Value<&'f str>) -> Handed<'p, 'f> {
        let path = match value {
            Value::Function(path) => Some(*path),
            Value::Place(place) => self.function_in(at, place),
            Value::Fixed(_) | Value::Named(_) | Value::Untold(_) => None,
        };
        let Some(path) = path else {
            return Handed::Untold;
        };
        if self.source.calls.contains(path) {
            return Handed::Read(Ways::yes(move || format!("{} makes it", short(path))));
        }
        match self.program.body(at.body, path) {
            Some(body) if self.program.bodies[body].facts.kind == Kind::Async => {
                Handed::Untold
            }
            Some(body) => Handed::Read(self.given_back(body, &[])),
            None if is_language(path) => Handed::Language(path, self.program.rules(path)),
            None => Handed::Untold,
        }
    }

    /// Whether code that was not read may run a function of this type which gives back something else than what it is given,
    /// or writes into what it is lent, as `Display::fmt` does; and whether that may be from where it is asked about.
    fn runs_otherwise(&mut self, of: &str, call: &Call<&str>) -> (bool, bool) {
        let program = self.program;
        // A type that is not told may have any function.
        if of.is_empty() {
            return (true, true);
        }
        let (mut other, mut from_there) = (false, false);
        for body in program.run_by_others(of, call) {
            let code = &program.bodies[body];
            let mut given = code.locals().iter().skip(1).take(code.facts.args);
            let back = self.given_back(body, &[]);
            let writes = given.any(|local| local.may_change);
            other |= writes || back.lacks() || back.takes_a_piece();
            from_there |= writes || back.says_yes() || back.is_open();
        }
        (other, from_there)
    }

    /// The closure or the function that a local which is written once holds.
    fn function_in(&self, within: Spot, place: &'p Place<&'f str>) -> Option<&'f str> {
        let mut place = place;
        let code = &self.program.bodies[within.body];
        // Each local is written once here, so a way through more of them than there are leads in a circle.
        for _ in code.locals() {
            let (block, behind) = code.written_once(place.local)?;
            let at = behind.checked_sub(1)?;
            let write = self.program.write(Spot {
                body: within.body,
                block,
                at,
            })?;
            match (&write.makes, write.of.as_slice()) {
                (Makes::Closure(path), _)
                | (Makes::Same | Makes::Borrow, [Value::Function(path)]) => {
                    return Some(path);
                }
                (Makes::Same | Makes::Borrow, [Value::Place(from)])
                    if from.steps.iter().all(|step| *step == Step::Behind) =>
                {
                    place = from;
                }
                (
                    Makes::Same
                    | Makes::Borrow
                    | Makes::Made(_)
                    | Makes::Tuple
                    | Makes::VariantOf(_)
                    | Makes::Compared { .. }
                    | Makes::Not
                    | Makes::Computed
                    | Makes::Untold,
                    _,
                ) => return None,
            }
        }
        None
    }

    /// What a call is given beside a value that is lent to it as its argument `lent`, and puts into that.
    fn given_beside(
        &mut self,
        frame: Frame,
        spot: Spot,
        call: &'p Call<&'f str>,
        lent: usize,
    ) -> Ways<'p, 'f> {
        let mut made = Ways::empty();
        for (at, arg) in call.args.iter().enumerate() {
            if at != lent {
                made = made.beside(self.value(frame, spot, arg, &[]));
            }
        }
        made
    }

    /// What a future answers that is asked at the end of a block; none where its code is not ours and no call made it that is
    /// asked about.
    fn awaited(
        &mut self,
        frame: Frame,
        spot: Spot,
        rest: &[Step<&'f str>],
    ) -> Option<Ways<'p, 'f>> {
        let program = self.program;
        if program.write(spot).is_some() {
            return None;
        }
        let made = program.made_for(spot.body, spot.block);
        let by = made.and_then(|made| Some((made, program.call(made)?)));
        // What a call of an async function answers is what its future does.
        if let Some((made, call)) = by
            && self.source.is_answer(call)
        {
            return Some(Ways::yes(move || {
                format!("{} makes it at {}", short(call.real), program.told(made))
            }));
        }
        let call = program.call(spot).filter(|call| !call.dynamic)?;
        let asked = program.body(spot.body, call.real)?;
        if program.bodies[asked].facts.kind != Kind::Async {
            return None;
        }
        let made = program.waited(spot.body, spot.block);
        let made = made.and_then(|waited| waited.made);
        let function = program.caller_of(asked);
        let facts = function.map(|function| &program.bodies[function].facts);
        if let Some(facts) = facts
            && [Some(facts.path), facts.implements]
                .iter()
                .flatten()
                .any(|path| self.source.calls.contains(path))
        {
            return Some(Ways::yes(move || {
                format!("{} makes it at {}", short(facts.path), program.told(spot))
            }));
        }
        let mut back = self.given_back(asked, rest);
        Some(match made.map(|made| (made, program.call(made))) {
            Some((made, Some(call))) => self.filled(frame, made, call, back),
            // A block of this function.
            Some((_, None)) => self.taken_here(frame, back),
            None => {
                if !back.take_given().is_empty() {
                    back.add(Ways::open(|| {
                        "which call made the future is not told".to_owned()
                    }));
                }
                back
            }
        })
    }

    /// What a future makes that is made in the body of this frame, where the ways hang on what the function is given in which
    /// that stands.
    fn taken_here(&mut self, frame: Frame, mut back: Ways<'p, 'f>) -> Ways<'p, 'f> {
        let program = self.program;
        let mut of = frame;
        while program.bodies[of.body].facts.kind == Kind::Async
            && let Some(made) = program.maker(of.body)
        {
            of.body = made.body;
        }
        let mut filled = Ways::default();
        for place in back.take_given() {
            filled.add(self.argument(of, &place));
        }
        back.fill(filled);
        back
    }

    /// What a body gives back, `back`, with what one call gives it filled in.
    fn filled(
        &mut self,
        frame: Frame,
        spot: Spot,
        call: &'p Call<&'f str>,
        mut back: Ways<'p, 'f>,
    ) -> Ways<'p, 'f> {
        let body = self.program.body(spot.body, call.real);
        let closure = body.is_some_and(|body| self.program.bodies[body].is_closure());
        let mut filled: Option<Ways<'p, 'f>> = None;
        for Place { local, steps } in back.take_given() {
            // A closure is given its arguments as one tuple, behind itself.
            let (arg, steps) = if closure {
                (1, [&[Step::Part(local - 2)], steps.as_slice()].concat())
            } else {
                (local - 1, steps)
            };
            let one = match call.args.get(arg) {
                Some(value) => self.value(frame, spot, value, &steps),
                None => {
                    Ways::open(|| "the facts do not tell what it is given".to_owned())
                }
            };
            let one = match back.is_picked() {
                true => one.one_piece(move || {
                    format!("{} may answer something else in it", short(call.real))
                }),
                false => one,
            };
            filled = Some(match filled {
                Some(filled) => filled.either(one, move || {
                    format!("{} makes it of several things", short(call.real))
                }),
                None => one,
            });
        }
        let filled = filled.unwrap_or_default();
        let program = self.program;
        back.fill(match self.source.given.is_empty() {
            true => filled,
            // A function that hands a value on may be the one that checks it.
            false => filled.behind(move || {
                format!("{} hands it on at {}", short(call.real), program.told(spot))
            }),
        });
        back
    }

    /// What a function or a closure gives back to whoever it is handed to, for what it is given beside.
    fn handed_back(&mut self, body: usize) -> Ways<'p, 'f> {
        self.given_back(body, &[]).unasked()
    }

    /// What a body gives back.
    fn given_back(&mut self, body: usize, rest: &[Step<&'f str>]) -> Ways<'p, 'f> {
        let frame = Frame {
            body,
            given: Given::Asker,
        };
        let blocks = self.program.bodies[body].blocks();
        let mut all = Ways::default();
        for (block, one) in blocks.iter().enumerate() {
            if matches!(one.end, End::Return) {
                let at = one.writes.len();
                let back = Place {
                    local: 0,
                    steps: rest.to_vec(),
                };
                all.add(self.place(frame, Spot { body, block, at }, back));
            }
        }
        all
    }

    /// What a body is given as `place`.
    fn argument(&mut self, frame: Frame, place: &Place<&'f str>) -> Ways<'p, 'f> {
        let code = self.code(frame);
        if place.local == 0 || place.local > code.facts.args {
            return Ways::default();
        }
        if self.source.given.contains(&(frame.body, place.local)) {
            let local = place.local;
            return Ways::yes(move || {
                format!(
                    "{} is given it as {}",
                    short(code.facts.path),
                    code.given(local)
                )
            });
        }
        if code.is_closure() && place.local == 1 {
            return self.taken(frame, &place.steps);
        }
        if code.facts.kind == Kind::Async {
            return Ways::open(|| "whoever runs the future gives it".to_owned());
        }
        match frame.given {
            Given::Asker => Ways::given(place.clone()),
            Given::Callers if code.is_closure() => Ways::open(move || {
                let body = &code.facts;
                let at = At(body.file, body.line);
                format!("whoever runs the closure at {at} gives it")
            }),
            Given::Callers => self.callers_give(frame, place),
        }
    }

    /// What a closure took from around it.
    fn taken(&mut self, frame: Frame, steps: &[Step<&'f str>]) -> Ways<'p, 'f> {
        let closure = frame.body;
        let whole = Place {
            local: 1,
            steps: steps.to_vec(),
        };
        if self.program.bodies[closure].sets(&whole) {
            return Ways::open(|| {
                "an earlier run of the closure may have changed it".to_owned()
            });
        }
        // Most closures run by a borrow of themselves.
        let steps = steps.strip_prefix(&[Step::Behind]).unwrap_or(steps);
        let maker = self.program.maker(closure);
        let write = maker.and_then(|spot| Some((spot, self.program.write(spot)?)));
        let (Some((spot, write)), [Step::Part(at), rest @ ..]) = (write, steps) else {
            return Ways::open(|| "it is the closure itself".to_owned());
        };
        let around = Frame {
            body: spot.body,
            // Async code runs for the call that made its future.
            given: match self.program.bodies[closure].facts.kind {
                Kind::Async => frame.given,
                Kind::Function | Kind::Closure | Kind::Constant => Given::Callers,
            },
        };
        match write.of.get(*at) {
            Some(value) => self.value(around, spot, value, rest),
            None => {
                Ways::open(|| "the facts do not tell what the closure takes".to_owned())
            }
        }
    }

    fn callers_give(&mut self, frame: Frame, place: &Place<&'f str>) -> Ways<'p, 'f> {
        let program = self.program;
        let code = self.code(frame);
        let path = code.facts.path;
        let local = place.local;
        let to = move || format!("{} is given to {}", code.given(local), short(path));
        let (callers, unseen) = program.runs_of(frame.body);
        let mut all = Ways::default();
        if let Some(why) = unseen {
            all.add(Ways::open(move || format!("{}, and {why}", to())));
        } else if callers.is_empty() {
            let why = move || format!("{}, which nothing here calls", to());
            all.add(
                match self.source.set_outside.contains(&(frame.body, local)) {
                    true => Ways::no(why),
                    false => Ways::open(why),
                },
            );
        }
        let sure = callers.sure.iter().map(|caller| (*caller, false));
        let perhaps = callers.perhaps.iter().map(|caller| (*caller, true));
        for (caller, perhaps) in sure.chain(perhaps) {
            let args = program.call(caller).map_or(&[][..], |call| &call.args);
            let Some(arg) = args.get(place.local - 1) else {
                all.add(Ways::open(move || format!("what {} is not told", to())));
                continue;
            };
            let up = Frame {
                body: caller.body,
                given: Given::Callers,
            };
            let one = self.value(up, caller, arg, &place.steps);
            all.add(match perhaps {
                true => one.perhaps(move || program.by_trait(caller, frame.body)),
                false => {
                    one.behind(move || format!("{} at {}", to(), program.told(caller)))
                }
            });
        }
        all
    }
}

/// In how many locals that may lie which others give, for the way of each field of it to be followed. What a program hands to
/// most of its functions, such as its settings, lies in more: its fields are told by their type alone, as following them
/// would take the whole bound of a check.
const FOLLOWED: usize = 20_000;

/// Where that goes which others give, as far as it is handed on in the code.
struct Brought<'f> {
    /// The types of which a field is read there.
    types: BTreeSet<&'f str>,
    /// The locals that hold some of it, each behind its body; none where they are more than [`FOLLOWED`].
    held: HashSet<(usize, usize)>,
}

/// A local that holds something which others give.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Held {
    body: usize,
    local: usize,
    /// Of a closure the number of what it took, as it holds other things beside that.
    part: Option<usize>,
}

/// Whether a field lies in what others give.
enum IsBrought<'f> {
    Holds,
    /// It is of the same type as this one, which does.
    MayHold(&'f str),
    No,
}

/// What has the field with this path.
fn holder(field: &str) -> &str {
    field.rsplit_once("::").map_or(field, |(of, _)| of)
}

impl<'f> Program<'f> {
    /// Where that goes which these bodies are given as these locals: as a whole, as a part, or within something else.
    fn brought_by(&self, given: impl Iterator<Item = (usize, usize)>) -> Brought<'f> {
        let mut types = BTreeSet::new();
        let given = given.map(|(body, local)| Held {
            body,
            local,
            part: None,
        });
        let mut todo: Vec<_> = given.collect();
        let mut seen: HashSet<_> = todo.iter().copied().collect();
        while let Some(held) = todo.pop() {
            let code = &self.bodies[held.body];
            for used in code.uses(held.local) {
                let steps = &used.place(code).steps;
                let took = steps.iter().find(|step| **step != Step::Behind);
                if held
                    .part
                    .is_some_and(|part| took != Some(&Step::Part(part)))
                {
                    continue;
                }
                types.extend(steps.iter().filter_map(|step| match step {
                    Step::Field(path) if !is_language(path) => Some(holder(path)),
                    _ => None,
                }));
                let next = self.handed_on(held, used).into_iter();
                todo.extend(next.filter(|one| seen.insert(*one)));
            }
        }
        let held = match seen.len() > FOLLOWED {
            true => HashSet::new(),
            false => seen.iter().map(|held| (held.body, held.local)).collect(),
        };
        Brought { types, held }
    }

    /// What holds something of `held` behind this use of it.
    fn handed_on(&self, held: Held, used: &Used) -> Vec<Held> {
        let Held { body, local, .. } = held;
        let here = |local| Held {
            body,
            local,
            part: None,
        };
        let is_it = |(_, value): &(usize, &Value<&str>)| matches!(value, Value::Place(place) if place.local == local);
        let block = &self.bodies[body].blocks()[used.block];
        match (block.writes.get(used.at), &block.end) {
            (Some(write), _) => match &write.makes {
                Makes::Closure(path) => {
                    let of = self.body(body, path);
                    let took = write.of.iter().enumerate().filter(is_it);
                    let took = took.filter_map(|(at, _)| {
                        Some(Held {
                            body: of?,
                            local: 1,
                            part: Some(at),
                        })
                    });
                    took.collect()
                }
                Makes::Same | Makes::Borrow | Makes::Made(_) | Makes::Tuple => {
                    vec![here(write.to.local)]
                }
                Makes::VariantOf(_)
                | Makes::Compared { .. }
                | Makes::Not
                | Makes::Computed
                | Makes::Untold => Vec::new(),
            },
            (None, End::Call(call)) => {
                let mut runs = self.implementing(call.real);
                runs.extend(self.body(body, call.real));
                // One that is not read, such as `clone`, may answer what it is given.
                if runs.is_empty() {
                    return vec![here(call.result.local)];
                }
                let args = call.args.iter().enumerate().filter(is_it);
                let args = args.flat_map(|(at, _)| {
                    // A closure is given its arguments as one, behind itself.
                    let takes = runs
                        .iter()
                        .filter(move |run| at < self.bodies[**run].facts.args);
                    takes.map(move |run| Held {
                        body: *run,
                        local: at + 1,
                        part: None,
                    })
                });
                args.collect()
            }
            (None, _) => Vec::new(),
        }
    }

    /// Whether a field is given a borrow at a spot by which something may be changed, or what holds one: as the value with
    /// the number `at` of what is made there, or by itself.
    fn lends_at(&self, spot: Spot, at: usize) -> bool {
        let code = &self.bodies[spot.body];
        let lends = |value: &Value<&str>| match value {
            Value::Place(place) => code.locals()[place.local].lends,
            Value::Function(_) | Value::Named(_) | Value::Fixed(_) | Value::Untold(_) => {
                false
            }
        };
        match (self.write(spot), self.call(spot)) {
            (Some(write), _) if write.to.field().is_some() => write.of.iter().any(lends),
            (Some(write), _) => write.of.get(at).is_some_and(lends),
            (None, call) => call.is_some_and(|call| call.args.iter().any(lends)),
        }
    }
}

impl<'f> Program<'f> {
    /// Which of the values that make `made` the steps lead to.
    pub(crate) fn part<'s>(
        &self,
        made: &str,
        steps: &'s [Step<&'f str>],
    ) -> Part<'s, 'f> {
        let (variant, steps) = match steps {
            [Step::Variant(name), rest @ ..] => (Some(name), rest),
            steps => (None, steps),
        };
        if variant.is_some_and(|name| made.rsplit("::").next() != Some(name)) {
            return Part::Another;
        }
        let [Step::Field(path), rest @ ..] = steps else {
            return Part::Whole;
        };
        let Some((of, name)) = path.rsplit_once("::") else {
            return Part::Whole;
        };
        if of != made {
            return Part::Whole;
        }
        let named = || {
            let fields = self.fields_of(made);
            fields.iter().position(|field| *field == name)
        };
        name.parse()
            .ok()
            .or_else(named)
            .map_or(Part::Whole, |at| Part::At(at, rest))
    }
}

impl<'f> Code<'f> {
    /// Whether this closure changes `place`, which lies in what it took from around it, for its next run.
    pub(crate) fn sets(&self, place: &Place<&'f str>) -> bool {
        if self.facts.kind != Kind::Closure {
            return false;
        }
        let writes = self.writes().map(|(_, _, write)| &write.to);
        let mut set = writes.chain(self.calls().map(|(_, call)| &call.result));
        set.any(|to| self.borrowed(to).as_ref().unwrap_or(to).meets(place))
            || self.lent().iter().any(|lent| lent.place.meets(place))
            || self
                .perhaps(place.local)
                .iter()
                .any(|(_, of)| of.meets(place))
    }

    /// Where, among what `at` may still see, `place` or a part of it may be changed through a borrow that is not followed.
    fn may_change<'c, 'l>(
        &'c self,
        reaching: &'l Reaching,
        at: Spot,
        place: &'l Place<&'f str>,
    ) -> impl Iterator<Item = Spot> + use<'c, 'l, 'f> {
        let all = self.perhaps(place.local).iter();
        let all = all.filter(|(_, of)| of.meets(place));
        all.filter_map(move |(spot, _)| {
            let spot = Spot {
                body: at.body,
                ..*spot
            };
            reaching.sees(spot).then_some(spot)
        })
    }

    /// The calls that `at` may still see and that are lent `place` or a part of it to change, each with its spot and the argument.
    fn lends<'c, 'l>(
        &'c self,
        reaching: &'l Reaching,
        at: Spot,
        place: &'l Place<&'f str>,
    ) -> impl Iterator<Item = (Spot, &'c Call<&'f str>, usize)> {
        let lent = self.lent().iter().filter(|lent| lent.place.meets(place));
        lent.filter_map(move |lent| {
            let block = &self.blocks()[lent.block];
            let End::Call(call) = &block.end else {
                return None;
            };
            let spot = Spot {
                body: at.body,
                block: lent.block,
                at: block.writes.len(),
            };
            reaching.sees(spot).then_some((spot, &**call, lent.arg))
        })
    }
}

/// What steps into a struct or a variant lead to.
pub(crate) enum Part<'s, 'f> {
    /// This one of its values, and the steps that are left.
    At(usize, &'s [Step<&'f str>]),
    /// A variant that it is not.
    Another,
    /// Something that the facts do not tell apart.
    Whole,
}

/// The writes to a place that a spot may still see.
struct Reaching {
    /// Those that give it whole.
    whole: BTreeSet<Spot>,
    /// Those that give a part of it.
    parts: BTreeSet<Spot>,
    /// Whether a way comes from the body's start without one that gives it whole.
    from_start: bool,
    /// What lies between those that give it whole and the spot: of each block from where to where.
    between: Vec<(usize, Range<usize>)>,
}

impl Reaching {
    fn of(code: &Code<'_>, at: Spot, place: &Place<&str>) -> Self {
        let mut reaching = Self {
            whole: BTreeSet::new(),
            parts: BTreeSet::new(),
            from_start: false,
            between: Vec::new(),
        };
        let mut seen = vec![false; code.blocks().len()];
        let mut todo = vec![at];
        while let Some(end) = todo.pop() {
            if reaching.in_block(code, end, place) {
                continue;
            }
            reaching.from_start |= end.block == 0;
            for block in code.before(end.block) {
                if seen[*block] {
                    continue;
                }
                seen[*block] = true;
                let one = &code.blocks()[*block];
                let spot = Spot {
                    body: at.body,
                    block: *block,
                    at: one.writes.len(),
                };
                let whole = matches!(&one.end, End::Call(call)
                    if reaching.takes(spot, &call.result, place));
                if !whole {
                    reaching.between.push((*block, spot.at..spot.at + 1));
                    todo.push(spot);
                }
            }
        }
        reaching
    }

    /// Takes the writes of a block before `end`, and tells whether one gives the place whole.
    fn in_block(&mut self, code: &Code<'_>, end: Spot, place: &Place<&str>) -> bool {
        let writes = &code.blocks()[end.block].writes[..end.at];
        let whole = writes.iter().enumerate().rev().find(|(at, write)| {
            let through = code.borrowed(&write.to);
            let to = through.as_ref().unwrap_or(&write.to);
            self.takes(Spot { at: *at, ..end }, to, place)
        });
        let whole = whole.map(|(at, _)| at);
        self.between.push((end.block, whole.unwrap_or(0)..end.at));
        whole.is_some()
    }

    /// Whether what happens at this spot may still be seen.
    fn sees(&self, spot: Spot) -> bool {
        let mut between = self.between.iter();
        between.any(|(block, range)| *block == spot.block && range.contains(&spot.at))
    }

    fn takes(&mut self, spot: Spot, to: &Place<&str>, place: &Place<&str>) -> bool {
        if !to.meets(place) {
            return false;
        }
        let whole =
            to.steps.len() <= place.steps.len() && !to.steps.contains(&Step::Element);
        if whole {
            self.whole.insert(spot);
        } else {
            self.parts.insert(spot);
        }
        whole
    }
}
