//! Yes, no, or not known: of a place, and of each way that leads to it.

use crate::facts::{
    Place,
    Step,
};
use std::{
    collections::BTreeSet,
    mem,
    rc::Rc,
};

/// A way into a value.
pub(crate) trait Steps {
    /// Whether it leads to one of several things that lie there beside each other. What a variant of the language holds
    /// lies there alone.
    fn read_a_piece(&self) -> bool;
}

impl Steps for [Step<&str>] {
    fn read_a_piece(&self) -> bool {
        self.iter().enumerate().any(|(at, step)| match step {
            Step::Part(_) | Step::Element => true,
            Step::Field(_) => {
                let before = at.checked_sub(1).map(|before| &self[before]);
                !matches!(before, Some(Step::Variant(_)))
            }
            Step::Behind | Step::Variant(_) => false,
        })
    }
}

/// Whether something holds at a place.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Truth {
    /// It does.
    Holds,
    /// It does not; why, where there is more to say than that.
    DoesNotHold(String),
    /// It does not, unless a call that names no function runs the step there: which call, and why not.
    DoesNotHoldUnless(String),
    /// It does, unless such a call runs the step there: which call.
    HoldsUnless(String),
    /// The facts do not tell, and why.
    NotKnown(String),
}

/// On which ways something has to be so.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Asked {
    Every,
    Some,
    No,
}

/// How the ways to a place fit one line of a check: whether one fits, why one does not, and why one is not known.
#[derive(Clone, Debug, Default)]
pub(crate) struct Fit {
    pub(crate) yes: bool,
    pub(crate) no: Option<String>,
    pub(crate) open: Option<String>,
    /// Where it hangs on a call alone that names no function.
    pub(crate) unless: Option<Unless>,
}

/// What a way says that ends well or badly unless a call which names no function does the step.
#[derive(Clone, Debug)]
pub(crate) struct Unless {
    /// Whether it fits unless that call does it.
    pub(crate) fits: bool,
    pub(crate) why: String,
}

impl Fit {
    pub(crate) fn yes() -> Self {
        Self {
            yes: true,
            ..Self::default()
        }
    }

    pub(crate) fn open(why: String) -> Self {
        Self {
            open: Some(why),
            ..Self::default()
        }
    }

    /// Whether every way fits.
    pub(crate) fn fits(&self) -> bool {
        self.yes && self.no.is_none() && self.open.is_none() && self.unless.is_none()
    }

    /// Whether no way does.
    pub(crate) fn fails(&self) -> bool {
        self.no.is_some() && !self.yes && self.open.is_none() && self.unless.is_none()
    }

    /// Whether no way does, unless a call that names no function does the step.
    fn fails_unless(&self) -> bool {
        let hangs = self.unless.as_ref().is_some_and(|unless| !unless.fits);
        hangs && !self.yes && self.open.is_none()
    }

    /// The fit of several conditions of which one has to hold, where they are read apart: one that holds settles it.
    pub(crate) fn either(all: Vec<Self>) -> Self {
        let mut left = Vec::new();
        let (mut first, mut hangs) = (None, None);
        for one in all {
            if one.fits() {
                return one;
            }
            if one.fails() {
                first.get_or_insert(one);
            } else if one.fails_unless() {
                hangs.get_or_insert(one);
            } else {
                left.push(one);
            }
        }
        match (left.pop(), left.is_empty()) {
            (Some(mut one), true) => {
                // Where that one lacks, the other may have held.
                if let Some(hangs) = hangs
                    && one.no.take().is_some()
                {
                    one.unless = hangs.unless;
                }
                one
            }
            (Some(_), false) => Self::open(
                "some ways do the one and some the other, which is not followed together"
                    .to_owned(),
            ),
            (None, _) => hangs.or(first).unwrap_or_default(),
        }
    }
}

/// Why a way says what it says, written only where an answer shows it; none where there is no more to say.
#[derive(Clone)]
struct Why<'w>(Option<Rc<dyn Fn() -> String + 'w>>);

impl<'w> Why<'w> {
    fn new(why: impl Fn() -> String + 'w) -> Option<Self> {
        Some(Self(Some(Rc::new(why))))
    }

    fn written(&self) -> String {
        self.0.as_ref().map_or_else(String::new, |why| why())
    }
}

/// What may turn the code aside on a way to a place.
#[derive(Clone)]
pub(crate) enum Aside {
    /// This, as a person reads it.
    At(Rc<str>),
    /// What did so further down.
    Below,
}

/// What the ways to one place say together: for each of yes, in part, no and not known, what the first way said that says it.
/// Ways are only ever added.
#[derive(Clone, Default)]
pub(crate) struct Ways<'w, 'f> {
    yes: Option<Why<'w>>,
    /// What is from there, and what lies beside that is not.
    part: Option<(Why<'w>, Why<'w>)>,
    no: Option<Why<'w>>,
    open: Option<Why<'w>>,
    /// The no of a way on which a call that names no function may have done it, and that call.
    unless: Option<(Why<'w>, Rc<str>)>,
    /// The yes of a way that may not be one, as it comes through a call which may run another function.
    perhaps_yes: Option<Why<'w>>,
    /// The no of such a way.
    perhaps_no: Option<Why<'w>>,
    /// The yes of a way that hangs on a branch further down, which is not named yet.
    below: Option<Why<'w>>,
    /// What the ways hang on that take it from what their function is given.
    given: BTreeSet<Place<&'f str>>,
    /// Whether a no is of something that is there, and not of a list or a text in which nothing lies yet.
    solid: bool,
    /// What lies beside that of what the function is given and is not from there.
    beside: Option<Why<'w>>,
    /// Whether only one piece is read of what the function is given.
    picked: bool,
}

impl<'w, 'f> Ways<'w, 'f> {
    pub(crate) fn yes(why: impl Fn() -> String + 'w) -> Self {
        Self {
            yes: Why::new(why),
            ..Self::default()
        }
    }

    pub(crate) fn no(why: impl Fn() -> String + 'w) -> Self {
        Self {
            no: Why::new(why),
            solid: true,
            ..Self::default()
        }
    }

    /// A yes or a no, with what there is to say of it.
    pub(crate) fn told(holds: bool, why: impl Fn() -> String + 'w) -> Self {
        match holds {
            true => Self::yes(why),
            false => Self::no(why),
        }
    }

    /// A no with no more to say.
    pub(crate) fn nothing() -> Self {
        Self {
            solid: true,
            ..Self::empty()
        }
    }

    /// The no of a list, a map or a text in which nothing lies yet.
    pub(crate) fn empty() -> Self {
        Self {
            no: Some(Why(None)),
            ..Self::default()
        }
    }

    /// The ways of one piece of it: where something else lies beside what says yes, that piece may be it.
    pub(crate) fn one_piece(mut self, why: impl Fn() -> String + 'w) -> Self {
        if self.part.is_some() || self.beside.is_some() {
            return self.unsure(why);
        }
        self.picked |= self.hangs();
        self
    }

    /// Whether one piece alone is read of what the function is given.
    pub(crate) fn is_picked(&self) -> bool {
        self.picked
    }

    /// Whether what the function gives back is one piece of what it is given.
    pub(crate) fn takes_a_piece(&self) -> bool {
        self.picked || self.given.iter().any(|place| place.steps.read_a_piece())
    }

    pub(crate) fn open(why: impl Fn() -> String + 'w) -> Self {
        Self {
            open: Why::new(why),
            ..Self::default()
        }
    }

    /// A way that takes it from what the function is given as this place.
    pub(crate) fn given(place: Place<&'f str>) -> Self {
        Self {
            given: BTreeSet::from([place]),
            ..Self::default()
        }
    }

    /// Takes out what the ways hang on that their function is given.
    pub(crate) fn take_given(&mut self) -> BTreeSet<Place<&'f str>> {
        mem::take(&mut self.given)
    }

    /// The same, where whatever its function is given comes from nowhere that is asked about.
    pub(crate) fn unasked(mut self) -> Self {
        if !self.take_given().is_empty() {
            self.add(Self::nothing());
        }
        self
    }

    /// Adds what the function is given, in the place of that which the ways hung on.
    pub(crate) fn fill(&mut self, mut given: Self) {
        if let Some(beside) = self.beside.take() {
            given = given.settled();
            if let Some(yes) = given.yes.take() {
                given.part.get_or_insert((yes, beside.clone()));
            }
            if given.hangs() {
                given.beside.get_or_insert(beside);
            }
        }
        self.add(given);
    }

    /// Adds the ways of another, and tells whether one says what none said yet.
    pub(crate) fn add(&mut self, other: Self) -> bool {
        fn take<T>(mine: &mut Option<T>, theirs: Option<T>) -> bool {
            let new = mine.is_none() && theirs.is_some();
            if new {
                *mine = theirs;
            }
            new
        }
        let mut new = take(&mut self.yes, other.yes);
        new |= take(&mut self.part, other.part);
        new |= take(&mut self.no, other.no);
        new |= take(&mut self.open, other.open);
        new |= take(&mut self.unless, other.unless);
        new |= take(&mut self.perhaps_yes, other.perhaps_yes);
        new |= take(&mut self.perhaps_no, other.perhaps_no);
        new |= take(&mut self.below, other.below);
        new |= take(&mut self.beside, other.beside);
        for (mine, theirs) in [
            (&mut self.solid, other.solid),
            (&mut self.picked, other.picked),
        ] {
            new |= theirs && !*mine;
            *mine |= theirs;
        }
        let given = self.given.len();
        self.given.extend(other.given);
        new || self.given.len() > given
    }

    /// Whether some way says anything.
    pub(crate) fn says(&self) -> bool {
        self.may_hold() || self.lacks() || self.unless.is_some()
    }

    /// Why a part of what is made of it may be from elsewhere.
    fn elsewhere(&self) -> Option<Why<'w>> {
        let no = self.no.clone().filter(|_| self.solid);
        let part = self.part.as_ref().map(|(_, beside)| beside.clone());
        let given = || {
            self.hangs()
                .then(|| Why::new(|| "what its function is given".to_owned()))
                .flatten()
        };
        no.or_else(|| self.open.clone()).or(part).or_else(given)
    }

    /// The ways of what is made of both.
    pub(crate) fn beside(self, other: Self) -> Self {
        let (this, other) = (self.settled(), other.settled());
        this.beside_known(other)
    }

    fn beside_known(self, other: Self) -> Self {
        let (mine, theirs) = (self.elsewhere(), other.elsewhere());
        let empty = |one: &Self| one.no.is_some() && !one.solid;
        let part = |one: &Self, rest: &Option<Why<'w>>, other: &Self| {
            let part = one.part.clone().filter(|_| other.says());
            part.or_else(|| Some((one.yes.clone()?, rest.clone()?)))
        };
        let parts = part(&self, &theirs, &other).or_else(|| part(&other, &mine, &self));
        let yes = self
            .yes
            .clone()
            .filter(|_| other.yes.is_some() || empty(&other));
        let yes = yes.or_else(|| other.yes.clone().filter(|_| empty(&self)));
        let rest = |one: &Self| one.no.is_some() || one.open.is_some() || one.hangs();
        let (my_rest, their_rest) = (rest(&self), rest(&other));
        // What is from there on both sides is so together: only what is not there stands beside it.
        let fixed = |one: &Self| {
            let no = one.no.clone().filter(|_| one.solid);
            no.or_else(|| one.open.clone())
        };
        let beside = (self.beside.clone())
            .or(other.beside.clone())
            .or_else(|| fixed(&other).filter(|_| self.hangs()))
            .or_else(|| fixed(&self).filter(|_| other.hangs()));
        let no = self.no.zip(other.no);
        let mut given = BTreeSet::new();
        if their_rest {
            given.extend(self.given);
        }
        if my_rest {
            given.extend(other.given);
        }
        Self {
            yes,
            part: parts,
            no: no.map(|(one, other)| if one.0.is_some() { one } else { other }),
            open: self
                .open
                .filter(|_| their_rest)
                .or(other.open.filter(|_| my_rest)),
            unless: self.unless.or(other.unless),
            perhaps_yes: None,
            perhaps_no: None,
            below: None,
            beside,
            given,
            solid: self.solid || other.solid,
            picked: self.picked || other.picked,
        }
    }

    /// The ways of what is either of both or made of both: known only where the two agree.
    pub(crate) fn either(self, other: Self, why: impl Fn() -> String + 'w) -> Self {
        self.settled().either_known(other.settled(), why)
    }

    fn either_known(self, other: Self, why: impl Fn() -> String + 'w) -> Self {
        let holds = |one: &Self| one.yes.is_some() || one.part.is_some();
        let apart =
            (holds(&self) && other.no.is_some()) || (self.no.is_some() && holds(&other));
        let agree = holds(&self) && holds(&other);
        let open = self.open.or(other.open);
        Self {
            yes: self.yes.zip(other.yes).map(|(one, _)| one),
            part: self.part.or(other.part).filter(|_| agree),
            no: self.no.zip(other.no).map(|(one, _)| one),
            open: open.or_else(|| apart.then(|| Why::new(why)).flatten()),
            unless: self.unless.or(other.unless),
            perhaps_yes: None,
            perhaps_no: None,
            below: None,
            beside: self.beside.or(other.beside),
            given: self.given.into_iter().chain(other.given).collect(),
            solid: self.solid || other.solid,
            picked: self.picked || other.picked,
        }
    }

    /// The same ways through a call of which it is not known, as `call` tells, whether it runs what they lead to: none of
    /// them may be there.
    pub(crate) fn perhaps(self, call: impl Fn() -> String + 'w) -> Self {
        let call: Rc<dyn Fn() -> String + 'w> = Rc::new(call);
        let tell = |why: Why<'w>| {
            let call = Rc::clone(&call);
            Why(Some(Rc::new(move || match why.written() {
                why if why.is_empty() => call(),
                why => format!("{}, and there {why}", call()),
            })))
        };
        let untold = self.part.is_some()
            || self.unless.is_some()
            || self.beside.is_some()
            || self.hangs();
        Self {
            perhaps_yes: self.yes.or(self.perhaps_yes).map(tell),
            perhaps_no: self.no.or(self.perhaps_no).map(tell),
            below: self.below.map(tell),
            open: self
                .open
                .or_else(|| untold.then(|| Why(Some(Rc::clone(&call))))),
            ..Self::default()
        }
    }

    /// The same ways, where each that may not be there is not known.
    fn settled(mut self) -> Self {
        let perhaps = self.perhaps_yes.take().or(self.perhaps_no.take());
        self.open = self.open.or(perhaps);
        self
    }

    /// The same ways, where a no has one more reason.
    pub(crate) fn because(mut self, why: String) -> Self {
        let why: Rc<str> = why.into();
        let more = |no: Why<'w>| {
            let why = Rc::clone(&why);
            Why(Some(Rc::new(move || match no.written() {
                no if no.is_empty() => why.to_string(),
                no => format!("{no}; {why}"),
            })))
        };
        self.no = self.no.map(more);
        self.perhaps_no = self.perhaps_no.map(more);
        self.unless = self.unless.map(|(no, call)| (more(no), call));
        self
    }

    /// The same ways behind a call that names no function and may have done it: a yes is one all the same.
    pub(crate) fn unless(mut self, call: &Rc<str>) -> Self {
        if let Some(no) = self.no.take() {
            self.unless.get_or_insert_with(|| (no, Rc::clone(call)));
        }
        let perhaps = self.perhaps_no.take();
        self.open = self.open.or(perhaps);
        self
    }

    /// The same ways, each no not known for this reason.
    pub(crate) fn doubted(mut self, why: impl Fn() -> String + 'w) -> Self {
        let mut lacks = self.no.take().is_some();
        lacks |= self.unless.take().is_some();
        lacks |= self.perhaps_no.take().is_some();
        if lacks && self.open.is_none() {
            self.open = Why::new(why);
        }
        self
    }

    /// Whether some way hangs on what the function is given.
    pub(crate) fn hangs(&self) -> bool {
        !self.given.is_empty()
    }

    /// Whether some way says yes, or may once it is known what the function is given.
    pub(crate) fn may_hold(&self) -> bool {
        self.says_yes() || self.hangs()
    }

    /// Whether some way says yes by itself, of all or of a part, also one that may not be there.
    pub(crate) fn says_yes(&self) -> bool {
        self.yes.is_some() || self.part.is_some() || self.perhaps_yes.is_some()
    }

    /// Whether some way is not known.
    pub(crate) fn is_open(&self) -> bool {
        self.open.is_some()
    }

    /// Whether some way says no or not known, also one that may not be there.
    pub(crate) fn lacks(&self) -> bool {
        self.no.is_some() || self.open.is_some() || self.perhaps_no.is_some()
    }

    /// The same ways, each yes not known for this reason, and each that hangs on what the function is given.
    pub(crate) fn unsure(mut self, why: impl Fn() -> String + 'w) -> Self {
        let mut held = !self.take_given().is_empty();
        held |= self.yes.take().is_some();
        held |= self.part.take().is_some();
        held |= self.perhaps_yes.take().is_some();
        self.beside = None;
        if held && self.open.is_none() {
            self.open = Why::new(why);
        }
        self
    }

    /// The same ways behind what may turn the code aside, so that it does not come to what they lead to.
    pub(crate) fn turned_aside(mut self, by: &Aside) -> Self {
        let held = self.yes.take().or(self.perhaps_yes.take());
        self.below = self.below.or(held);
        self.named(by)
    }

    /// The same ways, where those that hang on a branch further down hang on this one.
    pub(crate) fn named(mut self, by: &Aside) -> Self {
        let Aside::At(by) = by else {
            return self;
        };
        let below = self.below.take().map(|why| {
            let by = Rc::clone(by);
            Why(Some(Rc::new(move || {
                let why = why.written();
                format!(
                    "{why}, and whether it comes to the place from there hangs on {by}"
                )
            })))
        });
        self.open = self.open.or(below);
        self
    }

    /// None of these ways known, for this reason.
    pub(crate) fn unsure_all(self, why: impl Fn() -> String + Clone + 'w) -> Self {
        self.unsure(why.clone()).doubted(why)
    }

    /// The same ways, each behind what happens before it.
    pub(crate) fn behind(self, here: impl Fn() -> String + 'w) -> Self {
        let here: Rc<dyn Fn() -> String + 'w> = Rc::new(here);
        let tell = |why: Why<'w>| {
            let here = Rc::clone(&here);
            Why(Some(Rc::new(move || match &why.0 {
                Some(next) => format!("{}, {}", here(), next()),
                None => here(),
            })))
        };
        Self {
            yes: self.yes.map(tell),
            part: self.part.map(|(yes, rest)| (tell(yes), tell(rest))),
            no: self.no.map(tell),
            open: self.open.map(tell),
            unless: self.unless,
            perhaps_yes: self.perhaps_yes.map(tell),
            perhaps_no: self.perhaps_no.map(tell),
            below: self.below.map(tell),
            beside: self.beside.map(tell),
            given: self.given,
            solid: self.solid,
            picked: self.picked,
        }
    }

    /// The same of a place that is meant where they fit: it is not known to be where only a way leads that may not be there.
    pub(crate) fn read_as_meant(mut self, asked: Asked) -> Fit {
        if self.yes.is_none() {
            if self.perhaps_yes.is_none() {
                // With or without that way, none is known that leads from where it is meant.
                self.no = self.no.or(self.perhaps_no.take());
            }
            self.open = self.open.or(self.perhaps_yes.take());
        }
        self.read(asked)
    }

    /// How the ways fit what is asked of them.
    pub(crate) fn read(self, asked: Asked) -> Fit {
        let Self {
            yes,
            part,
            no,
            open,
            unless,
            perhaps_yes,
            perhaps_no,
            ..
        } = self;
        // A way that may not be there leaves it open where it says what would settle it against the others, and bears them out
        // where it says the same.
        let (yes, no, open) = match asked {
            Asked::Every => (yes.or(perhaps_yes), no, open.or(perhaps_no)),
            Asked::Some | Asked::No => (yes, no.or(perhaps_no), open.or(perhaps_yes)),
        };
        let told = |why: Option<Why<'_>>| why.map(|why| why.written());
        let none = |no: Option<Why<'_>>| {
            told(no).map(|why| match why.is_empty() {
                true => "nothing that is asked for lies in it".to_owned(),
                false => why,
            })
        };
        let in_part = |part: Option<(Why<'_>, Why<'_>)>| {
            part.map(|(_, beside)| match beside.written() {
                beside if beside.is_empty() => {
                    "it is made of several things, and not all are".to_owned()
                }
                beside => format!("it is made of several things, and of one {beside}"),
            })
        };
        let unless = unless.map(|(no, call)| Unless {
            fits: asked == Asked::No,
            why: match no.written() {
                no if asked != Asked::No && !no.is_empty() => format!("{call}; {no}"),
                _ => call.to_string(),
            },
        });
        let fit = match asked {
            Asked::Every => Fit {
                yes: yes.is_some(),
                no: none(no),
                open: told(open).or_else(|| in_part(part)),
                unless,
            },
            Asked::Some if yes.is_some() => Fit::yes(),
            Asked::Some => match told(open).or_else(|| in_part(part)) {
                Some(why) => Fit::open(why),
                None => Fit {
                    // One way that hangs on a call may do it.
                    no: none(no).filter(|_| unless.is_none()),
                    unless,
                    ..Fit::default()
                },
            },
            Asked::No => Fit {
                yes: no.is_some(),
                no: told(yes).or_else(|| told(part.map(|(yes, _)| yes))),
                open: told(open),
                unless,
            },
        };
        match &fit {
            Fit {
                yes: false,
                no: None,
                open: None,
                unless: None,
            } => Fit::open("no way to it is seen".to_owned()),
            _ => fit,
        }
    }
}
