//! What has run before a place.

use crate::{
    facts::{
        Call,
        End,
        Makes,
        Value,
    },
    names::short,
    program::{
        Program,
        Spot,
    },
    truth::Truth,
};
use std::collections::BTreeSet;

/// How many callers up a way is followed.
const FAR: usize = 6;

/// Who runs one of some functions, and who does so each time.
pub(crate) struct Order<'p, 'f> {
    program: &'p Program<'f>,
    /// The functions asked about.
    of: BTreeSet<&'f str>,
    /// The bodies that may run one of them, themselves or through others.
    may: BTreeSet<usize>,
    /// Those that have run one whenever they come back.
    always: BTreeSet<usize>,
    /// Whether one of them, or one that may run it, is handed on as a value.
    handed: bool,
}

impl<'p, 'f> Order<'p, 'f> {
    pub(crate) fn new(program: &'p Program<'f>, of: BTreeSet<&'f str>) -> Self {
        let mut order = Self {
            program,
            handed: false,
            may: BTreeSet::new(),
            always: BTreeSet::new(),
            of,
        };
        order.spread();
        // One that runs another may turn out to run it always once that one does, until nothing is new.
        loop {
            let new: Vec<_> = order
                .may
                .iter()
                .copied()
                .filter(|body| !order.always.contains(body) && order.each_time(*body))
                .collect();
            if new.is_empty() {
                break order;
            }
            order.always.extend(new);
        }
    }

    /// Finds who may run one of them.
    fn spread(&mut self) {
        let program = self.program;
        let mut todo: Vec<&str> = self.of.iter().copied().collect();
        let mut seen: BTreeSet<&str> = todo.iter().copied().collect();
        while let Some(path) = todo.pop() {
            let traits: Vec<&str> = program
                .bodies_of(path)
                .iter()
                .filter_map(|one| program.bodies[*one].facts.implements.as_deref())
                .collect();
            let through = traits.iter().flat_map(|of| program.callers(of));
            let through = through
                .filter(|spot| program.call(**spot).is_some_and(|call| call.dynamic));
            let handed: Vec<&Spot> = traits
                .iter()
                .copied()
                .chain([path])
                .flat_map(|path| program.handed(path))
                .collect();
            let made = program
                .bodies_of(path)
                .iter()
                .filter(|one| program.bodies[**one].is_closure())
                .filter_map(|one| program.maker(*one));
            self.handed |= !handed.is_empty();
            let by: BTreeSet<usize> = program
                .callers(path)
                .iter()
                .chain(handed)
                .chain(through)
                .copied()
                .chain(made)
                .map(|spot| spot.body)
                .collect();
            self.may.extend(&by);
            for body in by {
                let code = &program.bodies[body];
                self.handed |= code.is_closure();
                if seen.insert(&code.facts.path) {
                    todo.push(&code.facts.path);
                }
            }
        }
    }

    /// Whether each way through a body runs one of them, as far as that is known yet.
    fn each_time(&self, body: usize) -> bool {
        let code = &self.program.bodies[body];
        let free = code.reached(&[0], &self.runs(body));
        let mut ends = code
            .blocks()
            .iter()
            .zip(free)
            .filter(|(block, _)| matches!(block.end, End::Return {}));
        let mut any = false;
        ends.all(|(_, free)| {
            any = true;
            !free
        }) && any
    }

    /// The blocks of a body behind which one of them has run for sure.
    fn runs(&self, body: usize) -> BTreeSet<usize> {
        let calls = self.program.bodies[body].calls();
        calls
            .filter(|(_, call)| self.does_run(body, call))
            .map(|(block, _)| block)
            .collect()
    }

    fn does_run(&self, body: usize, call: &Call) -> bool {
        let known = || self.program.body(body, &call.real);
        self.is_one(call)
            || (!call.dynamic && known().is_some_and(|one| self.always.contains(&one)))
    }

    /// Whether the call is of one of them.
    pub(crate) fn is_one(&self, call: &Call) -> bool {
        self.of.contains(call.to.as_str()) || self.of.contains(call.real.as_str())
    }

    /// How a call may run one of them without saying so.
    fn may_run(&self, body: usize, call: &Call) -> Option<String> {
        let program = self.program;
        let name = short(&call.real);
        let may = |path: &str| {
            self.of.contains(path)
                || program
                    .bodies_of(path)
                    .iter()
                    .any(|one| self.may.contains(one))
        };
        if call.to.is_empty() {
            return self
                .handed
                .then(|| "a function that was handed on runs there".to_owned());
        }
        if may(&call.real) {
            return Some(format!("{name} runs it in some cases"));
        }
        let behind_trait = program.implementing(&call.to).iter().any(|one| {
            self.may.contains(one)
                || self.of.contains(program.bodies[*one].facts.path.as_str())
        });
        if call.dynamic && behind_trait {
            return Some(format!(
                "{name} is a trait's function, and one type's runs it"
            ));
        }
        let closure = |local: usize| {
            program.bodies[body].writes().any(|(_, _, write)| {
                write.to.local == local
                    && matches!(&write.makes, Makes::Closure(path) if may(path))
            })
        };
        let given = call.args.iter().any(|arg| match arg {
            Value::Function(path) => may(path),
            Value::Place(place) => closure(place.local),
            Value::Fixed(_) | Value::Untold => false,
        });
        given.then(|| format!("{name} is handed a function that runs it"))
    }

    /// Whether one of them has run on every way to `spot`, in its function or in each of its callers.
    pub(crate) fn after(&self, spot: Spot) -> Truth {
        self.after_up(spot, FAR)
    }

    fn after_up(&self, spot: Spot, far: usize) -> Truth {
        let here = self.after_here(spot);
        let program = self.program;
        let code = &program.bodies[spot.body];
        let name = short(&code.facts.path);
        if here == Truth::Holds {
            return here;
        }
        if far == 0 {
            return here.or(Truth::unknown(format!("the way to {name} is too long")));
        }
        if code.is_closure() {
            let Some(maker) = program.maker(spot.body) else {
                return here.or(Truth::unknown("where its closure is made is not told"));
            };
            let around = self.after_up(maker, far - 1);
            let code = &program.bodies[maker.body];
            let later = code.calls().any(|(_, call)| {
                self.does_run(maker.body, call)
                    || self.may_run(maker.body, call).is_some()
            });
            return here.or(if later {
                around.unless_told(|| Some("its closure may run later".to_owned()))
            } else {
                around
            });
        }
        let path = &code.facts.path;
        let mut up = None;
        for caller in program.callers(path) {
            let one = match self.after_up(*caller, far - 1) {
                Truth::DoesNotHold(why) if why.is_empty() => Truth::DoesNotHold(format!(
                    "not where {name} is called, {}",
                    program.told(*caller)
                )),
                told => told,
            };
            up = Some(up.map_or(one.clone(), |up: Truth| up.and(one)));
        }
        if !program.handed(path).is_empty() || code.facts.implements.is_some() {
            let open =
                Truth::unknown(format!("{name} is also run where no call names it"));
            up = Some(up.map_or(open.clone(), |up| up.and(open)));
        }
        up.map_or(here.clone(), |up| here.or(up))
    }

    fn after_here(&self, spot: Spot) -> Truth {
        let code = &self.program.bodies[spot.body];
        let runs = self.runs(spot.body);
        if !code.reached(&[0], &runs)[spot.block] {
            return Truth::Holds;
        }
        let open = code.calls().find_map(|(block, call)| {
            if runs.contains(&block) || !code.behind(block)[spot.block] {
                return None;
            }
            let how = self.may_run(spot.body, call)?;
            Some(format!("{how}, line {}", call.line))
        });
        open.map_or(Truth::NO, Truth::NotKnown)
    }

    /// Whether one of them may have run before `spot` in the same function.
    pub(crate) fn maybe_after(&self, spot: Spot) -> Truth {
        let code = &self.program.bodies[spot.body];
        let before = |block: usize| code.behind(block)[spot.block];
        if self.runs(spot.body).into_iter().any(before) {
            return Truth::Holds;
        }
        self.after_here(spot)
    }
}
