//! Runs a check: finds its places and asks each what the check asks.

use crate::{
    answer::{
        Answer,
        Found,
        Meant,
    },
    bound::{
        Bound,
        Left,
    },
    facts::{
        self,
        Call,
        End,
        Makes,
        Step,
        Value,
    },
    names::{
        fails_alike,
        fits,
        is_language,
        short,
        unmarked,
    },
    order::Order,
    origin::{
        Origin,
        Source,
    },
    program::{
        Code,
        Program,
        Spot,
    },
    text::{
        Ask,
        Check,
        Find,
        From,
        Name,
    },
    truth::{
        Asked,
        Truth,
        Ways,
    },
};
use std::{
    cell::RefCell,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    rc::Rc,
};
use thiserror::Error;

/// Why a check does not run on this code.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("line {line}, column {column}: {why}")]
pub struct Refused {
    /// The line of the check's text, from 1.
    pub line: usize,
    /// The column, from 1.
    pub column: usize,
    /// What the code has not.
    pub why: String,
}

impl Name {
    fn refused(&self, why: String) -> Refused {
        Refused {
            line: self.line,
            column: self.column,
            why,
        }
    }

    /// The paths among `of` that it names.
    fn among<'f>(
        &self,
        of: impl IntoIterator<Item = &'f str>,
        what: &str,
    ) -> Result<BTreeSet<&'f str>, Refused> {
        let named: BTreeSet<_> = of
            .into_iter()
            .filter(|path| fits(&self.said, path))
            .collect();
        if named.is_empty() {
            let said = &self.said;
            return Err(self.refused(format!("no {what} is called `{said}`")));
        }
        Ok(named)
    }
}

/// A place that a check is about.
struct Place<'f> {
    spot: Spot,
    kind: Kind<'f>,
}

enum Kind<'f> {
    /// A call of the function with this path.
    Call(&'f str),
    /// A call of a trait's function, which may run the one with this path.
    Maybe(&'f str),
    /// The function is handed on.
    Handed,
    /// This struct or variant is made.
    Made(&'f str),
    /// The function's answer is set.
    Out,
    /// The function gives back a future, and its answer is set in there.
    Later,
    /// The code branches by an enum.
    Match(Branches<'f>),
}

/// The variants of an enum where the code branches by it.
struct Branches<'f> {
    all: BTreeSet<&'f str>,
    named: BTreeSet<&'f str>,
    /// Whether code runs for those that are not named.
    rest: bool,
}

/// What a check asks, with its names found in the code.
enum Question<'c, 'p, 'f> {
    Not(Box<Self>),
    Either(Vec<Self>),
    In(BTreeSet<&'f str>),
    Given(&'c Name, RefCell<Origin<'p, 'f>>, Asked),
    After(Order<'p, 'f>, Asked),
    Mark,
    OutOfLoop,
    NamesAll,
}

/// A check on its way through the code.
struct Run<'p, 'f> {
    program: &'p Program<'f>,
    meant: Vec<Meant>,
    bound: Rc<Left>,
    /// The functions that it is about and that code which was not read runs too.
    elsewhere: Vec<String>,
}

impl Check {
    /// What the check finds in the code.
    pub fn run<'f>(&self, program: &Program<'f>) -> Result<Answer, Refused> {
        self.run_within(program, Bound::default())
    }

    /// The same, with another end.
    pub fn run_within<'f>(
        &self,
        program: &Program<'f>,
        bound: Bound,
    ) -> Result<Answer, Refused> {
        let mut run = Run {
            program,
            meant: Vec::new(),
            bound: Rc::new(Left::of(bound)),
            elsewhere: Vec::new(),
        };
        let places = run.places(&self.find)?;
        let only = run.questions(&self.only, &self.find, Asked::Every)?;
        let must = run.questions(&self.must, &self.find, Asked::Every)?;
        let (mut found, mut left) = (Vec::new(), 0);
        for place in &places {
            let truth = match run.all(place, &only) {
                Truth::DoesNotHold(_) => {
                    left += 1;
                    continue;
                }
                Truth::Holds => run.all(place, &must),
                Truth::NotKnown(why) => {
                    let why = format!("whether it is meant: {why}");
                    run.all(place, &must).or_unknown(|| why)
                }
            };
            found.push(run.found(place, truth));
        }
        found.sort();
        Ok(Answer {
            check: self.name.clone(),
            crates: program.crates().into_iter().map(str::to_owned).collect(),
            tests: program.tests(),
            meant: run.meant,
            places: found,
            left,
            elsewhere: run.elsewhere,
            finished: !run.bound.is_late(),
        })
    }
}

impl<'p, 'f> Run<'p, 'f> {
    fn found(&self, place: &Place<'f>, truth: Truth) -> Found {
        let code = &self.program.bodies[place.spot.body].facts;
        let truth = match place.kind {
            Kind::Handed => truth
                .or_unknown(|| "it is handed on here, and called elsewhere".to_owned()),
            Kind::Maybe(_) => truth.or_unknown(|| {
                "a trait's function is called, which may be this one".to_owned()
            }),
            Kind::Later => Truth::NotKnown(
                "it is async, and the ways out of what is waited for are not followed"
                    .to_owned(),
            ),
            _ => truth,
        };
        Found {
            file: code.file.to_owned(),
            line: self.program.line(place.spot).unwrap_or(code.line),
            function: short(code.item),
            truth,
        }
    }

    /// The paths among `of` that `name` names.
    fn named(
        &mut self,
        name: &Name,
        of: impl IntoIterator<Item = &'f str>,
        what: &str,
    ) -> Result<BTreeSet<&'f str>, Refused> {
        let named = name.among(of, what)?;
        if !self.meant.iter().any(|one| one.said == name.said) {
            self.meant.push(Meant {
                said: name.said.clone(),
                paths: named.iter().map(|path| unmarked(path)).collect(),
            });
        }
        Ok(named)
    }

    fn places(&mut self, find: &Find) -> Result<Vec<Place<'f>>, Refused> {
        let program = self.program;
        Ok(match find {
            Find::Calls(name) => {
                let paths = self.named(name, program.functions(), "function")?;
                let elsewhere = paths.iter().filter(|path| program.runs_elsewhere(path));
                self.elsewhere = elsewhere.map(|path| unmarked(path)).collect();
                self.calls(&paths)
            }
            Find::Makes(name) => {
                let made = self.named(name, program.made(), "type that is made")?;
                let places = made.into_iter().flat_map(|path| {
                    let made = program.makers(path).into_iter().map(move |spot| Place {
                        spot,
                        kind: Kind::Made(path),
                    });
                    let handed = program.handed(path).into_iter().map(|spot| Place {
                        spot,
                        kind: Kind::Handed,
                    });
                    made.chain(handed)
                });
                places.collect()
            }
            Find::WaysOut(name) => {
                let own = self.named(name, program.own(), "function of ours")?;
                let bodies = own.into_iter().flat_map(|path| program.bodies_of(path));
                bodies
                    .flat_map(|body| {
                        let later = program.is_async(*body);
                        program.ways_out(*body).into_iter().map(move |spot| Place {
                            spot,
                            kind: if later { Kind::Later } else { Kind::Out },
                        })
                    })
                    .collect()
            }
            Find::Matches(name) => {
                let enums = self.named(name, program.enums(), "enum of ours")?;
                let mut places = Vec::new();
                for path in enums {
                    places.extend(self.matches(path));
                }
                places
            }
        })
    }

    fn calls(&self, paths: &BTreeSet<&'f str>) -> Vec<Place<'f>> {
        let program = self.program;
        let mut places = BTreeMap::new();
        let mut put = |spot: Spot, kind: Kind<'f>| {
            places.entry(spot).or_insert(kind);
        };
        for path in paths {
            for spot in program.callers(path) {
                put(spot, Kind::Call(path));
            }
        }
        for path in paths {
            for spot in program.handed(path) {
                put(spot, Kind::Handed);
            }
            // The facts name a type's function that is handed on by its trait alone.
            let bodies = program.bodies_of(path).iter();
            let traits = bodies.filter_map(|body| program.bodies[*body].facts.implements);
            for of in traits {
                let called = program.callers(of).into_iter();
                let maybe = called
                    .filter(|spot| program.call(*spot).is_some_and(|call| call.dynamic));
                maybe.for_each(|spot| put(spot, Kind::Maybe(path)));
                let handed = program.handed(of).into_iter();
                handed.for_each(|spot| put(spot, Kind::Handed));
            }
        }
        places
            .into_iter()
            .map(|(spot, kind)| Place { spot, kind })
            .collect()
    }

    /// Where the code branches by the enum with this path. A `match` may branch more than once by one value.
    fn matches(&self, path: &str) -> Vec<Place<'f>> {
        let program = self.program;
        let Some(of) = program.type_of(path) else {
            return Vec::new();
        };
        let mut places = Vec::new();
        let asked: BTreeSet<_> = program
            .asked(path)
            .into_iter()
            .map(|spot| spot.body)
            .collect();
        for body in asked {
            let code = &program.bodies[body];
            let mut matches: BTreeMap<_, (Spot, Branches<'f>)> = BTreeMap::new();
            for (block, at, write) in code.writes() {
                let (Makes::VariantOf(one), [Value::Place(value)]) =
                    (&write.makes, write.of.as_slice())
                else {
                    continue;
                };
                let End::Switch {
                    on: Value::Place(on),
                    values,
                    other,
                } = &code.blocks()[block].end
                else {
                    continue;
                };
                if *one != path || *on != write.to {
                    continue;
                }
                let (_, branches) =
                    matches.entry((write.line, value)).or_insert_with(|| {
                        let all = of.variants.iter().map(|one| one.name).collect();
                        let branches = Branches {
                            all,
                            named: BTreeSet::new(),
                            rest: false,
                        };
                        (Spot { body, block, at }, branches)
                    });
                let named = of
                    .variants
                    .iter()
                    .filter(|one| values.iter().any(|(number, _)| *number == one.number));
                branches.named.extend(named.map(|one| one.name));
                branches.rest |= !matches!(code.blocks()[*other].end, End::Dead);
            }
            places.extend(matches.into_values().map(|(spot, branches)| Place {
                spot,
                kind: Kind::Match(branches),
            }));
        }
        places
    }

    fn questions<'c>(
        &mut self,
        asks: &'c [Ask],
        find: &Find,
        asked: Asked,
    ) -> Result<Vec<Question<'c, 'p, 'f>>, Refused> {
        asks.iter()
            .map(|ask| self.question(ask, find, asked))
            .collect()
    }

    fn question<'c>(
        &mut self,
        ask: &'c Ask,
        find: &Find,
        asked: Asked,
    ) -> Result<Question<'c, 'p, 'f>, Refused> {
        let program = self.program;
        Ok(match ask {
            Ask::Not(ask) => match &**ask {
                // What ways are asked of is not so where it is so on none.
                Ask::Given(..) | Ask::After(_) | Ask::MaybeAfter(_) => {
                    self.question(ask, find, Asked::No)?
                }
                ask => Question::Not(Box::new(self.question(ask, find, asked)?)),
            },
            Ask::Either(asks) => Question::either(self.questions(asks, find, asked)?),
            Ask::In(name) => {
                Question::In(self.named(name, program.own(), "function of ours")?)
            }
            Ask::Given(which, from) => {
                self.is_given(which, find)?;
                let mut source = Source::default();
                match from {
                    From::Calls(name) => {
                        source.calls =
                            self.named(name, program.functions(), "function")?;
                    }
                    From::Field(name) => {
                        source.fields =
                            self.named(name, program.fields(), "field that is read")?;
                    }
                }
                let origin = Origin::new(program, source, Rc::clone(&self.bound));
                Question::Given(which, RefCell::new(origin), asked)
            }
            Ask::After(name) | Ask::MaybeAfter(name) => {
                let of = self.named(name, program.functions(), "function")?;
                let asked = match (ask, asked) {
                    (Ask::MaybeAfter(_), Asked::Every) => Asked::Some,
                    _ => asked,
                };
                let order = Order::new(program, of, Rc::clone(&self.bound));
                Question::After(order, asked)
            }
            Ask::ByQuestion => Question::Mark,
            Ask::OutOfLoop => Question::OutOfLoop,
            Ask::NamesAll => Question::NamesAll,
        })
    }

    /// Refuses the name of an argument or a field that nothing which `find` names has.
    fn is_given(&self, which: &Name, find: &Find) -> Result<(), Refused> {
        let program = self.program;
        let (names, what): (BTreeSet<String>, _) = match find {
            Find::Calls(of) => {
                let paths = of
                    .among(program.own(), "function of ours")
                    .unwrap_or_default();
                let bodies = paths.into_iter().flat_map(|path| program.bodies_of(path));
                let given = bodies.flat_map(|body| program.bodies[*body].all_given());
                (given.map(str::to_owned).collect(), "argument")
            }
            Find::Makes(of) => {
                let paths = of.among(program.made(), "type").unwrap_or_default();
                let fields = paths.into_iter().flat_map(|path| program.fields_of(path));
                (fields.map(|&field| field.to_owned()).collect(), "field")
            }
            Find::WaysOut(_) | Find::Matches(_) => return Ok(()),
        };
        if which.said.parse::<usize>().is_ok_and(|at| at > 0)
            || names.contains(&which.said)
        {
            return Ok(());
        }
        let known: Vec<_> = names.into_iter().collect();
        let known = if known.is_empty() {
            "give its number from 1".to_owned()
        } else {
            format!("there are {}", known.join(", "))
        };
        Err(which.refused(format!("no {what} is called `{}`: {known}", which.said)))
    }

    fn holds(&self, place: &Place<'f>, ask: &Question<'_, 'p, 'f>) -> Truth {
        let program = self.program;
        let code = &program.bodies[place.spot.body];
        match ask {
            Question::Not(ask) => self.holds(place, ask).not(),
            Question::Either(asks) => {
                let holds = asks.iter().map(|ask| self.holds(place, ask));
                holds.fold(Truth::NO, Truth::or)
            }
            Question::In(functions) => Truth::of(functions.contains(code.facts.item)),
            Question::Given(which, origin, asked) => match self.given(place, which) {
                Ok(value) => origin.borrow_mut().of(place.spot, value).read(*asked),
                Err(why) => Truth::NotKnown(why),
            },
            Question::After(order, asked) => {
                let ways = match self.fails_by(place, order) {
                    Truth::Holds => {
                        Ways::no(|| "it is that step itself which failed".to_owned())
                    }
                    Truth::DoesNotHold(_) => order.before(place.spot),
                    // Where it never ran, it did not fail either.
                    Truth::NotKnown(why) => {
                        order.before(place.spot).unsure(move || why.clone())
                    }
                };
                // Whoever it is handed to runs it later.
                let ways = match place.kind {
                    Kind::Handed => ways.doubted(|| {
                        "it is handed on here, and called elsewhere".to_owned()
                    }),
                    _ => ways,
                };
                ways.read(*asked)
            }
            Question::Mark => Truth::of(self.question_mark(place).is_some()),
            Question::OutOfLoop => Truth::of(code.leaves_loop(place.spot.block)),
            Question::NamesAll => match &place.kind {
                Kind::Match(branches) => branches.names_all(),
                _ => Truth::NO,
            },
        }
    }

    fn all(&self, place: &Place<'f>, asks: &[Question<'_, 'p, 'f>]) -> Truth {
        let holds = asks.iter().map(|ask| self.holds(place, ask));
        holds.fold(Truth::Holds, Truth::and)
    }

    /// The value that a place gives as `which`.
    fn given(
        &self,
        place: &Place<'f>,
        which: &Name,
    ) -> Result<&'p Value<&'f str>, String> {
        let program = self.program;
        let (values, named): (&'p [Value<&'f str>], Option<usize>) = match place.kind {
            Kind::Call(path) | Kind::Maybe(path) => {
                let call = program.call(place.spot);
                let bodies = [path, call.map_or("", |call| call.real)]
                    .into_iter()
                    .flat_map(|path| program.bodies_of(path));
                let mut at =
                    bodies.filter_map(|body| program.bodies[*body].position(&which.said));
                (call.map_or(&[], |call| &call.args), at.next())
            }
            Kind::Made(path) => {
                let fields = program.fields_of(path);
                let at = fields.iter().position(|field| *field == which.said);
                let write = program.write(place.spot);
                (write.map_or(&[], |write| &write.of), at)
            }
            Kind::Handed => {
                return Err("it is handed on here: who runs it gives this".to_owned());
            }
            Kind::Out | Kind::Later | Kind::Match(_) => (&[], None),
        };
        named
            .or_else(|| {
                which
                    .said
                    .parse()
                    .ok()
                    .and_then(|at: usize| at.checked_sub(1))
            })
            .and_then(|at| values.get(at))
            .ok_or_else(|| format!("it is given no `{}`", which.said))
    }

    /// The call by which a `?` leaves there.
    fn question_mark(&self, place: &Place<'f>) -> Option<&'p Call<&'f str>> {
        let program = self.program;
        if program.write(place.spot).is_some() {
            return None;
        }
        let call = program.call(place.spot)?;
        fits("FromResidual::from_residual", call.to).then_some(call)
    }

    /// Whether a `?` leaves there because one of the functions itself failed: that is no later step.
    fn fails_by(&self, place: &Place<'f>, order: &Order<'_, 'f>) -> Truth {
        let failed = self.question_mark(place).and_then(|call| call.args.first());
        let code = &self.program.bodies[place.spot.body];
        let asked = failed.map_or_else(Vec::new, |failed| code.asked(failed, order));
        let itself =
            |call: &Option<&Call<&str>>| call.is_some_and(|call| order.is_one(call));
        if !asked.iter().any(|(call, _)| itself(call)) {
            return Truth::NO;
        }
        match asked.iter().all(|(call, told)| *told && itself(call)) {
            true => Truth::Holds,
            false => Truth::NotKnown(
                "it may be that step itself which failed, or another one".to_owned(),
            ),
        }
    }
}

impl Question<'_, '_, '_> {
    /// One of several. Where they ask the same argument, its value may come from one source on one way and from another
    /// on the next.
    fn either(asks: Vec<Self>) -> Self {
        let mut joined: Vec<Self> = Vec::new();
        for ask in asks {
            let Self::Given(which, origin, asked) = ask else {
                joined.push(ask);
                continue;
            };
            let same = joined.iter_mut().find_map(|one| match one {
                Self::Given(of, into, how) if of.said == which.said && *how == asked => {
                    Some(into)
                }
                _ => None,
            });
            match same {
                Some(into) if asked != Asked::No => {
                    into.get_mut().join(origin.into_inner());
                }
                _ => joined.push(Self::Given(which, origin, asked)),
            }
        }
        Self::Either(joined)
    }
}

impl Branches<'_> {
    fn names_all(&self) -> Truth {
        let left: Vec<_> = self.all.difference(&self.named).copied().collect();
        if self.rest && !left.is_empty() {
            Truth::DoesNotHold(format!("not named: {}", left.join(", ")))
        } else {
            Truth::Holds
        }
    }
}

impl<'f> Code<'f> {
    /// The names of what it is given.
    fn all_given(&self) -> impl Iterator<Item = &'f str> + use<'_, 'f> {
        let given = self.locals().iter().skip(1).take(self.facts.args);
        given.filter_map(|local| local.name)
    }

    /// Where among what it is given stands the one with this name.
    fn position(&self, name: &str) -> Option<usize> {
        let mut given = self.locals().iter().skip(1).take(self.facts.args);
        given.position(|local| local.name == Some(name))
    }

    /// Whether the way to `block` comes out of a loop and from nowhere else.
    fn leaves_loop(&self, mut block: usize) -> bool {
        for _ in self.blocks() {
            if self.repeats(block) {
                return true;
            }
            match self.before(block) {
                [one] => block = *one,
                _ => return false,
            }
        }
        false
    }

    /// The calls whose failure `value` may be, none for what no call answered, and whether each has come there as it was:
    /// where a function on the way may make a failure of its own, or the value was changed through a borrow or lay in
    /// something else, that is not told.
    fn asked<'c>(
        &'c self,
        value: &'c Value<&'f str>,
        order: &Order<'_, 'f>,
    ) -> Vec<(Option<&'c Call<&'f str>>, bool)> {
        let (mut asked, mut seen) = (Vec::new(), BTreeSet::new());
        let first = Came {
            told: true,
            inside: false,
        };
        let mut todo = vec![(value, first)];
        while let Some((value, came)) = todo.pop() {
            let place = match value {
                Value::Place(place) if place.local > self.facts.args => place,
                _ => {
                    asked.push((None, came.told));
                    continue;
                }
            };
            let inside = place
                .steps
                .iter()
                .any(|step| matches!(step, Step::Variant("Continue" | "Ok" | "Some")));
            let came = Came {
                told: came.told && !self.changes_by_borrow(place.local),
                inside: came.inside || inside,
            };
            if !seen.insert((place.local, came)) {
                continue;
            }
            todo.extend(self.put_into(place.local).map(|of| (of, came.untold())));
            let writes = self.writes().map(|(_, _, write)| write);
            for write in writes.filter(|write| self.gives(&write.to, place.local)) {
                let same = matches!(write.makes, Makes::Same | Makes::Borrow);
                let came = if same { came } else { came.untold() };
                todo.extend(write.of.iter().map(|of| (of, came)));
            }
            let calls = self.calls().map(|(_, call)| call);
            let calls = calls.filter(|call| self.gives(&call.result, place.local));
            let (own, of_language): (Vec<_>, Vec<_>) =
                calls.partition(|call| order.is_one(call) || !is_language(call.real));
            // What lies where a step succeeded is no failure of it.
            let failed = !came.told || !came.inside;
            let own = own.into_iter().map(|call| failed.then_some(call));
            asked.extend(own.map(|call| (call, came.told)));
            for call in of_language {
                // A failure of the first thing that it is given goes on as it is.
                let alike = usize::from(fails_alike(call.real)).min(call.args.len());
                let (alike, rest) = call.args.split_at(alike);
                todo.extend(alike.iter().map(|of| (of, came)));
                todo.extend(rest.iter().map(|of| (of, came.untold())));
            }
        }
        asked
    }

    /// Whether what is given to `to` goes into `local`, also through a borrow of it.
    fn gives(&self, to: &facts::Place<&'f str>, local: usize) -> bool {
        to.local == local || self.borrowed(to).is_some_and(|to| to.local == local)
    }

    /// Whether `local` may be changed through a borrow.
    fn changes_by_borrow(&self, local: usize) -> bool {
        let places = self.writes().map(|(_, _, write)| &write.to);
        let mut places = places.chain(self.calls().map(|(_, call)| &call.result));
        self.lent().iter().any(|lent| lent.place.local == local)
            || self.perhaps().iter().any(|(_, of)| of.local == local)
            || places.any(|to| to.local != local && self.gives(to, local))
    }
}

/// How a value came to where it is asked for.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Came {
    /// Whether it is as it was answered.
    told: bool,
    /// Whether it lay in what a step that succeeded answered.
    inside: bool,
}

impl Came {
    /// The same, where it may be another value than what was answered.
    fn untold(self) -> Self {
        Self {
            told: false,
            ..self
        }
    }
}

impl<'f> Program<'f> {
    /// Where the answer of a body is set.
    fn ways_out(&self, body: usize) -> Vec<Spot> {
        let code = &self.bodies[body];
        let live = code.reached(&[0], &BTreeSet::new());
        let writes = code
            .writes()
            .filter(|(_, _, write)| write.to.local == 0)
            .map(|(block, at, _)| Spot { body, block, at });
        let calls = code.calls().filter(|(_, call)| call.result.local == 0);
        let calls = calls.map(|(block, _)| Spot {
            body,
            block,
            at: code.blocks()[block].writes.len(),
        });
        writes
            .chain(calls)
            .filter(|spot| live[spot.block])
            .collect()
    }
}
