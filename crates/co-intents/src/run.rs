//! Runs a check: finds its places and asks each what the check asks.

use crate::{
    above::{
        Above,
        Along,
        Asks,
        GoesOn,
        Up,
    },
    answer::{
        Answer,
        Found,
        Gone,
        Meant,
        NotRead,
    },
    bound::{
        Bound,
        Left,
    },
    cases::Case,
    closures::Runners,
    deeds::Deed,
    facts::{
        End,
        Kind as BodyKind,
        Makes,
        Value,
        Why,
    },
    fate::Fate,
    names::{
        fits,
        last,
        near,
        short,
        unmarked,
    },
    order::{
        Before,
        Behind,
        Onward,
        Order,
    },
    origin::{
        Origin,
        Source,
        Thing,
    },
    program::{
        Code,
        Program,
        Spot,
    },
    text::{
        Ask,
        Check,
        Condition,
        Does,
        Find,
        From,
        Line,
        Name,
        Step,
    },
    truth::{
        Asked,
        Fit,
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
    path::Path,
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
    ) -> Result<BTreeSet<&'f str>, Vec<&'f str>> {
        let of: Vec<_> = of.into_iter().collect();
        let named = of.iter().copied().filter(|path| fits(&self.said, path));
        let named: BTreeSet<_> = named.collect();
        match named.is_empty() {
            true => Err(near(&self.said, of)),
            false => Ok(named),
        }
    }
}

impl Step {
    /// The names of the arguments or the fields that its places have.
    fn given<'n>(&'n self, program: &'n Program<'_>) -> BTreeSet<&'n str> {
        match self.does {
            Does::Call => {
                let own = program.own().iter().copied();
                let paths = self.name.among(own).unwrap_or_default();
                let bodies = paths.into_iter().flat_map(|path| program.bodies_of(path));
                let given = bodies.flat_map(|body| program.bodies[*body].all_given());
                given.collect()
            }
            Does::Make => {
                let paths = self.name.among(program.made()).unwrap_or_default();
                let fields = paths.into_iter().flat_map(|path| program.fields_of(path));
                fields.copied().collect()
            }
            Does::Set | Does::Read => [last(&self.name.said)].into(),
        }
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
    /// This field is set.
    Set(&'f str),
    /// This field is lent to be changed.
    Lent,
    /// A field is read.
    Read,
    /// The function's answer is set.
    Out,
    /// The function gives back a future, and its answer is set in there.
    Later,
    /// The code branches by an enum.
    Match(Branches<'f>),
    /// The function itself.
    Whole,
}

impl Kind<'_> {
    /// Why a no of this place is not known.
    fn unsure(&self) -> Option<&'static str> {
        match self {
            Self::Handed => Some("it is handed on here, and called elsewhere"),
            Self::Maybe(_) => Some("a trait's function is called, which may be this one"),
            Self::Lent => Some("it is lent here, and may be changed"),
            Self::Later => Some(
                "it is async, and the ways out of what is waited for are not followed",
            ),
            Self::Call(_)
            | Self::Made(_)
            | Self::Set(_)
            | Self::Read
            | Self::Out
            | Self::Match(_)
            | Self::Whole => None,
        }
    }
}

/// The variants of an enum where the code branches by it.
struct Branches<'f> {
    all: BTreeSet<&'f str>,
    named: BTreeSet<&'f str>,
    /// Whether code runs for those that are not named.
    rest: bool,
}

/// A condition with its names found in the code.
struct Asking<'c, 'p, 'f> {
    how: Asked,
    question: Question<'c, 'p, 'f>,
    /// Why a no is not known: a group that it names has a name that the code has not.
    doubt: Option<String>,
}

/// What the code has of some steps of a check.
struct Had<'f> {
    /// The paths of what they name, by what is done with it: one walk answers for all of them.
    of: BTreeMap<Does, BTreeSet<&'f str>>,
    /// The first name of a group that it has not.
    doubt: Option<String>,
}

enum Question<'c, 'p, 'f> {
    Behind(Upwards<'p, 'f, Behind<'p, 'f>>),
    Onward(Upwards<'p, 'f, Onward<'p, 'f>>),
    Below(&'c str),
    InLoop(Upwards<'p, 'f, Loops<'p, 'f>>),
    Given(&'c Name, Box<RefCell<Origin<'p, 'f>>>),
    Error,
    Result(Fate),
    NamesCases(Option<BTreeSet<&'f str>>),
    ReadsFields(BTreeSet<&'f str>),
}

/// How far the ways above a place count.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// Through all that runs its function.
    All,
    /// The same, where a closure counts as where it is made.
    Standing,
    /// The same as `All`, where async code counts as where its future is made.
    Times,
    /// The function alone.
    Here,
}

/// What goes up from a place for one question.
struct Climb<'p, 'f, Q> {
    along: Q,
    program: &'p Program<'f>,
    runners: Rc<Runners<'p, 'f>>,
    reach: Reach,
    /// Why it is a no where nothing leads to a body.
    top: fn(&Program<'_>, usize) -> String,
}

/// The order of some steps, and why there may be other places that do one.
type Orders<'p, 'f> = (Vec<Rc<Order<'p, 'f>>>, Option<String>);

/// The ways up to a place, for one question.
type Upwards<'p, 'f, Q> = Above<'p, 'f, Climb<'p, 'f, Q>>;

impl<'p, 'f, Q: Along<'p, 'f>> Along<'p, 'f> for Climb<'p, 'f, Q> {
    fn here(&self, spot: Spot) -> (Ways<'p, 'f>, GoesOn) {
        self.along.here(spot)
    }

    fn again(&self, spot: Spot) -> Option<Rc<str>> {
        self.along.again(spot)
    }
}

impl<'p, 'f, Q: Along<'p, 'f>> Asks<'p, 'f> for Climb<'p, 'f, Q> {
    fn up(&self, body: usize) -> Rc<Up> {
        match self.reach {
            Reach::All => self.runners.running(body),
            Reach::Standing => self.runners.standing(body),
            Reach::Times => self.runners.repeating(body),
            Reach::Here => self.runners.within(body),
        }
    }

    fn top(&self, body: usize) -> String {
        (self.top)(self.program, body)
    }
}

/// Whether a place stands in a loop, or runs in one.
struct Loops<'p, 'f>(&'p Program<'f>);

impl<'p, 'f> Along<'p, 'f> for Loops<'p, 'f> {
    fn here(&self, spot: Spot) -> (Ways<'p, 'f>, GoesOn) {
        let program = self.0;
        let code = &program.bodies[spot.body];
        let many = code.facts.kind == BodyKind::Closure && program.ran(spot.body).many;
        match many || code.repeats(spot.block) {
            true => {
                let why = move || format!("it repeats at {}", program.told(spot));
                (Ways::yes(why), GoesOn::default())
            }
            false => (Ways::default(), GoesOn::FREE),
        }
    }

    fn again(&self, _: Spot) -> Option<Rc<str>> {
        None
    }
}

/// A check on its way through the code.
struct Run<'p, 'f> {
    program: &'p Program<'f>,
    meant: Vec<Meant>,
    gone: Vec<Gone>,
    bound: Rc<Left>,
    /// The functions that it is about and that code which was not read runs too.
    elsewhere: Vec<String>,
    runners: Rc<Runners<'p, 'f>>,
}

/// What a check says of one place.
enum Says {
    Is(Truth),
    /// Its lines `where` leave it out.
    NotMeant,
    /// It is not known whether they do.
    Unclear(String),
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
        // Those of the check before.
        program.take_climbed();
        let mut run = Run {
            program,
            meant: Vec::new(),
            gone: Vec::new(),
            bound: Rc::new(Left::of(bound)),
            elsewhere: Vec::new(),
            runners: Rc::new(Runners::new(program)),
        };
        let places = run.places(&self.find)?;
        run.is_given(&self.only, &self.find)?;
        run.is_given(&self.must, &self.find)?;
        let only = run.lines(&self.only)?;
        let must = run.lines(&self.must)?;
        let (mut found, mut left, mut derived) = (Vec::new(), 0, 0);
        let mut to_the_end = false;
        let mut looked = BTreeSet::new();
        let mut unclear: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for place in &places {
            let code = &program.bodies[place.spot.body].facts;
            // Nobody wrote it.
            if code.written_by.is_some_and(|by| by.starts_with("derive(")) {
                derived += 1;
                continue;
            }
            let line = program
                .line(place.spot)
                .filter(|_| !matches!(place.kind, Kind::Whole));
            let line = line.unwrap_or(code.line);
            match run.says(place, &only, &must) {
                Says::NotMeant => left += 1,
                Says::Unclear(why) => {
                    let of = unclear.entry(why).or_default();
                    of.push(format!("{}:{line} {}", code.file, short(code.item)));
                }
                Says::Is(truth) => {
                    let holds = matches!(truth, Truth::Holds | Truth::HoldsUnless(_));
                    to_the_end |= holds
                        && !to_the_end
                        && run.waits_behind(place, &must, &mut looked);
                    found.push(Found {
                        file: code.file.to_owned(),
                        line,
                        function: short(code.item),
                        truth,
                    });
                }
            }
        }
        found.sort();
        let mut unclear: Vec<_> = unclear.into_iter().collect();
        unclear.sort_by_key(|(_, of)| usize::MAX - of.len());
        Ok(Answer {
            check: self.name.clone(),
            crates: program.crates().into_iter().map(str::to_owned).collect(),
            by_order: run.by_order(&self.must),
            to_the_end,
            not_read: run.not_read(found.iter().any(|one| one.truth == Truth::Holds)),
            meant: run.meant,
            gone: run.gone,
            places: found,
            left,
            unclear,
            derived,
            elsewhere: run.elsewhere,
            finished: !run.bound.is_late(),
        })
    }
}

impl<'p, 'f> Run<'p, 'f> {
    /// What the check's lines say of a place together.
    fn says(
        &self,
        place: &Place<'f>,
        only: &[Vec<Asking<'_, 'p, 'f>>],
        must: &[Vec<Asking<'_, 'p, 'f>>],
    ) -> Says {
        let mut meant = Vec::new();
        for line in only {
            let fit = self.line(place, line);
            if fit.fails() {
                return Says::NotMeant;
            }
            meant.push(fit);
        }
        let must: Vec<_> = must.iter().map(|line| self.line(place, line)).collect();
        if must.iter().all(Fit::fits) {
            return Says::Is(Truth::Holds);
        }
        let mut partly = meant.iter().filter(|fit| !fit.fits());
        let mixed = partly.next();
        // Where two lines fit some ways each, it may be that none fits both.
        let on_some = meant.iter().all(|fit| fit.yes) && partly.next().is_none();
        let bad = must.iter().find(|fit| fit.no.is_some());
        let open = must.iter().find_map(|fit| fit.open.as_ref());
        let unless = || must.iter().filter_map(|fit| fit.unless.as_ref());
        let no = bad.and_then(|fit| fit.no.clone()).unwrap_or_default();
        if let Some(bad) = bad
            && place.kind.unsure().is_none()
            && (mixed.is_none() || (bad.fails() && on_some))
        {
            return Says::Is(Truth::DoesNotHold(no));
        }
        if let Some(mixed) = mixed {
            let hangs = mixed.unless.as_ref().map(|unless| &unless.why);
            let why = mixed.open.as_ref().or(hangs).cloned();
            if !mixed.yes {
                return Says::Unclear(why.unwrap_or_default());
            }
            let apart = mixed.no.clone().or(why).unwrap_or_default();
            let wrong = bad
                .map(|_| no)
                .or_else(|| open.cloned())
                .or_else(|| Some(unless().next()?.why.clone()))
                .unwrap_or_default();
            return Says::Is(Truth::NotKnown(format!(
                "some ways here are not meant ({apart}), and some are not right ({wrong})"
            )));
        }
        let unsure = bad.and(place.kind.unsure()).map(str::to_owned);
        // One way without it settles a no, whatever the others do. A yes needs all of them.
        let missing = unless().find(|unless| !unless.fits);
        let fitting = unless().next().filter(|_| open.is_none());
        Says::Is(match (unsure, missing, fitting) {
            (Some(why), ..) => Truth::NotKnown(why),
            (None, Some(missing), _) => Truth::DoesNotHoldUnless(missing.why.clone()),
            (None, None, Some(fitting)) if bad.is_none() => {
                Truth::HoldsUnless(fitting.why.clone())
            }
            _ => Truth::NotKnown(open.cloned().unwrap_or(no)),
        })
    }

    /// The functions whose answers a line `must after` leaves aside.
    fn by_order(&self, must: &[Line]) -> Vec<String> {
        let program = self.program;
        let asked = must.iter().flat_map(|line| &line.any);
        let mut all = Vec::new();
        for one in asked {
            let Ask::After {
                steps, gave: None, ..
            } = &one.ask
            else {
                continue;
            };
            if one.how == Asked::No {
                continue;
            }
            let tells = |spot: &Spot| {
                program.call(*spot).is_some_and(|call| {
                    program.bodies[spot.body].locals()[call.result.local].tells
                })
            };
            for step in steps.iter().filter(|step| step.does == Does::Call) {
                let said = &step.said().said;
                if all.contains(said) {
                    continue;
                }
                let paths = step
                    .name
                    .among(program.functions().iter().copied())
                    .unwrap_or_default();
                if paths
                    .into_iter()
                    .any(|path| program.callers(path).iter().any(tells))
                {
                    all.push(said.clone());
                }
            }
        }
        all
    }

    /// What was not read, and where a name of the check stands in it. Where the check `holds` somewhere, also where unread code
    /// uses a function that a way to a place goes up through: it may be a way that lacks what the others have.
    fn not_read(&self, holds: bool) -> NotRead {
        let mut kinds: BTreeMap<_, BTreeSet<&str>> = BTreeMap::new();
        let mut named = Vec::new();
        let mut shared: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let words = self.meant.iter().flat_map(|meant| {
            // A group's own name stands nowhere in the code.
            meant.paths.iter().map(|path| last(path))
        });
        let words: BTreeSet<&str> = words.collect();
        let climbed = self.program.take_climbed();
        let climbed = climbed.into_iter().filter(|_| holds).map(last);
        let climbed: BTreeSet<&str> =
            climbed.filter(|word| !words.contains(word)).collect();
        let mut on_the_way: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let of_several = |word: &str| self.program.shared().contains(word);
        for one in self.program.unread() {
            kinds.entry(one.why.clone()).or_default().insert(&one.file);
            if !one.serves() {
                continue;
            }
            if one.is_missed() {
                named.push(format!("{one}, {}", one.why));
                continue;
            }
            for word in words.iter().copied().filter(|word| one.holds(word)) {
                match of_several(word) {
                    false => named
                        .push(format!("`{word}` stands in {one}, which was not read")),
                    true => {
                        let files = shared.entry(word.to_owned()).or_default();
                        files.insert(one.file.clone());
                    }
                }
            }
            // One that is only written there again is no caller.
            for word in climbed
                .iter()
                .copied()
                .filter(|word| one.words.contains(*word))
            {
                match of_several(word) {
                    false => named.push(format!(
                        "`{word}`, through which a way to a place goes, stands in {one}, which was not read"
                    )),
                    true => {
                        let files = on_the_way.entry(word.to_owned()).or_default();
                        files.insert(one.file.clone());
                    }
                }
            }
        }
        let kinds = kinds.into_iter().map(|(why, files)| (why, files.len()));
        NotRead {
            kinds: kinds.collect(),
            named,
            shared,
            on_the_way,
            tests: self.program.tests(),
        }
    }

    /// The paths among `of` that `name` names.
    fn named(
        &mut self,
        name: &Name,
        of: impl IntoIterator<Item = &'f str>,
        what: &str,
    ) -> Result<BTreeSet<&'f str>, Refused> {
        let named = self.found(name, of, what)?;
        self.means(name, &named);
        Ok(named)
    }

    /// Tells what `said`, a name or a group, stands for.
    fn means(&mut self, said: &Name, paths: &BTreeSet<&'f str>) {
        let paths = paths.iter().map(|path| unmarked(path));
        match self.meant.iter_mut().find(|one| one.said == said.said) {
            Some(Meant { paths: known, .. }) => {
                let new: Vec<_> = paths.filter(|path| !known.contains(path)).collect();
                known.extend(new);
            }
            None => self.meant.push(Meant {
                said: said.said.clone(),
                paths: paths.collect(),
            }),
        }
    }

    /// What the code has of `steps`, each looked for by `find`. A name of a group that it has not is told and left out, as
    /// long as it has another of that group; any other is refused.
    fn had(
        &mut self,
        steps: &[Step],
        find: impl Fn(&Self, &Step) -> Result<BTreeSet<&'f str>, Refused>,
    ) -> Result<Had<'f>, Refused> {
        let mut had = Had {
            of: BTreeMap::new(),
            doubt: None,
        };
        let mut lacking: BTreeMap<&str, (&Name, String)> = BTreeMap::new();
        let mut met = BTreeSet::new();
        for step in steps {
            let said = step.said();
            match (find(self, step), &step.group) {
                (Ok(paths), _) => {
                    self.means(said, &paths);
                    met.insert(said.said.as_str());
                    had.of.entry(step.does).or_default().extend(paths);
                }
                (Err(refused), None) => return Err(refused),
                (Err(Refused { why, .. }), Some(group)) => {
                    let gone = Gone {
                        group: group.said.clone(),
                        line: step.name.line,
                        why: why.clone(),
                    };
                    lacking.entry(&group.said).or_insert((group, why));
                    had.doubt.get_or_insert_with(|| {
                        format!(
                            "the group `{}` names `{}`, which the code has not",
                            group.said, step.name.said
                        )
                    });
                    if !self.gone.contains(&gone) {
                        self.gone.push(gone);
                    }
                }
            }
        }
        let empty = lacking.into_iter().find(|(group, _)| !met.contains(group));
        match empty {
            Some((name, (group, why))) => Err(group.refused(format!(
                "the code has nothing that the group `{name}` names: {why}"
            ))),
            None => Ok(had),
        }
    }

    fn found(
        &self,
        name: &Name,
        of: impl IntoIterator<Item = &'f str>,
        what: &str,
    ) -> Result<BTreeSet<&'f str>, Refused> {
        name.among(of).map_err(|near| {
            let said = &name.said;
            let why = format!("no {what} is called `{said}`");
            let word = last(said);
            let mut unread = self.program.unread().iter();
            if let Some(there) = unread.find(|one| one.holds(word)) {
                return name.refused(format!(
                    "{why}: `{word}` stands in {there}, which was not read"
                ));
            }
            let near: Vec<_> = near.into_iter().map(unmarked).collect();
            let near = match near.is_empty() {
                true => String::new(),
                false => format!("; near are {}", near.join(", ")),
            };
            let unread = self.program.unread().iter();
            let unread = unread.filter(|one| matches!(one.why, Why::NoFacts(_)));
            let unread: Vec<&str> = unread.map(|one| one.file.as_str()).collect();
            let unread = match unread.as_slice() {
                [] => String::new(),
                [first] => format!("; the crate of {first} has no facts"),
                [first, more @ ..] => format!(
                    "; the crate of {first} and {} more have no facts",
                    more.len()
                ),
            };
            name.refused(format!("{why}{near}{unread}"))
        })
    }

    /// The places that do one of `steps`, for each thing that is done; and why there may be others.
    fn deeds(
        &mut self,
        steps: &[Step],
    ) -> Result<(Vec<Deed<'f>>, Option<String>), Refused> {
        let program = self.program;
        let Had { of, doubt } = self.had(steps, |run, step| {
            let name = &step.name;
            match step.does {
                Does::Call => {
                    run.found(name, program.functions().iter().copied(), "function")
                }
                Does::Make => run.found(name, program.made(), "type that is made"),
                Does::Set => run.found(name, program.fields_set(), "field that is set"),
                Does::Read => run.found(name, program.fields(), "field that is read"),
            }
        })?;
        let deeds = of.into_iter();
        let deeds = deeds.map(|(does, of)| Deed::new(program, does, of));
        Ok((deeds.collect(), doubt))
    }

    fn places(&mut self, find: &Find) -> Result<Vec<Place<'f>>, Refused> {
        let program = self.program;
        Ok(match find {
            Find::Steps(steps) => {
                let (deeds, _) = self.deeds(steps)?;
                let called = deeds.iter().filter(|deed| deed.does == Does::Call);
                let called = called.flat_map(|deed| &deed.of);
                let elsewhere = called.filter(|path| program.runs_elsewhere(path));
                self.elsewhere = elsewhere.map(|path| unmarked(path)).collect();
                self.steps(&deeds)
            }
            Find::WaysOut(name) => {
                let own =
                    self.named(name, program.own().iter().copied(), "function of ours")?;
                let bodies = own.into_iter().flat_map(|path| program.bodies_of(path));
                bodies
                    .flat_map(|body| {
                        let future = program.future_of(*body);
                        let body = future.unwrap_or(*body);
                        let later = future.is_none() && program.is_async(body);
                        program.ways_out(body).into_iter().map(move |spot| Place {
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
            Find::Functions(name) => {
                let own =
                    self.named(name, program.own().iter().copied(), "function of ours")?;
                let bodies = own.into_iter().flat_map(|path| program.bodies_of(path));
                let start = |body: &usize| Spot {
                    body: *body,
                    block: 0,
                    at: 0,
                };
                bodies
                    .map(|body| Place {
                        // The code of an async function is that of its future.
                        spot: start(&program.future_of(*body).unwrap_or(*body)),
                        kind: Kind::Whole,
                    })
                    .collect()
            }
        })
    }

    /// The places that do one of some steps, each once.
    fn steps(&self, deeds: &[Deed<'f>]) -> Vec<Place<'f>> {
        let program = self.program;
        let mut places = BTreeMap::new();
        let mut put = |spot: Spot, kind: Kind<'f>| {
            places.entry(spot).or_insert(kind);
        };
        let all = || {
            let all = deeds.iter();
            all.flat_map(|deed| deed.of.iter().map(move |path| (deed, path)))
        };
        for (deed, path) in all() {
            for spot in deed.does.places(program, path) {
                let kind = match deed.does {
                    Does::Call => Kind::Call(path),
                    Does::Make => Kind::Made(path),
                    Does::Set => Kind::Set(path),
                    Does::Read => Kind::Read,
                };
                put(spot, kind);
            }
        }
        for (deed, path) in all() {
            if deed.does == Does::Set {
                for spot in program.lenders(path) {
                    put(spot, Kind::Lent);
                }
            }
            if !deed.runs(path) {
                continue;
            }
            for spot in program.handed(path) {
                put(spot, Kind::Handed);
            }
            // The facts name a type's function that is handed on by its trait alone.
            let bodies = program.bodies_of(path).iter();
            let traits = bodies.filter_map(|body| program.bodies[*body].facts.implements);
            for of in traits {
                let maybe = program.dynamic(of).into_iter();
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

    fn lines<'c>(
        &mut self,
        lines: &'c [Line],
    ) -> Result<Vec<Vec<Asking<'c, 'p, 'f>>>, Refused> {
        lines.iter().map(|line| self.asks(&line.any)).collect()
    }

    /// The conditions of one line. Those that a way can meet the one or the other of are asked together.
    fn asks<'c>(
        &mut self,
        any: &'c [Condition],
    ) -> Result<Vec<Asking<'c, 'p, 'f>>, Refused> {
        let every = any.iter().all(|one| one.how == Asked::Every);
        let before = |one: &Condition| {
            matches!(one.ask, Ask::After { here: false, .. } | Ask::In(_))
        };
        let onward = |one: &Condition| matches!(one.ask, Ask::Then { here: false, .. });
        if any.len() > 1 && every && any.iter().all(before) {
            let (mut steps, mut within) = (Vec::new(), BTreeSet::new());
            let mut doubts = Vec::new();
            for one in any {
                match &one.ask {
                    Ask::After {
                        steps: of, gave, ..
                    } => {
                        let (before, doubt) = self.before(of, gave.as_ref())?;
                        steps.extend(before);
                        doubts.extend(doubt);
                    }
                    Ask::In(of) => {
                        let (own, doubt) = self.own(of)?;
                        within.extend(own);
                        doubts.extend(doubt);
                    }
                    _ => {}
                }
            }
            let doubt = doubts.into_iter().next();
            return Ok(vec![self.behind(
                Asked::Every,
                (steps, within, doubt),
                Reach::All,
            )]);
        }
        if any.len() > 1 && every && any.iter().all(onward) {
            let all = any.iter().filter_map(|one| match &one.ask {
                Ask::Then { steps, .. } => Some(steps),
                _ => None,
            });
            let all: Vec<Step> = all.flatten().cloned().collect();
            let steps = self.orders(&all)?;
            return Ok(vec![self.onward(Asked::Every, steps, Reach::All)]);
        }
        let mut all: Vec<Asking<'c, 'p, 'f>> = Vec::new();
        for one in any {
            let asking = self.asking(one)?;
            // A value may come from one source on one way and from another on the next.
            if let Question::Given(which, origin) = asking.question {
                let same = all.iter_mut().find_map(|one| match &mut one.question {
                    Question::Given(of, into)
                        if of.said == which.said
                            && one.how == Asked::Every
                            && asking.how == Asked::Every =>
                    {
                        Some((into, &mut one.doubt))
                    }
                    _ => None,
                });
                match same {
                    Some((into, doubt)) => {
                        into.get_mut().join(origin.into_inner());
                        *doubt = doubt.take().or(asking.doubt);
                    }
                    None => all.push(Asking {
                        how: asking.how,
                        question: Question::Given(which, origin),
                        doubt: asking.doubt,
                    }),
                }
            } else {
                all.push(asking);
            }
        }
        Ok(all)
    }

    /// The order of `steps`, for each thing that is done; and why there may be other places that do one.
    fn orders(&mut self, steps: &[Step]) -> Result<Orders<'p, 'f>, Refused> {
        let (deeds, doubt) = self.deeds(steps)?;
        let orders = deeds.into_iter().map(|deed| {
            let order = Rc::new(Order::new(self.program, deed, Rc::clone(&self.bound)));
            self.runners.ask(&order);
            order
        });
        Ok((orders.collect(), doubt))
    }

    fn before(
        &mut self,
        steps: &[Step],
        gave: Option<&Case>,
    ) -> Result<(Vec<Before<'p, 'f>>, Option<String>), Refused> {
        let (orders, doubt) = self.orders(steps)?;
        if let Some(name) = gave.and_then(|case| case.unknown(self.program))
            && let Some(step) = steps.first()
        {
            return Err(step
                .said()
                .refused(format!("no answer has a case `{name}`")));
        }
        let before = orders.into_iter().map(|order| Before {
            order,
            gave: gave.cloned(),
        });
        Ok((before.collect(), doubt))
    }

    /// The functions of ours that `steps` name.
    fn own(
        &mut self,
        steps: &[Step],
    ) -> Result<(BTreeSet<&'f str>, Option<String>), Refused> {
        let own = self.program.own();
        let Had { of, doubt } = self.had(steps, |run, step| {
            run.found(&step.name, own.iter().copied(), "function of ours")
        })?;
        Ok((of.into_values().flatten().collect(), doubt))
    }

    fn upwards<Q: Along<'p, 'f>>(
        &self,
        along: Q,
        reach: Reach,
        top: fn(&Program<'_>, usize) -> String,
    ) -> Upwards<'p, 'f, Q> {
        let climb = Climb {
            along,
            program: self.program,
            runners: Rc::clone(&self.runners),
            reach,
            top,
        };
        Above::new(self.program, Rc::clone(&self.bound), climb)
    }

    fn behind<'c>(
        &self,
        how: Asked,
        (steps, within, doubt): (Vec<Before<'p, 'f>>, BTreeSet<&'f str>, Option<String>),
        reach: Reach,
    ) -> Asking<'c, 'p, 'f> {
        let above = self.upwards(
            Behind::new(self.program, steps, within),
            reach,
            match reach {
                Reach::Here => |program, body| {
                    format!("a way through {} goes without it", program.called(body))
                },
                Reach::All | Reach::Standing | Reach::Times => |program, body| {
                    format!("a way from {} comes without it", program.called(body))
                },
            },
        );
        Asking {
            how,
            question: Question::Behind(above),
            doubt,
        }
    }

    fn onward<'c>(
        &self,
        how: Asked,
        (steps, doubt): Orders<'p, 'f>,
        reach: Reach,
    ) -> Asking<'c, 'p, 'f> {
        let above = self.upwards(
            Onward::new(self.program, steps),
            reach,
            match reach {
                Reach::Here => |program, body| {
                    format!("a way through {} ends without it", program.called(body))
                },
                Reach::All | Reach::Standing | Reach::Times => |program, body| {
                    format!(
                        "nothing that runs {} does it behind that",
                        program.called(body)
                    )
                },
            },
        );
        Asking {
            how,
            question: Question::Onward(above),
            doubt,
        }
    }

    fn asking<'c>(&mut self, one: &'c Condition) -> Result<Asking<'c, 'p, 'f>, Refused> {
        let program = self.program;
        let how = one.how;
        let reach = |here: bool| if here { Reach::Here } else { Reach::All };
        let mut doubt = None;
        let question = match &one.ask {
            Ask::After { steps, gave, here } => {
                let (steps, doubt) = self.before(steps, gave.as_ref())?;
                let of = (steps, BTreeSet::new(), doubt);
                return Ok(self.behind(how, of, reach(*here)));
            }
            Ask::Then { steps, here } => {
                let steps = self.orders(steps)?;
                return Ok(self.onward(how, steps, reach(*here)));
            }
            Ask::In(of) => {
                let (within, doubt) = self.own(of)?;
                let of = (Vec::new(), within, doubt);
                return Ok(self.behind(how, of, Reach::Standing));
            }
            Ask::Below(folder) => {
                let mut bodies = program.bodies.iter();
                if !bodies
                    .any(|code| Path::new(code.facts.file).starts_with(&folder.said))
                {
                    let why =
                        format!("no file that was read lies below `{}`", folder.said);
                    return Err(folder.refused(why));
                }
                Question::Below(&folder.said)
            }
            Ask::InLoop => Question::InLoop(self.upwards(
                Loops(program),
                Reach::Times,
                |program, body| {
                    format!("nothing that leads to {} is a loop", program.called(body))
                },
            )),
            Ask::Given(which, from) => {
                let source = match from {
                    From::Steps(steps) => {
                        let (deeds, gone) = self.deeds(steps)?;
                        doubt = gone;
                        let mut source = Source::default();
                        for deed in deeds {
                            source.join(Source::from(&deed));
                        }
                        source
                    }
                    From::Constant(name) => Source::of_constants(self.named(
                        name,
                        program.constants(),
                        "constant",
                    )?),
                    From::Fixed => Source::fixed(),
                };
                let origin = Origin::new(program, source, Rc::clone(&self.bound));
                Question::Given(which, Box::new(RefCell::new(origin)))
            }
            Ask::Error => Question::Error,
            Ask::Result(fate) => Question::Result(*fate),
            Ask::NamesCases(name) => Question::NamesCases(match name {
                Some(name) => Some(self.named(name, program.enums(), "enum of ours")?),
                None => None,
            }),
            Ask::ReadsFields(name) => {
                let of = self.named(name, program.structs(), "struct of ours")?;
                Question::ReadsFields(of)
            }
        };
        Ok(Asking {
            how,
            question,
            doubt,
        })
    }

    /// Refuses the name of an argument or a field that none of these places has.
    fn is_given(&self, lines: &[Line], find: &Find) -> Result<(), Refused> {
        let program = self.program;
        let asked = lines.iter().flat_map(|line| &line.any);
        let mut asked = asked.filter_map(|one| match &one.ask {
            Ask::Given(which, _) => Some(which),
            _ => None,
        });
        let Find::Steps(steps) = find else {
            return Ok(());
        };
        let names = steps.iter().flat_map(|step| step.given(program));
        let names: BTreeSet<&str> = names.collect();
        let calls = steps.iter().filter(|step| step.does == Does::Call).count();
        let what = match calls {
            0 => "field",
            all if all == steps.len() => "argument",
            _ => "argument or field",
        };
        let unknown = asked.find(|which| {
            let numbered = which.said.parse::<usize>().is_ok_and(|at| at > 0);
            !numbered && !names.contains(which.said.as_str())
        });
        let Some(which) = unknown else {
            return Ok(());
        };
        let known: Vec<_> = names.into_iter().collect();
        let known = if known.is_empty() {
            "give its number from 1".to_owned()
        } else {
            format!("there are {}", known.join(", "))
        };
        Err(which.refused(format!("no {what} is called `{}`: {known}", which.said)))
    }

    /// How the ways to a place fit a line.
    fn line(&self, place: &Place<'f>, any: &[Asking<'_, 'p, 'f>]) -> Fit {
        let mut all: Vec<_> = any.iter().map(|one| self.fit(place, one)).collect();
        match all.len() {
            1 => all.pop().unwrap_or_default(),
            _ => Fit::either(all),
        }
    }

    fn fit(&self, place: &Place<'f>, asking: &Asking<'_, 'p, 'f>) -> Fit {
        let ways = self.ways(place, &asking.question);
        let ways = match &asking.doubt {
            Some(why) => ways.doubted(|| why.clone()),
            None => ways,
        };
        ways.read(asking.how)
    }

    fn ways(&self, place: &Place<'f>, question: &Question<'_, 'p, 'f>) -> Ways<'p, 'f> {
        let program = self.program;
        let body = place.spot.body;
        let ways = self.asked(place, question);
        match question {
            // Its function leads to itself alone, or never ends behind it.
            Question::Behind(_) | Question::Onward(_) | Question::InLoop(_)
                if !ways.says() =>
            {
                Ways::no(move || {
                    format!("no way through {} does it", program.called(body))
                })
            }
            _ => ways,
        }
    }

    fn asked(&self, place: &Place<'f>, question: &Question<'_, 'p, 'f>) -> Ways<'p, 'f> {
        let program = self.program;
        let spot = place.spot;
        let code = &program.bodies[spot.body];
        let handed = matches!(place.kind, Kind::Handed);
        let elsewhere = || "it is handed on here, and called elsewhere".to_owned();
        if let (Kind::Later, Some(why)) = (&place.kind, place.kind.unsure()) {
            return Ways::open(|| why.to_owned());
        }
        let lent = matches!(place.kind, Kind::Lent);
        let run = self.run_of(place);
        let kept = run.is_none();
        let run = run.unwrap_or(spot);
        let unseen = || {
            "it makes a future here, and which code waits for that is not followed"
                .to_owned()
        };
        match question {
            // What its function runs in is asked of the place itself.
            Question::Behind(above) if lent && above.asks.along.has_steps() => {
                self.changed(spot, above)
            }
            Question::Onward(above) if lent => self.changed(spot, above),
            Question::InLoop(above) if lent => self.changed(spot, above),
            Question::Behind(above) => {
                let ways = above.ways(run);
                let ways = match above.asks.along.passed(run) {
                    Some(why) => ways.because(why),
                    None => ways,
                };
                // Whoever it is handed to runs it later.
                match (handed, kept && above.asks.along.has_steps()) {
                    (true, _) => ways.doubted(elsewhere),
                    (false, true) => ways.doubted(unseen),
                    (false, false) => ways,
                }
            }
            Question::Onward(_) if handed => Ways::open(elsewhere),
            Question::Onward(_) if kept => Ways::open(unseen),
            Question::Onward(above) => match place.kind {
                Kind::Whole => {
                    above.ways_from(spot.body, |climb| climb.along.through(spot.body))
                }
                _ => above.ways(run),
            },
            Question::Below(folder) => {
                let file = code.facts.file;
                Ways::told(Path::new(file).starts_with(folder), move || {
                    format!("it stands in {file}")
                })
            }
            Question::InLoop(_) if matches!(place.kind, Kind::Out | Kind::Later) => {
                Ways::told(code.leaves_loop(spot.block), || {
                    "the way out comes from no loop".to_owned()
                })
            }
            Question::InLoop(above) => above.ways(spot),
            Question::Given(which, origin) => match self.given(place, which) {
                Ok(thing) => origin.borrow_mut().of(spot, thing),
                Err(why) => Ways::open(move || why.clone()),
            },
            Question::Error => program.fails(spot),
            Question::Result(_) if handed => Ways::open(elsewhere),
            Question::Result(fate) => program.fate(spot, *fate, &self.bound),
            Question::NamesCases(None) => match &place.kind {
                Kind::Match(branches) => branches.names_all(),
                _ => Ways::open(|| "the code does not branch there".to_owned()),
            },
            Question::NamesCases(Some(of)) => program.names_cases(code.facts.item, of),
            Question::ReadsFields(of) => program.reads_fields(code.facts.item, of),
        }
    }

    /// Where that runs which a place stands for: a call of an async function of ours where the future is waited for, and none
    /// where that is not followed.
    fn run_of(&self, place: &Place<'f>) -> Option<Spot> {
        match self.runs_late(place) {
            true => self.program.wait_for(place.spot),
            false => Some(place.spot),
        }
    }

    /// Whether a way on which a line `must then` holds at a place comes to an `.await` before the step is done.
    /// `looked` holds the spots that were looked at for each such line, which has its number among them: no way from there
    /// comes to one.
    fn waits_behind(
        &self,
        place: &Place<'f>,
        must: &[Vec<Asking<'_, 'p, 'f>>],
        looked: &mut BTreeSet<(usize, Spot)>,
    ) -> bool {
        let onward = must.iter().flatten().filter_map(|one| match &one.question {
            Question::Onward(above) if one.how == Asked::Every => Some(&above.asks),
            _ => None,
        });
        let start = self.run_of(place).unwrap_or(place.spot);
        onward.enumerate().any(|(line, asks)| {
            let mut todo = Vec::from_iter(looked.insert((line, start)).then_some(start));
            while let Some(spot) = todo.pop() {
                if asks.along.waits_behind(spot) {
                    return true;
                }
                let (_, goes_on) = asks.here(spot);
                if !goes_on.is_over() {
                    let up = asks.up(spot.body);
                    let new = up
                        .places
                        .iter()
                        .filter(|spot| looked.insert((line, **spot)));
                    todo.extend(new);
                }
            }
            false
        })
    }

    /// Whether the place is a call of an async function of ours, which only makes a future.
    fn runs_late(&self, place: &Place<'f>) -> bool {
        let program = self.program;
        let call = match place.kind {
            Kind::Call(_) => program.call(place.spot),
            _ => None,
        };
        call.filter(|call| !call.dynamic)
            .and_then(|call| program.body(place.spot.body, call.real))
            .is_some_and(|body| program.is_async(body))
    }

    /// What the ways say to each place where the field that is lent at `spot` may be changed.
    fn changed<Q: Along<'p, 'f>>(
        &self,
        spot: Spot,
        above: &Upwards<'p, 'f, Q>,
    ) -> Ways<'p, 'f> {
        let changes = self.program.changes(spot);
        let mut all = Ways::default();
        for at in changes.at {
            let ways = above.ways(at);
            // What has the borrow there may do a step as well, before it changes the field or behind that.
            all.add(match above.asks.again(at) {
                Some(why) => ways.unsure_all(move || why.to_string()),
                None => ways,
            });
        }
        match changes.away {
            Some(why) => all.unsure_all(move || why.to_owned()),
            None => all,
        }
    }

    /// What a place gives as `which`.
    fn given(&self, place: &Place<'f>, which: &Name) -> Result<Thing<'p, 'f>, String> {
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
            Kind::Set(field) if which.said == "1" || which.said == last(field) => {
                return Ok(Thing::Written);
            }
            Kind::Lent => {
                return Err("it is lent here: whoever has it gives this".to_owned());
            }
            Kind::Handed => {
                return Err("it is handed on here: who runs it gives this".to_owned());
            }
            Kind::Set(_)
            | Kind::Read
            | Kind::Out
            | Kind::Later
            | Kind::Match(_)
            | Kind::Whole => (&[], None),
        };
        let number = || which.said.parse::<usize>().ok()?.checked_sub(1);
        named
            .or_else(number)
            .and_then(|at| values.get(at))
            .map(Thing::Value)
            .ok_or_else(|| format!("it is given no `{}`", which.said))
    }
}

impl Branches<'_> {
    fn names_all<'w, 'f>(&self) -> Ways<'w, 'f> {
        let left: Vec<_> = self.all.difference(&self.named).copied().collect();
        let left = left.join(", ");
        let all = !self.rest || left.is_empty();
        Ways::told(all, move || format!("not named: {left}"))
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
}

impl<'f> Program<'f> {
    /// The function that a body stands in, as a person says it.
    fn called(&self, body: usize) -> String {
        short(self.bodies[body].facts.item)
    }

    /// Where the answer of a body is set.
    fn ways_out(&self, body: usize) -> Vec<Spot> {
        let code = &self.bodies[body];
        let live = code.reached(&[0], &BTreeSet::new());
        let writes = code
            .writes()
            .filter(|(block, at, write)| {
                let own = code.blocks()[*block].writes.len() - code.wraps(*block);
                write.to.local == 0 && *at < own
            })
            .map(|(block, at, _)| Spot { body, block, at });
        let calls = code.calls().filter(|(_, call)| call.result.local == 0);
        let calls = calls.map(|(block, _)| code.end_of(body, block));
        writes
            .chain(calls)
            .filter(|spot| live[spot.block])
            .collect()
    }

    /// Whether what is set at `spot` is a failure.
    fn fails<'w>(&'w self, spot: Spot) -> Ways<'w, 'f> {
        let code = &self.bodies[spot.body];
        if !code.locals()[0].tells {
            return Ways::no(|| "its answer tells of no failure".to_owned());
        }
        let mut all = Ways::default();
        let mut seen = BTreeSet::new();
        let mut todo = vec![spot];
        while let Some(spot) = todo.pop() {
            if !seen.insert(spot) {
                continue;
            }
            let at = self.told(spot);
            let given = match (self.write(spot), self.call(spot)) {
                (Some(write), _) => write.to.local,
                (None, Some(call)) => call.result.local,
                (None, None) => continue,
            };
            if code.may_be_changed(given) {
                all.add(Ways::open(move || {
                    format!("it may be changed through a borrow behind {at}")
                }));
                continue;
            }
            if let Some(call) = self.call(spot).filter(|_| self.write(spot).is_none()) {
                if fits("FromResidual::from_residual", call.to) {
                    let why = move || format!("a `?` hands on a failure, {at}");
                    all.add(Ways::yes(why));
                    continue;
                }
                let name = short(call.real);
                let why = move || format!("it hands on what {name} answers, {at}");
                all.add(Ways::open(why));
                continue;
            }
            let Some(write) = self.write(spot) else {
                continue;
            };
            match (&write.makes, write.of.as_slice()) {
                (Makes::Made(path), _) => {
                    let failed = ["Result::Err", "Option::None"];
                    let failed = failed.iter().any(|name| fits(name, path));
                    all.add(Ways::told(failed, move || {
                        format!("{} is answered, {at}", short(path))
                    }));
                }
                (Makes::Same, [Value::Place(place)])
                    if place.steps.is_empty() && place.local > code.facts.args =>
                {
                    let given = code.given_at(place.local).iter();
                    todo.extend(given.map(|(block, at)| Spot {
                        block: *block,
                        at: *at,
                        ..spot
                    }));
                }
                (Makes::Computed, _) => {
                    all.add(Ways::no(move || format!("it is worked out, {at}")));
                }
                _ => {
                    all.add(Ways::open(move || {
                        format!("what is answered is not told, {at}")
                    }));
                }
            }
        }
        all
    }

    /// The bodies that a function is written in, and the constants of ours that it names.
    fn written_in(&self, item: &str) -> BTreeSet<usize> {
        let homes = self
            .bodies_of(item)
            .iter()
            .map(|body| self.bodies[*body].home());
        let homes: BTreeSet<usize> = homes.collect();
        let all = self.bodies_in(item).iter().copied();
        let all = all.filter(|body| homes.contains(&self.bodies[*body].home()));
        let mut all: BTreeSet<usize> = all.collect();
        let mut todo: Vec<usize> = all.iter().copied().collect();
        while let Some(body) = todo.pop() {
            for (_, value) in self.bodies[body].values() {
                if let Value::Named(path) = value
                    && let Some(named) = self.body(body, path)
                    && all.insert(named)
                {
                    todo.push(named);
                }
            }
        }
        all
    }

    /// Whether a function names each case of these enums, by making it or by branching by it.
    fn names_cases<'w>(&'w self, item: &str, of: &BTreeSet<&'f str>) -> Ways<'w, 'f> {
        let mut named = BTreeSet::new();
        for body in self.written_in(item) {
            let code = &self.bodies[body];
            for (_, _, write) in code.writes() {
                let path = match &write.makes {
                    Makes::Made(path) => {
                        named.insert((*path).to_owned());
                        continue;
                    }
                    Makes::VariantOf(path) => path,
                    _ => continue,
                };
                let variants = self.type_of(path).map_or(&[][..], |of| &of.variants);
                let uses = code.uses(write.to.local).iter();
                let asked =
                    uses.filter_map(|used| match &code.blocks()[used.block].end {
                        End::Switch { values, .. } => Some(values),
                        _ => None,
                    });
                let asked = asked.flatten().filter_map(|(number, _)| {
                    variants.iter().find(|one| one.number == *number)
                });
                named.extend(asked.map(|one| format!("{path}::{}", one.name)));
            }
        }
        let every = of.iter().flat_map(|path| {
            let variants = self.type_of(path).map_or(&[][..], |of| &of.variants);
            variants
                .iter()
                .map(move |one| format!("{path}::{}", one.name))
        });
        let left: Vec<_> = every.filter(|one| !named.contains(one)).collect();
        let left: Vec<_> = left.iter().map(|path| short(path)).collect();
        let left = left.join(", ");
        Ways::told(left.is_empty(), move || format!("left out: {left}"))
    }

    /// Whether a function reads each field of these structs.
    fn reads_fields<'w>(&'w self, item: &str, of: &BTreeSet<&'f str>) -> Ways<'w, 'f> {
        let bodies = self.written_in(item);
        let every = of.iter().flat_map(|path| {
            let fields = self.fields_of(path).iter();
            fields.map(move |field| format!("{path}::{field}"))
        });
        let left = every.filter(|field| {
            let mut read = self.readers(field).into_iter();
            !read.any(|spot| bodies.contains(&spot.body))
        });
        let left: Vec<_> = left.map(|field| short(&field)).collect();
        let left = left.join(", ");
        Ways::told(left.is_empty(), move || format!("left out: {left}"))
    }
}
