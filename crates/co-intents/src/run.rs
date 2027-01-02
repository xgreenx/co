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
        At,
        Found,
        Gone,
        Meant,
        Named,
        NotRead,
        Remark,
    },
    bound::{
        Bound,
        Left,
    },
    cases::Case,
    change::{
        Change,
        Stands,
        Stood,
        Touched,
    },
    closures::Runners,
    compared::{
        Compared,
        Limit,
        Wanted,
    },
    deeds::Deed,
    facts::{
        End,
        Kind as BodyKind,
        Makes,
        Misfit,
        Step as Into,
        TypeOf,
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
        Given,
        Item,
        Line,
        Name,
        Step,
        Which,
    },
    truth::{
        Asked,
        Fit,
        Truth,
        Ways,
    },
    typed::Typed,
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

    /// Whether it is no number and none of these.
    fn is_unknown(&self, names: &BTreeSet<&str>) -> bool {
        let numbered = self.said.parse::<usize>().is_ok_and(|at| at > 0);
        !numbered && !names.contains(self.said.as_str())
    }

    /// Why it stands for no argument, field or value where there are these.
    fn not_among(&self, names: BTreeSet<&str>, what: &str) -> Refused {
        let known: Vec<_> = names.into_iter().collect();
        let known = if known.is_empty() {
            "give its number from 1".to_owned()
        } else {
            format!("there are {}", known.join(", "))
        };
        self.refused(format!("no {what} is called `{}`: {known}", self.said))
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
    /// The language itself may end the program.
    Crash(Misfit),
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
            | Self::Whole
            | Self::Crash(_) => None,
        }
    }
}

impl<'f> Kind<'f> {
    /// The path of what is called, made or set there, or the word for what ends the program.
    fn does(&self) -> &'f str {
        match self {
            Self::Call(path) | Self::Maybe(path) | Self::Made(path) | Self::Set(path) => {
                path
            }
            Self::Crash(by) => by.word(),
            Self::Handed
            | Self::Lent
            | Self::Read
            | Self::Out
            | Self::Later
            | Self::Match(_)
            | Self::Whole => "",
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
struct Had<'f, K> {
    /// The paths of what they name, by what each step was asked for with.
    of: BTreeMap<K, BTreeSet<&'f str>>,
    /// The first name of a group that it has not.
    doubt: Option<String>,
}

enum Question<'c, 'p, 'f> {
    Behind(Upwards<'p, 'f, Behind<'p, 'f>>),
    Onward(Upwards<'p, 'f, Onward<'p, 'f>>),
    Below(&'c str),
    Changed(&'p Touched),
    InLoop(Upwards<'p, 'f, Loops<'p, 'f>>),
    Given(&'c Which, Box<RefCell<Origin<'p, 'f>>>),
    Compared(&'c Which, Box<Compared<'p, 'f>>),
    Is(&'c Name, Typed<'p, 'f>),
    Error,
    Result(Fate),
    NamesCases(Option<BTreeSet<&'f str>>),
    ReadsFields(BTreeSet<&'f str>),
}

/// One of the things that a place is given, for a check that asks about each.
struct Piece<'p, 'f> {
    /// Its name, and that of its field.
    name: String,
    /// What it is, or why that is not told.
    thing: Result<Thing<'p, 'f>, String>,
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
    /// What the check's lines name as given to a function, each as its body and local.
    set_outside: BTreeSet<(usize, usize)>,
    program: &'p Program<'f>,
    meant: Vec<Meant>,
    gone: Vec<Gone>,
    bound: Rc<Left>,
    /// The functions that it is about and that code which was not read runs too.
    elsewhere: Vec<String>,
    runners: Rc<Runners<'p, 'f>>,
    /// Whether it is about the places at which the language itself may end the program.
    of_crashes: bool,
}

impl Stands {
    /// What a check without a requirement says of a place that its lines `where` fit so: it is one, unless that is not known.
    fn listed(place: &Place<'_>, meant: &[Fit]) -> Self {
        let mut partly = meant.iter().filter(|fit| !fit.fits());
        let first = partly.next();
        // Where two lines fit some ways each, it may be that none fits both.
        let unclear = partly.next().or(first.filter(|fit| !fit.yes));
        if let Some(fit) = unclear {
            let hangs = fit.unless.as_ref().map(|unless| &unless.why);
            let why = fit.open.as_ref().or(hangs).or(fit.no.as_ref());
            return Self::Unclear(why.cloned().unwrap_or_default());
        }
        // A function that is handed on counts as called.
        let unsure = place.kind.unsure();
        let unsure = unsure.filter(|_| !matches!(place.kind, Kind::Handed));
        Self::Is(unsure.map_or(Truth::Holds, |why| Truth::NotKnown(why.to_owned())))
    }

    /// How a place stands of whose things each stands so, with its name: as the worst of those that are meant. One that is
    /// only listed is a place where one of them is.
    fn of_each(all: Vec<(String, Self)>, lists: bool) -> Self {
        let rank = |stands: &Self| match stands {
            Self::Is(Truth::Holds) if lists => 7,
            Self::Is(Truth::DoesNotHold(_)) => 6,
            Self::Is(Truth::DoesNotHoldUnless(_)) => 5,
            Self::Is(Truth::NotKnown(_)) => 4,
            Self::Unclear(_) => 3,
            Self::Is(Truth::HoldsUnless(_)) => 2,
            Self::Is(Truth::Holds) => 1,
            Self::NotMeant | Self::Untouched | Self::Absent | Self::NotRead(_) => 0,
        };
        let is_sure = |(_, stands): &(String, Self)| matches!(stands, Self::Is(_));
        let any_sure = all.iter().any(is_sure);
        let worst = all.iter().map(|(_, stands)| rank(stands)).max();
        let mut all: Vec<_> = all
            .into_iter()
            .filter(|(_, stands)| Some(rank(stands)) == worst)
            .collect();
        let why = all.iter().filter_map(|(name, stands)| match stands {
            Self::Is(
                Truth::DoesNotHold(why)
                | Truth::DoesNotHoldUnless(why)
                | Truth::NotKnown(why)
                | Truth::HoldsUnless(why),
            )
            | Self::Unclear(why) => Some(match name.is_empty() {
                true => why.clone(),
                false => format!("{name}: {why}"),
            }),
            _ => None,
        });
        let why = why.collect::<Vec<_>>().join("; ");
        match all.pop().map(|(_, stands)| stands) {
            Some(Self::Is(Truth::DoesNotHold(_))) => Self::Is(Truth::DoesNotHold(why)),
            Some(Self::Is(Truth::DoesNotHoldUnless(_))) => {
                Self::Is(Truth::DoesNotHoldUnless(why))
            }
            Some(Self::Is(Truth::NotKnown(_))) => Self::Is(Truth::NotKnown(why)),
            // What is known to be meant makes the place one.
            Some(Self::Unclear(_)) if any_sure => Self::Is(Truth::NotKnown(why)),
            Some(Self::Unclear(_)) => Self::Unclear(why),
            Some(Self::Is(Truth::HoldsUnless(_))) => Self::Is(Truth::HoldsUnless(why)),
            Some(other) => other,
            None => Self::NotMeant,
        }
    }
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
        let (answer, _) = self.stands(program, bound, false)?;
        Ok(answer)
    }

    /// What the check finds in `head` with what the change did to that, which [`Program::changed_by`] told it, since `base`.
    /// Where the check does not run on the base, as it names something new, the answer is that of the head alone and says why.
    pub fn run_since<'f>(
        &self,
        base: &Program<'_>,
        head: &Program<'f>,
    ) -> Result<Answer, Refused> {
        self.run_since_within(base, head, Bound::default())
    }

    /// The same, with another end for each of the two.
    pub fn run_since_within<'f>(
        &self,
        base: &Program<'_>,
        head: &Program<'f>,
        bound: Bound,
    ) -> Result<Answer, Refused> {
        let (mut answer, is) = self.stands(head, bound, false)?;
        let none = Touched::default();
        let touched = head.touched.unwrap_or(&none);
        answer.change = Some(match self.stands(base, bound, true) {
            Ok((before, was)) => {
                answer.finished &= before.finished;
                let (differs, same) = Change::between((base, &was), (head, &is), touched);
                Ok(Change {
                    differs,
                    same,
                    not_read: before.not_read,
                    of_touched: self.only.iter().any(Line::asks_changed),
                })
            }
            Err(why) => Err(why),
        });
        Ok(answer)
    }

    /// How each place of `find` stands, and the answer that comes of it. At the base of a change all code counts as touched:
    /// the head tells which is.
    fn stands<'f>(
        &self,
        program: &Program<'f>,
        bound: Bound,
        is_base: bool,
    ) -> Result<(Answer, Vec<Stood<'f>>), Refused> {
        // Those of the check before.
        program.take_climbed();
        let mut run = Run {
            program,
            set_outside: BTreeSet::new(),
            meant: Vec::new(),
            gone: Vec::new(),
            bound: Rc::new(Left::of(bound)),
            elsewhere: Vec::new(),
            runners: Rc::new(Runners::new(program)),
            of_crashes: matches!(self.find, Find::Crashes(_)),
        };
        let places = run.places(&self.find)?;
        run.is_given(&self.only, &self.find)?;
        run.is_given(&self.must, &self.find)?;
        run.set_outside = run.named_as_given(self.only.iter().chain(&self.must))?;
        // What the change left alone is left out first, whatever else would leave it out.
        let (changed, others): (Vec<_>, Vec<_>) =
            self.only.iter().partition(|line| line.asks_changed());
        let changed = changed.into_iter().filter(|_| !is_base);
        let only = run.lines(changed.chain(others))?;
        let must = run.lines(&self.must)?;
        let asked = self.only.iter().chain(&self.must);
        let mut asked = asked.flat_map(|line| &line.any);
        let of_each = asked.any(|one| matches!(one.ask.which(), Some(Which::Each)));
        let (mut all, mut derived) = (Vec::new(), 0);
        let mut to_the_end = false;
        let mut looked = BTreeSet::new();
        for place in &places {
            let code = &program.bodies[place.spot.body].facts;
            // Nobody wrote it.
            if code.written_by.is_some_and(|by| by.starts_with("derive(")) {
                derived += 1;
                continue;
            }
            let stands = match of_each {
                true => {
                    let pieces = run.pieces(place).into_iter().map(|piece| {
                        let stands = run.says(place, Some(&piece), &only, &must);
                        (piece.name, stands)
                    });
                    Stands::of_each(pieces.collect(), must.is_empty())
                }
                false => run.says(place, None, &only, &must),
            };
            let holds =
                matches!(stands, Stands::Is(Truth::Holds | Truth::HoldsUnless(_)));
            to_the_end |=
                holds && !to_the_end && run.waits_behind(place, &must, &mut looked);
            all.push(Stood {
                file: code.file,
                line: program.line_of(place),
                item: code.item,
                does: place.kind.does(),
                root: program.root_of(place.spot.body),
                stands,
            });
        }
        let (mut found, mut left) = (Vec::new(), 0);
        let mut unclear: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for one in &all {
            match &one.stands {
                Stands::Unclear(why) => {
                    let of = unclear.entry(why.clone()).or_default();
                    let at = At(one.file, one.line);
                    of.push(format!("{at} {}", short(one.item)));
                }
                Stands::Is(truth) => found.push(Found {
                    file: one.file.to_owned(),
                    line: one.line,
                    function: short(one.item),
                    truth: truth.clone(),
                }),
                Stands::NotMeant
                | Stands::Untouched
                | Stands::Absent
                | Stands::NotRead(_) => left += 1,
            }
        }
        found.sort();
        let mut unclear: Vec<_> = unclear.into_iter().collect();
        unclear.sort_by_key(|(_, of)| usize::MAX - of.len());
        let answer = Answer {
            check: self.name.clone(),
            lists: self.must.is_empty(),
            change: None,
            crates: program.crates().into_iter().map(str::to_owned).collect(),
            by_order: run.by_order(&self.must),
            to_the_end,
            remarks: self.remarks(program),
            not_read: run.not_read(
                &self.find,
                found.iter().any(|one| one.truth == Truth::Holds),
            ),
            meant: run.meant,
            gone: run.gone,
            places: found,
            left,
            unclear,
            derived,
            elsewhere: run.elsewhere,
            finished: !run.bound.is_late(),
        };
        Ok((answer, all))
    }
}

impl Check {
    /// What a reader of the answer has to know beside it.
    fn remarks(&self, program: &Program<'_>) -> Vec<Remark> {
        let mut asked = self
            .only
            .iter()
            .chain(&self.must)
            .flat_map(|line| &line.any);
        let compares = asked.any(|one| matches!(one.ask, Ask::Compared(..)));
        let overflows = matches!(self.find, Find::Crashes(None | Some(Misfit::Overflow)))
            && program.crashes().any(|(by, _)| by == Misfit::Overflow);
        let all = [
            (compares, Remark::Limit),
            (matches!(self.find, Find::Crashes(_)), Remark::Crashes),
            (overflows, Remark::Wraps),
        ];
        let said = all.into_iter().filter(|(is, _)| *is);
        said.map(|(_, remark)| remark).collect()
    }
}

impl<'p, 'f> Run<'p, 'f> {
    /// What the check's lines say of a place together.
    fn says(
        &self,
        place: &Place<'f>,
        piece: Option<&Piece<'p, 'f>>,
        only: &[Vec<Asking<'_, 'p, 'f>>],
        must: &[Vec<Asking<'_, 'p, 'f>>],
    ) -> Stands {
        let mut meant = Vec::new();
        for line in only {
            let fit = self.line((place, piece), line, Ways::read_as_meant);
            if fit.fails() {
                let changed = |one: &Asking<'_, '_, '_>| {
                    matches!(one.question, Question::Changed(_))
                };
                return match line.iter().any(changed) {
                    true => Stands::Untouched,
                    false => Stands::NotMeant,
                };
            }
            meant.push(fit);
        }
        if must.is_empty() {
            return Stands::listed(place, &meant);
        }
        let must: Vec<_> = must
            .iter()
            .map(|line| self.line((place, piece), line, Ways::read))
            .collect();
        if must.iter().all(Fit::fits) {
            return Stands::Is(Truth::Holds);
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
            return Stands::Is(Truth::DoesNotHold(no));
        }
        if let Some(mixed) = mixed {
            let hangs = mixed.unless.as_ref().map(|unless| &unless.why);
            let why = mixed.open.as_ref().or(hangs).cloned();
            if !mixed.yes {
                return Stands::Unclear(why.unwrap_or_default());
            }
            let apart = mixed.no.clone().or(why).unwrap_or_default();
            let wrong = bad
                .map(|_| no)
                .or_else(|| open.cloned())
                .or_else(|| Some(unless().next()?.why.clone()))
                .unwrap_or_default();
            return Stands::Is(Truth::NotKnown(format!(
                "some ways here are not meant ({apart}), and some are not right ({wrong})"
            )));
        }
        let unsure = bad.and(place.kind.unsure()).map(str::to_owned);
        // One way without it settles a no, whatever the others do. A yes needs all of them.
        let missing = unless().find(|unless| !unless.fits);
        let fitting = unless().next().filter(|_| open.is_none());
        Stands::Is(match (unsure, missing, fitting) {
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
    fn not_read(&self, find: &Find, holds: bool) -> NotRead {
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
                named.push(Named::Missed(one.clone()));
                continue;
            }
            for word in words.iter().copied().filter(|word| one.holds(word)) {
                match of_several(word) {
                    false => named.push(Named::Word {
                        word: word.to_owned(),
                        on_the_way: false,
                        at: one.clone(),
                    }),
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
                    false => named.push(Named::Word {
                        word: word.to_owned(),
                        on_the_way: true,
                        at: one.clone(),
                    }),
                    true => {
                        let files = on_the_way.entry(word.to_owned()).or_default();
                        files.insert(one.file.clone());
                    }
                }
            }
        }
        if let Find::Crashes(None | Some(Misfit::Overflow)) = find {
            let wraps = self.program.wrapping();
            named.extend(wraps.map(|name| Named::Wraps(name.to_owned())));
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
    fn had<'s, K: Ord>(
        &mut self,
        steps: impl IntoIterator<Item = (K, &'s Step)>,
        find: impl Fn(&Self, &K, &Step) -> Result<BTreeSet<&'f str>, Refused>,
    ) -> Result<Had<'f, K>, Refused> {
        let mut had = Had {
            of: BTreeMap::new(),
            doubt: None,
        };
        let mut lacking: BTreeMap<&str, (&Name, String)> = BTreeMap::new();
        let mut met = BTreeSet::new();
        for (key, step) in steps {
            let said = step.said();
            match (find(self, &key, step), &step.group) {
                (Ok(paths), _) => {
                    self.means(said, &paths);
                    met.insert(said.said.as_str());
                    had.of.entry(key).or_default().extend(paths);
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
        // One walk answers for all that do the same.
        let by_deed = steps.iter().map(|step| (step.does, step));
        let Had { of, doubt } = self.had(by_deed, |run, _, step| run.done(step))?;
        let deeds = of.into_iter();
        let deeds = deeds.map(|(does, of)| Deed::new(program, does, of));
        Ok((deeds.collect(), doubt))
    }

    /// What the code has that a step names.
    fn done(&self, step: &Step) -> Result<BTreeSet<&'f str>, Refused> {
        let (name, program) = (&step.name, self.program);
        match step.does {
            Does::Call => {
                self.found(name, program.functions().iter().copied(), "function")
            }
            Does::Make => self.found(name, program.made(), "type that is made"),
            Does::Set => self.found(name, program.fields_set(), "field that is set"),
            Does::Read => self.found(name, program.fields(), "field that is read"),
        }
    }

    /// The functions of ours that are given what `given` names.
    fn given_to(&self, given: &Given) -> Result<BTreeSet<&'f str>, Refused> {
        let program = self.program;
        let name = &given.of.name;
        let mut paths =
            self.found(name, program.own().iter().copied(), "function of ours")?;
        let bodies = paths.iter().flat_map(|path| program.bodies_of(path));
        let names = bodies.flat_map(|body| program.bodies[*body].all_given());
        let names: BTreeSet<&str> = names.collect();
        paths.retain(|path| program.given_as(path, &given.which).next().is_some());
        match (&given.which, paths.is_empty()) {
            (_, false) => Ok(paths),
            (Which::One(which), true) => Err(which.not_among(names, "argument")),
            // One of a group that is given nothing takes nothing from what the others are given.
            (Which::Each, true) if given.of.group.is_some() => Ok(paths),
            (Which::Each, true) => {
                Err(name.refused(format!("`{}` is given nothing", name.said)))
            }
        }
    }

    /// What these lines name as given to a function.
    fn named_as_given<'c>(
        &self,
        lines: impl Iterator<Item = &'c Line>,
    ) -> Result<BTreeSet<(usize, usize)>, Refused> {
        let sources = lines.flat_map(|line| &line.any).filter_map(|one| {
            let Ask::Given(_, From::Steps(items)) = &one.ask else {
                return None;
            };
            Some(items)
        });
        let given = sources.flatten().filter_map(|item| match item {
            Item::Given(given) => Some(given),
            Item::Step(_) => None,
        });
        let mut all = BTreeSet::new();
        for given in given {
            match self.given_to(given) {
                Ok(paths) => all.extend(
                    paths
                        .into_iter()
                        .flat_map(|path| self.program.given_as(path, &given.which)),
                ),
                // One that a group names is told beside the answer.
                Err(_) if given.of.group.is_some() => {}
                Err(why) => return Err(why),
            }
        }
        Ok(all)
    }

    /// What a value is to come from, and why that may be more.
    fn source(
        &mut self,
        items: &[Item],
    ) -> Result<(Source<'f>, Option<String>), Refused> {
        let program = self.program;
        let numbered = items.iter().enumerate();
        let numbered = numbered.map(|(at, item)| (at, item.step()));
        let Had { of, doubt } = self.had(numbered, |run, at, _| match &items[*at] {
            Item::Step(step) => run.done(step),
            Item::Given(given) => run.given_to(given),
        })?;
        let mut source = Source::default();
        for (at, paths) in of {
            match &items[at] {
                Item::Step(step) => source.add(step.does, paths),
                Item::Given(given) => source.give(
                    paths
                        .into_iter()
                        .flat_map(|path| program.given_as(path, &given.which)),
                ),
            }
        }
        Ok((source, doubt))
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
            Find::Crashes(kind) => {
                let all = program.crashes();
                let all = all.filter(|(by, _)| kind.is_none_or(|kind| kind == *by));
                let all = all.map(|(by, spot)| Place {
                    spot,
                    kind: Kind::Crash(by),
                });
                all.collect()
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
        lines: impl IntoIterator<Item = &'c Line>,
    ) -> Result<Vec<Vec<Asking<'c, 'p, 'f>>>, Refused> {
        let lines = lines.into_iter();
        lines.map(|line| self.asks(&line.any)).collect()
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
                        if of.is_same(which)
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
            } else if let Question::Is(which, typed) = asking.question {
                // The same holds of its type.
                let same = all.iter_mut().find_map(|one| match &mut one.question {
                    Question::Is(of, into)
                        if of.said == which.said
                            && one.how == Asked::Every
                            && asking.how == Asked::Every =>
                    {
                        Some(into)
                    }
                    _ => None,
                });
                match same {
                    Some(into) => into.join(typed),
                    None => all.push(Asking {
                        how: asking.how,
                        question: Question::Is(which, typed),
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
        let steps = steps.iter().map(|step| (step.does, step));
        let Had { of, doubt } = self.had(steps, |run, _, step| {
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
            Ask::Changed => match program.touched {
                Some(touched) => Question::Changed(touched),
                None => {
                    return Err(one.at.refused(
                        "nothing tells what changed: `co check --since <commit>` compares with a commit"
                            .to_owned(),
                    ));
                }
            },
            Ask::InLoop => Question::InLoop(self.upwards(
                Loops(program),
                Reach::Times,
                |program, body| {
                    format!("nothing that leads to {} is a loop", program.called(body))
                },
            )),
            Ask::Given(which, from) => {
                let source = match from {
                    From::Steps(items) => {
                        let (source, gone) = self.source(items)?;
                        doubt = gone;
                        source
                    }
                    From::Constant(name) => Source::of_constants(self.named(
                        name,
                        program.constants(),
                        "constant",
                    )?),
                    From::Fixed => Source::fixed(),
                };
                let source = source.beside(&self.set_outside);
                let origin = Origin::new(program, source, Rc::clone(&self.bound));
                Question::Given(which, Box::new(RefCell::new(origin)))
            }
            Ask::Compared(which, with) => {
                let wanted = match with {
                    None => Wanted::Looked {
                        beside: self.of_crashes,
                    },
                    Some((sides, limit)) => {
                        let (limit, gone) = self.limit(limit)?;
                        doubt = gone;
                        Wanted::Stands(*sides, limit)
                    }
                };
                let bound = Rc::clone(&self.bound);
                let compared = Compared::new(program, wanted, bound);
                Question::Compared(which, Box::new(compared))
            }
            Ask::Is(which, of) => {
                let of = self.named(of, program.named_types(), "type of an argument")?;
                Question::Is(which, Typed::new(program, of, Rc::clone(&self.bound)))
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

    /// The limit, and why it may be more than that.
    fn limit(&mut self, of: &From<Step>) -> Result<(Limit<'f>, Option<String>), Refused> {
        let limit = match of {
            From::Steps(steps) => {
                let (deeds, doubt) = self.deeds(steps)?;
                return Ok((Limit::Steps(deeds), doubt));
            }
            From::Constant(name) => {
                let of = self.program.constants();
                Limit::Constants(self.named(name, of, "constant")?)
            }
            From::Fixed => Limit::Fixed,
        };
        Ok((limit, None))
    }

    /// Refuses the name of an argument or a field that none of these places has.
    fn is_given(&self, lines: &[Line], find: &Find) -> Result<(), Refused> {
        let program = self.program;
        let asked = lines.iter().flat_map(|line| &line.any);
        let mut asked = asked.filter_map(|one| match (&one.ask, one.ask.which()) {
            (Ask::Is(name, _), _) | (_, Some(Which::One(name))) => Some(name),
            (_, Some(Which::Each) | None) => None,
        });
        let steps = match find {
            Find::Steps(steps) => steps,
            Find::Crashes(kind) => {
                let kinds = [
                    Misfit::Index,
                    Misfit::Slice,
                    Misfit::Division,
                    Misfit::Overflow,
                ];
                let kinds = kinds
                    .iter()
                    .filter(|one| kind.is_none_or(|kind| kind == **one));
                let names = kinds.flat_map(|one| one.given()).copied().collect();
                return match asked.find(|which| which.is_unknown(&names)) {
                    Some(which) => Err(which.not_among(names, "value")),
                    None => Ok(()),
                };
            }
            Find::WaysOut(_) | Find::Matches(_) | Find::Functions(_) => return Ok(()),
        };
        let names = steps.iter().flat_map(|step| step.given(program));
        let names: BTreeSet<&str> = names.collect();
        let calls = steps.iter().filter(|step| step.does == Does::Call).count();
        let what = match calls {
            0 => "field",
            all if all == steps.len() => "argument",
            _ => "argument or field",
        };
        match asked.find(|which| which.is_unknown(&names)) {
            Some(which) => Err(which.not_among(names, what)),
            None => Ok(()),
        }
    }

    /// How the ways to a place fit a line.
    fn line(
        &self,
        place: (&Place<'f>, Option<&Piece<'p, 'f>>),
        any: &[Asking<'_, 'p, 'f>],
        read: impl Fn(Ways<'p, 'f>, Asked) -> Fit,
    ) -> Fit {
        let fits = any
            .iter()
            .map(|one| read(self.ways_of(place, one), one.how));
        let mut all: Vec<_> = fits.collect();
        match all.len() {
            1 => all.pop().unwrap_or_default(),
            _ => Fit::either(all),
        }
    }

    fn ways_of(
        &self,
        place: (&Place<'f>, Option<&Piece<'p, 'f>>),
        asking: &Asking<'_, 'p, 'f>,
    ) -> Ways<'p, 'f> {
        let ways = self.ways(place, &asking.question);
        match &asking.doubt {
            Some(why) => {
                let why = why.clone();
                ways.doubted(move || why.clone())
            }
            None => ways,
        }
    }

    fn ways(
        &self,
        (place, piece): (&Place<'f>, Option<&Piece<'p, 'f>>),
        question: &Question<'_, 'p, 'f>,
    ) -> Ways<'p, 'f> {
        let program = self.program;
        let body = place.spot.body;
        let ways = self.asked((place, piece), question);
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

    fn asked(
        &self,
        (place, piece): (&Place<'f>, Option<&Piece<'p, 'f>>),
        question: &Question<'_, 'p, 'f>,
    ) -> Ways<'p, 'f> {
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
                    match file.is_empty() {
                        true => format!("it is {}", At(file, 0)),
                        false => format!("it stands in {file}"),
                    }
                })
            }
            Question::Changed(touched) => {
                match touched.touches(code.facts.file, program.line_of(place)) {
                    Some(is) => {
                        Ways::told(is, || "the change left its function alone".to_owned())
                    }
                    None => Ways::open(|| {
                        "where its function ends is not told, and the change touched its file"
                            .to_owned()
                    }),
                }
            }
            Question::InLoop(_) if matches!(place.kind, Kind::Out | Kind::Later) => {
                Ways::told(code.leaves_loop(spot.block), || {
                    "the way out comes from no loop".to_owned()
                })
            }
            Question::InLoop(above) => above.ways(spot),
            Question::Given(which, origin) => match self.which(place, piece, which) {
                Ok(thing) => origin.borrow_mut().of(spot, thing),
                Err(why) => Ways::open(move || why.clone()),
            },
            Question::Compared(which, compared) => {
                match self.which(place, piece, which) {
                    Ok(thing) => compared.of(spot, thing),
                    Err(why) => Ways::open(move || why.clone()),
                }
            }
            Question::Is(which, typed) => match self.type_given(place, which) {
                Ok(of) => typed.of(spot, of),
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
                    let places = up.places.iter().chain(&up.perhaps);
                    let new = places.filter(|spot| looked.insert((line, **spot)));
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

    /// What a place is given as `which`, where `piece` is the one that is asked about now.
    fn which(
        &self,
        place: &Place<'f>,
        piece: Option<&Piece<'p, 'f>>,
        which: &Which,
    ) -> Result<Thing<'p, 'f>, String> {
        match (which, piece) {
            (Which::One(name), _) => self.given(place, name),
            (Which::Each, Some(piece)) => piece.thing.clone(),
            (Which::Each, None) => Err("it is given nothing".to_owned()),
        }
    }

    /// Each thing that a place is given, but for what a method is called on; of a struct each field that the called function
    /// reads in its place.
    fn pieces(&self, place: &Place<'f>) -> Vec<Piece<'p, 'f>> {
        let (program, spot) = (self.program, place.spot);
        let (values, names): (&'p [Value<&'f str>], Vec<Option<&str>>) = match place.kind
        {
            Kind::Call(path) | Kind::Maybe(path) => {
                let call = program.call(spot);
                let Some(call) = call else {
                    return Vec::new();
                };
                let body = program.body(spot.body, call.real);
                let body = body.or_else(|| program.bodies_of(path).first().copied());
                let code = body.map(|body| &program.bodies[body]);
                let mut pieces = Vec::new();
                for (at, value) in call.args.iter().enumerate() {
                    let name = code.and_then(|code| code.locals().get(at + 1)?.name);
                    if name == Some("self") {
                        continue;
                    }
                    let name = name.map_or_else(|| (at + 1).to_string(), str::to_owned);
                    let parts =
                        code.map_or(vec![Vec::new()], |code| code.read_of(at + 1));
                    pieces.extend(parts.into_iter().map(|steps| {
                        let field = steps.last().and_then(|step| match step {
                            Into::Field(path) => Some(last(path)),
                            _ => None,
                        });
                        let name = match field {
                            Some(field) => format!("arg {name}.{field}"),
                            None => format!("arg {name}"),
                        };
                        Piece {
                            name,
                            thing: Ok(Thing::Value(value, steps)),
                        }
                    }));
                }
                return pieces;
            }
            Kind::Made(path) => {
                let write = program.write(spot);
                let names = program.fields_of(path).iter();
                let names = names.map(|name| Some(*name)).collect();
                (write.map_or(&[], |write| &write.of), names)
            }
            Kind::Crash(_) => {
                let crash = program.crash(spot);
                let names = crash.map_or(&[][..], |crash| crash.by.given()).iter();
                let names = names.map(|name| Some(*name)).collect();
                (crash.map_or(&[][..], |crash| &crash.of), names)
            }
            Kind::Set(_)
            | Kind::Lent
            | Kind::Handed
            | Kind::Read
            | Kind::Out
            | Kind::Later
            | Kind::Match(_)
            | Kind::Whole => {
                let first = Name {
                    said: "1".to_owned(),
                    line: 0,
                    column: 0,
                };
                return vec![Piece {
                    name: String::new(),
                    thing: self.given(place, &first),
                }];
            }
        };
        let values = values.iter().enumerate().map(|(at, value)| {
            let name = names.get(at).copied().flatten();
            Piece {
                name: name.map_or_else(
                    || format!("arg {}", at + 1),
                    |name| format!("arg {name}"),
                ),
                thing: Ok(Thing::Value(value, Vec::new())),
            }
        });
        values.collect()
    }

    /// The type of what a call gives as `which`.
    fn type_given(
        &self,
        place: &Place<'f>,
        which: &Name,
    ) -> Result<TypeOf<&'f str>, String> {
        let of = match place.kind {
            Kind::Call(path) | Kind::Maybe(path) => {
                let call = self.program.call(place.spot);
                call.and_then(|call| {
                    let at = self.argument(path, call.real, which)?;
                    call.given.get(at).copied()
                })
            }
            Kind::Handed => {
                return Err("it is handed on here: who runs it gives this".to_owned());
            }
            _ => None,
        };
        of.ok_or_else(|| format!("it is given no `{}`", which.said))
    }

    /// Where among the arguments of a call of `path`, by which `real` runs, `which` stands.
    fn argument(&self, path: &str, real: &str, which: &Name) -> Option<usize> {
        let program = self.program;
        let bodies = [path, real]
            .into_iter()
            .flat_map(|path| program.bodies_of(path));
        let mut at =
            bodies.filter_map(|body| program.bodies[*body].position(&which.said));
        at.next().or_else(|| which.number())
    }

    /// What a place gives as `which`.
    fn given(&self, place: &Place<'f>, which: &Name) -> Result<Thing<'p, 'f>, String> {
        let program = self.program;
        let (values, named): (&'p [Value<&'f str>], Option<usize>) = match place.kind {
            Kind::Call(path) | Kind::Maybe(path) => {
                let call = program.call(place.spot);
                let real = call.map_or("", |call| call.real);
                let at = self.argument(path, real, which);
                (call.map_or(&[], |call| &call.args), at)
            }
            Kind::Made(path) => {
                let fields = program.fields_of(path);
                let at = fields.iter().position(|field| *field == which.said);
                let write = program.write(place.spot);
                (write.map_or(&[], |write| &write.of), at)
            }
            Kind::Crash(_) => {
                let crash = program.crash(place.spot);
                let of = crash.map_or(&[][..], |crash| &crash.of);
                let names = crash.map_or(&[][..], |crash| crash.by.given());
                (of, names.iter().position(|name| *name == which.said))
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
        named
            .or_else(|| which.number())
            .and_then(|at| values.get(at))
            .map(|value| Thing::Value(value, Vec::new()))
            .ok_or_else(|| format!("it is given no `{}`", which.said))
    }
}

trait OfMisfit {
    /// What a check calls it.
    fn word(&self) -> &'static str;
    /// The names of the values that decide, in their order.
    fn given(&self) -> &'static [&'static str];
}

impl OfMisfit for Misfit {
    fn word(&self) -> &'static str {
        match self {
            Self::Index => "index",
            Self::Slice => "slice",
            Self::Division => "division",
            Self::Overflow => "overflow",
        }
    }

    fn given(&self) -> &'static [&'static str] {
        match self {
            Self::Index => &["index", "length"],
            Self::Slice => &["range"],
            Self::Division => &["divisor", "number"],
            Self::Overflow => &["left", "right"],
        }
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

    /// The ways into what it is given as `local` to each field that it reads there, and to the whole where it uses that.
    fn read_of(&self, local: usize) -> Vec<Vec<Into<&'f str>>> {
        let uses = self.uses(local).iter().map(|used| {
            let steps = &used.place(self).steps;
            let is_field = |step: &Into<&str>| matches!(step, Into::Field(_));
            let plain = steps
                .iter()
                .take_while(|step| **step == Into::Behind)
                .count();
            match steps.get(plain).is_some_and(is_field) {
                true => steps[..=plain].to_vec(),
                false => Vec::new(),
            }
        });
        let uses: BTreeSet<_> = uses.collect();
        match uses.is_empty() {
            true => vec![Vec::new()],
            false => uses.into_iter().collect(),
        }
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

impl Which {
    /// Whether the other one is called the same.
    fn is_same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::One(one), Self::One(other)) => one.said == other.said,
            (Self::Each, Self::Each) => true,
            (Self::One(_), Self::Each) | (Self::Each, Self::One(_)) => false,
        }
    }
}

impl<'f> Program<'f> {
    /// The bodies of a function, each with the local that it is given this as. What a method is called on is named by
    /// `self` alone: the program holds it, whoever calls.
    fn given_as(
        &self,
        path: &str,
        which: &Which,
    ) -> impl Iterator<Item = (usize, usize)> {
        let bodies = self.bodies_of(path).iter();
        bodies.flat_map(move |body| {
            let code = &self.bodies[*body];
            let fits = move |local: &usize| match which {
                Which::One(name) => {
                    code.position(&name.said).map(|at| at + 1) == Some(*local)
                        || name.said.parse() == Ok(*local)
                }
                Which::Each => code.locals()[*local].name != Some("self"),
            };
            (1..=code.facts.args)
                .filter(fits)
                .map(move |local| (*body, local))
        })
    }

    /// The line of a place; of a function itself its first one.
    fn line_of(&self, place: &Place<'f>) -> u32 {
        let line = self.line(place.spot);
        let line = line.filter(|_| !matches!(place.kind, Kind::Whole));
        line.unwrap_or(self.bodies[place.spot.body].facts.line)
    }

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
                (Makes::Compared { .. } | Makes::Not | Makes::Computed, _) => {
                    all.add(Ways::no(move || format!("it is worked out, {at}")));
                }
                (
                    Makes::Same
                    | Makes::Borrow
                    | Makes::Closure(_)
                    | Makes::Tuple
                    | Makes::VariantOf(_)
                    | Makes::Untold,
                    _,
                ) => {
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
