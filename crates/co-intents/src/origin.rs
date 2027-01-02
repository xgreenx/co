//! What a value is made of.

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
        is_language,
        short,
    },
    program::{
        Code,
        Program,
        Spot,
    },
    truth::Truth,
};
use std::{
    collections::{
        BTreeSet,
        HashMap,
    },
    mem,
};

/// How many functions down or up a value is followed.
const FAR: usize = 6;
/// How many steps one question may take.
const LONG: usize = 20_000;
/// How many steps may be open at once.
const DEEP: usize = 800;
/// Where the language keeps what changes behind a shared borrow.
const CELLS: [&str; 3] = ["core::cell::", "std::sync::", "core::sync::"];

fn is_cell(path: &str) -> bool {
    CELLS.iter().any(|cells| path.starts_with(cells))
}

/// Where a value may come from.
#[derive(Debug, Default)]
pub(crate) struct Source<'f> {
    /// The answer of one of these functions.
    pub(crate) calls: BTreeSet<&'f str>,
    /// One of these fields.
    pub(crate) fields: BTreeSet<&'f str>,
}

/// On which of the ways that a value is made it has to come from a source.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ways {
    /// On each.
    Every,
    /// On one of them.
    Any,
}

impl Ways {
    pub(crate) fn turned(self) -> Self {
        match self {
            Self::Every => Self::Any,
            Self::Any => Self::Every,
        }
    }

    fn join(self, one: Made, other: Made) -> Made {
        match (self, one, other) {
            (Self::Every, Some(one), Some(other)) => Some(one.and(other)),
            (_, one, other) => or(one, other),
        }
    }
}

/// Whether a value comes from a source. None where a way only leads back to itself.
type Made = Option<Truth>;

fn or(one: Made, other: Made) -> Made {
    match (one, other) {
        (Some(one), Some(other)) => Some(one.or(other)),
        (one, other) => one.or(other),
    }
}

/// Who gives a body its arguments.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Given {
    /// Each of its callers.
    ByAll,
    /// The call at this spot, seen from that frame.
    ByCall(usize, Spot),
    /// Whoever a closure is handed to, out of what is handed to it beside.
    ByRunner,
}

/// A body as it is looked at once.
#[derive(Clone, Copy)]
struct Frame {
    body: usize,
    given: Given,
    /// How many functions and fields lie between it and the question, on the first way to it.
    far: usize,
}

/// What is looked at.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Look<'f> {
    /// A place as it is at a spot, in a frame.
    Place(usize, Spot, Place<&'f str>),
    /// All that a field is given, with the steps from there on.
    Field(&'f str, Vec<Step<&'f str>>),
}

/// One question.
pub(crate) struct Origin<'p, 'f> {
    program: &'p Program<'f>,
    source: &'p Source<'f>,
    ways: Ways,
    frames: Vec<Frame>,
    known: HashMap<(usize, Given), usize>,
    /// What is being looked at, each with its number in the row, so that a way back to it ends.
    open: HashMap<Look<'f>, usize>,
    /// The first in that row to which a way has led back.
    back: usize,
    /// What was looked at, where no way led back to something still open.
    done: HashMap<Look<'f>, Made>,
    steps: usize,
}

impl<'p, 'f> Origin<'p, 'f> {
    pub(crate) fn new(
        program: &'p Program<'f>,
        source: &'p Source<'f>,
        ways: Ways,
    ) -> Self {
        Self {
            program,
            source,
            ways,
            frames: Vec::new(),
            known: HashMap::new(),
            open: HashMap::new(),
            back: usize::MAX,
            done: HashMap::new(),
            steps: 0,
        }
    }

    /// Whether `value`, as it is at `spot`, comes from the source.
    pub(crate) fn of(mut self, spot: Spot, value: &Value<&'f str>) -> Truth {
        let frame = self.frame(spot.body, Given::ByAll, 0);
        self.value(frame, spot, value, &[])
            .unwrap_or_else(|| Truth::unknown("it is made of itself alone"))
    }

    /// Looks at something once, and not again inside of itself.
    fn once(&mut self, look: Look<'f>, how: impl FnOnce(&mut Self) -> Made) -> Made {
        if let Some(made) = self.done.get(&look) {
            return made.clone();
        }
        if let Some(number) = self.open.get(&look) {
            self.back = self.back.min(*number);
            return None;
        }
        self.steps += 1;
        let number = self.open.len();
        if self.steps > LONG || number > DEEP {
            return Some(Truth::unknown("it is made in too many steps"));
        }
        self.open.insert(look.clone(), number);
        let before = mem::replace(&mut self.back, usize::MAX);
        let made = how(self);
        self.open.remove(&look);
        if self.back >= number {
            self.done.insert(look, made.clone());
            self.back = before;
        } else {
            self.back = self.back.min(before);
        }
        made
    }

    fn code(&self, frame: usize) -> &'p Code<'f> {
        &self.program.bodies[self.frames[frame].body]
    }

    fn frame(&mut self, body: usize, given: Given, far: usize) -> usize {
        *self.known.entry((body, given)).or_insert_with(|| {
            self.frames.push(Frame { body, given, far });
            self.frames.len() - 1
        })
    }

    /// `steps` into `value`.
    fn value(
        &mut self,
        frame: usize,
        at: Spot,
        value: &Value<&'f str>,
        steps: &[Step<&'f str>],
    ) -> Made {
        match value {
            Value::Place(place) => {
                let steps = [&place.steps, steps].concat();
                let local = place.local;
                self.place(frame, at, Place { local, steps })
            }
            Value::Fixed(text) => {
                Some(Truth::DoesNotHold(format!("it is the fixed value {text}")))
            }
            Value::Function(path) if self.source.calls.contains(path) => {
                Some(Truth::Holds)
            }
            Value::Function(path) => match self.program.body(at.body, path) {
                Some(body) => self.given_back(frame, body, Given::ByRunner, &[]),
                None => Some(Truth::NO),
            },
            Value::Untold => Some(Truth::unknown("the facts do not tell what it is")),
        }
    }

    fn place(&mut self, frame: usize, at: Spot, place: Place<&'f str>) -> Made {
        let from_field = |step: &Step<&str>| matches!(step, Step::Field(path) if self.source.fields.contains(path));
        if place.steps.iter().any(from_field) {
            return Some(Truth::Holds);
        }
        let look = Look::Place(frame, at, place.clone());
        self.once(look, |walk| {
            let made = walk.written(frame, at, &place);
            let Some(Truth::NotKnown(_)) = made else {
                return made;
            };
            let field =
                place
                    .steps
                    .iter()
                    .enumerate()
                    .rev()
                    .find_map(|(at, step)| match step {
                        Step::Field(path) if !is_language(path) => Some((at, path)),
                        _ => None,
                    });
            let Some((at, field)) = field else {
                return made;
            };
            let far = walk.frames[frame].far + 1;
            walk.set(field, &place.steps[at + 1..], far).or(made)
        })
    }

    /// What a field is given in all places that set it, whatever holds it.
    fn set(&mut self, field: &'f str, rest: &[Step<&'f str>], far: usize) -> Made {
        let name = short(field);
        if far > FAR {
            return Some(Truth::unknown(format!("{name} is set too far from here")));
        }
        let look = Look::Field(field, rest.to_vec());
        self.once(look, |walk| {
            let program = walk.program;
            let (of, last) = field.rsplit_once("::")?;
            let at = last.parse().ok().or_else(|| {
                let fields = program.fields_of(of);
                fields.iter().position(|field| *field == last)
            })?;
            let mut all = Vec::new();
            for spot in program.makers(of) {
                let value = program.write(spot)?.of.get(at)?;
                let frame = walk.frame(spot.body, Given::ByAll, far);
                all.push((spot, walk.value(frame, spot, value, rest)));
            }
            for spot in program.setters(field) {
                let frame = walk.frame(spot.body, Given::ByAll, far);
                let made = match program.write(spot) {
                    Some(write) => walk.assigned(frame, spot, write, rest),
                    None => walk.answered(frame, spot, program.call(spot)?, rest),
                };
                all.push((spot, made));
            }
            for spot in program.lenders(field) {
                let may = format!("{name} may change at {}", program.told(spot));
                all.push((spot, Some(Truth::NotKnown(may))));
            }
            walk.agreed(&name, all)
        })
    }

    /// What all places that set the field say together: which of them set the one that is asked about is not known.
    fn agreed(&self, name: &str, all: Vec<(Spot, Made)>) -> Made {
        let told = |spot: &Spot| self.program.told(*spot);
        let mut all = all
            .iter()
            .filter_map(|(spot, made)| Some((spot, made.as_ref()?)));
        let (first, made) = all.next()?;
        for (spot, other) in all {
            match (made, other) {
                (Truth::Holds, Truth::Holds)
                | (Truth::DoesNotHold(_), Truth::DoesNotHold(_)) => {}
                (_, Truth::NotKnown(why)) | (Truth::NotKnown(why), _) => {
                    return Some(Truth::unknown(format!("it is read from {name}: {why}")));
                }
                _ => {
                    return Some(Truth::unknown(format!(
                        "it is read from {name}, which is set otherwise at {} than at {}",
                        told(first),
                        told(spot)
                    )));
                }
            }
        }
        Some(match made {
            Truth::DoesNotHold(why) => Truth::DoesNotHold(format!(
                "it is read from {name}, {}: {why}",
                told(first)
            )),
            other => other.clone(),
        })
    }

    /// What the writes give `place` that reach `at`.
    fn written(&mut self, frame: usize, at: Spot, place: &Place<&'f str>) -> Made {
        let code = self.code(frame);
        let reaching = Reaching::of(code, at, place);
        let unset = reaching.whole.is_empty() && !reaching.from_start;
        let mut whole = None;
        for spot in reaching.whole {
            let one = self.write(frame, spot, place);
            whole = self.ways.join(whole, one);
        }
        if reaching.from_start {
            let one = self.argument(frame, place);
            whole = self.ways.join(whole, one);
        }
        for spot in reaching.parts {
            if whole == Some(Truth::Holds) {
                return whole;
            }
            whole = or(whole, self.write(frame, spot, place));
        }
        // What is given beside a borrow that may change the place may go into it.
        for (block, call) in code.calls() {
            if whole == Some(Truth::Holds) {
                return whole;
            }
            let Some(lent) = call
                .args
                .iter()
                .position(|arg| code.lent(arg).is_some_and(|lent| meet(&lent, place)))
            else {
                continue;
            };
            if code.behind(block)[at.block] {
                let spot = Spot {
                    body: at.body,
                    block,
                    at: code.blocks()[block].writes.len(),
                };
                whole = or(whole, self.changed(frame, spot, call, lent));
            }
        }
        whole.or_else(|| {
            unset.then(|| Truth::unknown("it is set nowhere that the facts show"))
        })
    }

    /// What one write gives `place`.
    fn write(&mut self, frame: usize, spot: Spot, place: &Place<&'f str>) -> Made {
        let program = self.program;
        match program.write(spot) {
            Some(write) => {
                let rest = place.steps.get(write.to.steps.len()..).unwrap_or(&[]);
                self.assigned(frame, spot, write, rest)
            }
            None => {
                let call = program.call(spot)?;
                let rest = place.steps.get(call.result.steps.len()..).unwrap_or(&[]);
                self.answered(frame, spot, call, rest)
            }
        }
    }

    fn assigned(
        &mut self,
        frame: usize,
        spot: Spot,
        write: &'p Write<&'f str>,
        rest: &[Step<&'f str>],
    ) -> Made {
        match (&write.makes, rest) {
            // What a borrow points to is what was borrowed.
            (Makes::Borrow, [Step::Behind, rest @ ..])
            | (Makes::Same | Makes::Borrow, rest) => {
                self.any(frame, spot, &write.of, rest)
            }
            (Makes::Untold, _) => {
                Some(Truth::unknown("the facts do not tell how it is made"))
            }
            (Makes::Tuple, [Step::Part(at), rest @ ..]) => {
                self.value(frame, spot, write.of.get(*at)?, rest)
            }
            (Makes::Made(path), [_, ..]) => {
                let (at, rest) = match self.part(path, rest) {
                    Part::At(at, rest) => (at, rest),
                    Part::Another => return None,
                    Part::Whole => return self.any(frame, spot, &write.of, &[]),
                };
                self.value(frame, spot, write.of.get(at)?, rest)
            }
            (Makes::Closure(path), _) => {
                let made = match self.program.body(spot.body, path) {
                    Some(body) => self.given_back(frame, body, Given::ByRunner, &[]),
                    None => None,
                };
                or(made, self.any(frame, spot, &write.of, &[]))
            }
            _ => self.any(frame, spot, &write.of, &[]),
        }
    }

    /// Which of the values that make `made` the steps lead to.
    fn part<'s>(&self, made: &str, steps: &'s [Step<&'f str>]) -> Part<'s, 'f> {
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
            let fields = self.program.fields_of(made);
            fields.iter().position(|field| *field == name)
        };
        name.parse()
            .ok()
            .or_else(named)
            .map_or(Part::Whole, |at| Part::At(at, rest))
    }

    /// Whether one of several values comes from the source.
    fn any(
        &mut self,
        frame: usize,
        at: Spot,
        of: &[Value<&'f str>],
        steps: &[Step<&'f str>],
    ) -> Made {
        let mut any = None;
        for value in of {
            any = or(any, self.value(frame, at, value, steps));
            if any == Some(Truth::Holds) {
                break;
            }
        }
        any.or(if of.is_empty() { Some(Truth::NO) } else { None })
    }

    /// What a call answers.
    fn answered(
        &mut self,
        frame: usize,
        spot: Spot,
        call: &'p Call<&'f str>,
        rest: &[Step<&'f str>],
    ) -> Made {
        if self.source.calls.contains(call.to) || self.source.calls.contains(call.real) {
            return Some(Truth::Holds);
        }
        let name = short(call.real);
        let bodies = self.program.bodies_of(call.real);
        if let Some(body) = self.program.body(spot.body, call.real)
            && !call.dynamic
        {
            let far = self.frames[frame].far;
            return if far < FAR {
                self.given_back(frame, body, Given::ByCall(frame, spot), rest)
            } else {
                Some(Truth::unknown(format!(
                    "{name} makes it, too far from here"
                )))
            };
        }
        let given = self.any(frame, spot, &call.args, &[]);
        if given.is_none() && is_language(call.real) {
            return None;
        }
        let given = given.unwrap_or(Truth::NO);
        let field = rest.iter().rev().find_map(|step| match step {
            Step::Field(path) if !is_language(path) => Some(path),
            _ => None,
        });
        Some(given.unless_told(|| {
            if !call.dynamic && !bodies.is_empty() {
                Some(format!(
                    "{name} makes it, and several functions have this path"
                ))
            } else if call.to.is_empty() {
                Some("a function that was handed on makes it".to_owned())
            } else if call.dynamic {
                Some(format!("{name} makes it, a trait's function of some type"))
            } else if let Some(field) = field {
                Some(format!(
                    "it is read from {}, which is set elsewhere",
                    short(field)
                ))
            } else if is_cell(call.real) {
                Some("it lies in a cell or a lock, which others may fill".to_owned())
            } else if is_language(call.real) {
                None
            } else {
                Some(format!("{name} makes it, in a crate that was not read"))
            }
        }))
    }

    /// What a call may put into a value that is lent to it as its argument `lent`.
    fn changed(
        &mut self,
        frame: usize,
        spot: Spot,
        call: &'p Call<&'f str>,
        lent: usize,
    ) -> Made {
        let mut made = None;
        for (at, arg) in call.args.iter().enumerate() {
            if at != lent {
                made = or(made, self.value(frame, spot, arg, &[]));
            }
        }
        if is_language(call.real) {
            return made;
        }
        let may = Truth::unknown(format!("{} may change it", short(call.real)));
        or(made, Some(may))
    }

    /// What a body gives back.
    fn given_back(
        &mut self,
        frame: usize,
        body: usize,
        given: Given,
        rest: &[Step<&'f str>],
    ) -> Made {
        let far = self.frames[frame].far + 1;
        if far > FAR {
            return Some(Truth::unknown("it is made too far from here"));
        }
        let inner = self.frame(body, given, far);
        let blocks = self.program.bodies[body].blocks();
        let mut made = None;
        for (block, one) in blocks.iter().enumerate() {
            if matches!(one.end, End::Return) {
                let at = Spot {
                    body,
                    block,
                    at: one.writes.len(),
                };
                let back = Place {
                    local: 0,
                    steps: rest.to_vec(),
                };
                let one = self.place(inner, at, back);
                made = self.ways.join(made, one);
            }
        }
        made
    }

    /// What a body is given as `place`.
    fn argument(&mut self, frame: usize, place: &Place<&'f str>) -> Made {
        let code = self.code(frame);
        let Frame { body, given, far } = self.frames[frame];
        let Place { local, steps } = place;
        if *local == 0 || *local > code.facts.args {
            return None;
        }
        if code.is_closure() && *local == 1 {
            let (Some(maker), [Step::Part(at), rest @ ..]) =
                (self.program.maker(body), steps.as_slice())
            else {
                return Some(Truth::unknown("it is the closure itself"));
            };
            let value = self.program.write(maker)?.of.get(*at)?;
            let around = self.frame(maker.body, Given::ByAll, far + 1);
            return self.value(around, maker, value, rest);
        }
        match given {
            Given::ByRunner => None,
            Given::ByCall(up, spot) if code.is_closure() => {
                let args = self.program.call(spot)?.args.get(1)?;
                let steps = [&[Step::Part(local - 2)], steps.as_slice()].concat();
                self.value(up, spot, args, &steps)
            }
            Given::ByCall(up, spot) => {
                let arg = self.program.call(spot)?.args.get(local - 1)?;
                self.value(up, spot, arg, steps)
            }
            Given::ByAll if code.is_closure() => Some(Truth::unknown(format!(
                "whoever runs the closure at {}:{} gives it",
                code.facts.file, code.facts.line
            ))),
            Given::ByAll => Some(self.from_callers(frame, place)),
        }
    }

    fn from_callers(&mut self, frame: usize, place: &Place<&'f str>) -> Truth {
        let program = self.program;
        let code = self.code(frame);
        let far = self.frames[frame].far + 1;
        let path = code.facts.path;
        let (name, as_what) = (short(path), code.given(place.local));
        let gives = format!("the caller of {name} gives it as {as_what}");
        if far > FAR {
            return Truth::unknown(gives);
        }
        let mut made = None;
        for caller in program.callers(path) {
            let Some(arg) = program
                .call(caller)
                .and_then(|call| call.args.get(place.local - 1))
            else {
                continue;
            };
            let up = self.frame(caller.body, Given::ByAll, far);
            let one = self.value(up, caller, arg, &place.steps);
            let one = one.map(|one| match one {
                Truth::DoesNotHold(why) => {
                    let why = if why.is_empty() {
                        String::new()
                    } else {
                        format!(": {why}")
                    };
                    Truth::DoesNotHold(format!(
                        "{gives}, at {}{why}",
                        program.told(caller)
                    ))
                }
                told => told,
            });
            made = self.ways.join(made, one);
        }
        let traits = code.facts.implements.is_some();
        if traits || !program.handed(path).is_empty() {
            let open = format!("{gives}, also where no call names it");
            made = self.ways.join(made, Some(Truth::NotKnown(open)));
        }
        made.unwrap_or_else(|| Truth::NotKnown(format!("{gives}, and none is seen")))
    }
}

/// What steps into a struct or a variant lead to.
enum Part<'s, 'f> {
    /// This one of its values, and the steps that are left.
    At(usize, &'s [Step<&'f str>]),
    /// A variant that it is not.
    Another,
    /// Something that the facts do not tell apart.
    Whole,
}

/// Whether one of the places is a part of the other.
fn meet(one: &Place<&str>, other: &Place<&str>) -> bool {
    one.local == other.local
        && one
            .steps
            .iter()
            .zip(&other.steps)
            .all(|(one, two)| one == two)
}

/// The writes to a place that a spot may still see.
struct Reaching {
    /// Those that give it whole.
    whole: BTreeSet<Spot>,
    /// Those that give a part of it.
    parts: BTreeSet<Spot>,
    /// Whether a way comes from the body's start without one that gives it whole.
    from_start: bool,
}

impl Reaching {
    fn of(code: &Code<'_>, at: Spot, place: &Place<&str>) -> Self {
        let mut reaching = Self {
            whole: BTreeSet::new(),
            parts: BTreeSet::new(),
            from_start: false,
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
                    todo.push(spot);
                }
            }
        }
        reaching
    }

    /// Takes the writes of a block before `end`, and tells whether one gives the place whole.
    fn in_block(&mut self, code: &Code<'_>, end: Spot, place: &Place<&str>) -> bool {
        let writes = &code.blocks()[end.block].writes[..end.at];
        writes
            .iter()
            .enumerate()
            .rev()
            .any(|(at, write)| self.takes(Spot { at, ..end }, &write.to, place))
    }

    fn takes(&mut self, spot: Spot, to: &Place<&str>, place: &Place<&str>) -> bool {
        if !meet(to, place) {
            return false;
        }
        let whole = to.steps.len() <= place.steps.len();
        if whole {
            self.whole.insert(spot);
        } else {
            self.parts.insert(spot);
        }
        whole
    }
}
