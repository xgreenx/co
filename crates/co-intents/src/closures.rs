//! Where closures run, and where the way goes on that leads up out of a body.

use crate::{
    above::Up,
    facts::{
        Kind,
        Makes,
    },
    names::{
        Hands,
        short,
    },
    order::Order,
    program::{
        By,
        Program,
        Spot,
    },
};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
};

/// Where a closure runs.
#[derive(Default)]
pub(crate) struct Ran {
    /// The calls that run it.
    pub(crate) places: BTreeSet<Spot>,
    /// Whether it is kept in an iterator on its way there.
    lazy: bool,
    /// Whether one of them runs it for each thing in a list.
    pub(crate) many: bool,
    /// Why it may run elsewhere.
    open: Option<String>,
}

impl Ran {
    /// Takes in what one use does with the closure at `line`; the local that holds it next, if any.
    fn takes(&mut self, goes: Goes, spot: Spot, line: &str) -> Option<usize> {
        match goes {
            Goes::Runs { many } => {
                self.places.insert(spot);
                self.many |= many;
                None
            }
            Goes::On { to, lazy } => {
                self.lazy |= lazy;
                Some(to)
            }
            Goes::Away(why) => {
                self.open
                    .get_or_insert_with(|| format!("the closure at {line} {why}"));
                None
            }
        }
    }
}

impl<'f> Program<'f> {
    /// Where the closure with this body runs, as far as the function that makes it tells.
    pub(crate) fn ran(&self, closure: usize) -> &Ran {
        self.bodies[closure].ran_by(|| self.all_ran(closure))
    }

    fn all_ran(&self, closure: usize) -> Ran {
        let mut ran = Ran::default();
        let Some(made) = self.maker(closure) else {
            ran.open = Some("where its closure is made is not told".to_owned());
            return ran;
        };
        let Some(write) = self.write(made) else {
            return ran;
        };
        let code = &self.bodies[made.body];
        let line = self.told(made);
        if !write.to.steps.is_empty() {
            ran.open = Some(format!("the closure at {line} is kept in a value"));
            return ran;
        }
        let mut seen = BTreeSet::new();
        let mut todo = vec![write.to.local];
        while let Some(local) = todo.pop() {
            if !seen.insert(local) {
                continue;
            }
            if local == 0 {
                ran.open.get_or_insert_with(|| {
                    format!(
                        "the closure at {line} is handed back, and runs later or never"
                    )
                });
                continue;
            }
            for used in code.uses(local) {
                let spot = Spot {
                    body: made.body,
                    block: used.block,
                    at: used.at,
                };
                let goes = self.goes(closure, spot, used.by);
                todo.extend(ran.takes(goes, spot, &line));
            }
        }
        ran
    }

    /// What one use does with this closure, or with an iterator that holds it.
    fn goes(&self, closure: usize, spot: Spot, by: By) -> Goes {
        let code = &self.bodies[spot.body];
        match by {
            By::Arg(_) => {
                let Some(call) = self.call(spot) else {
                    return Goes::Away("is handed on".to_owned());
                };
                // It is called by its name there.
                let itself =
                    !call.dynamic && call.real == self.bodies[closure].facts.path;
                match Hands::of(call) {
                    _ if itself => Goes::Runs { many: false },
                    Hands::Runs | Hands::MayRun => Goes::Runs { many: false },
                    Hands::RunsEach => Goes::Runs { many: true },
                    Hands::Keeps if call.result.steps.is_empty() => Goes::On {
                        to: call.result.local,
                        lazy: true,
                    },
                    Hands::Keeps | Hands::Untold => Goes::Away(format!(
                        "is handed to {}, which may run it later or never",
                        short(call.to)
                    )),
                }
            }
            By::Value(_) => match &code.blocks()[spot.block].writes[spot.at] {
                write
                    if matches!(write.makes, Makes::Same | Makes::Borrow)
                        && write.to.steps.is_empty() =>
                {
                    Goes::On {
                        to: write.to.local,
                        lazy: false,
                    }
                }
                _ => Goes::Away("is kept in a value".to_owned()),
            },
            By::Switch => Goes::Away("is kept in a value".to_owned()),
        }
    }
}

enum Goes {
    /// It runs there.
    Runs { many: bool },
    /// It lies in this local then.
    On { to: usize, lazy: bool },
    /// Nothing tells where it runs.
    Away(String),
}

/// Who runs each body, for all that one check asks.
pub(crate) struct Runners<'p, 'f> {
    program: &'p Program<'f>,
    /// The steps that the check asks for.
    asked: RefCell<Vec<Rc<Order<'p, 'f>>>>,
}

impl<'p, 'f> Runners<'p, 'f> {
    pub(crate) fn new(program: &'p Program<'f>) -> Self {
        Self {
            program,
            asked: RefCell::default(),
        }
    }

    pub(crate) fn ask(&self, order: &Rc<Order<'p, 'f>>) {
        self.asked.borrow_mut().push(Rc::clone(order));
    }

    /// Where a body runs.
    pub(crate) fn running(&self, body: usize) -> Rc<Up> {
        match self.program.bodies[body].facts.kind {
            Kind::Closure => {}
            Kind::Async => return self.program.waits_for(body),
            Kind::Function | Kind::Constant => return self.standing(body),
        }
        let ran = self.program.ran(body);
        let made = self.program.maker(body);
        if ran.lazy
            && let Some(made) = made
            && let Some(why) = ran.places.iter().find_map(|end| self.between(made, *end))
        {
            return Rc::new(Up {
                open: Some(why),
                ..Up::default()
            });
        }
        Rc::new(Up {
            places: ran.places.clone(),
            open: ran.open.clone(),
            each: ran.many,
            ..Up::default()
        })
    }

    /// The same for what asks how often it runs: async code as often as its future is made, whoever waits for it.
    pub(crate) fn repeating(&self, body: usize) -> Rc<Up> {
        match self.program.bodies[body].facts.kind {
            Kind::Async => self.standing(body),
            Kind::Function | Kind::Closure | Kind::Constant => self.running(body),
        }
    }

    /// Where a body stands: a closure where it is made, whoever runs it.
    pub(crate) fn standing(&self, body: usize) -> Rc<Up> {
        let program = self.program;
        if program.bodies[body].is_closure() {
            let made = program.maker(body);
            let open = made.is_none();
            return Rc::new(Up {
                places: made.into_iter().collect(),
                open: open.then(|| "where its closure is made is not told".to_owned()),
                ..Up::default()
            });
        }
        let (runs, open) = program.runs_of(body);
        Rc::new(Up {
            places: runs.sure.clone(),
            perhaps: runs.perhaps.clone(),
            open: open.cloned(),
            ..Up::default()
        })
    }

    /// Where a body runs in the function that it is written in.
    pub(crate) fn within(&self, body: usize) -> Rc<Up> {
        let program = self.program;
        match program.bodies[body].is_closure() && program.caller_of(body).is_none() {
            true => self.running(body),
            false => Rc::default(),
        }
    }

    /// Why the order is not known of a closure that an iterator keeps from `made` to `end`: a step that the check asks for
    /// stands between.
    fn between(&self, made: Spot, end: Spot) -> Option<String> {
        if made.block == end.block {
            return None;
        }
        let code = &self.program.bodies[made.body];
        let (behind, leading) = (code.behind(made.block), code.leading_to(end.block));
        let asked = self.asked.borrow();
        let mut steps = asked.iter().flat_map(|order| order.blocks(made.body));
        let step = steps.find(|block| {
            *block != made.block
                && *block != end.block
                && behind[*block]
                && leading[*block]
        })?;
        let step = code.end_of(made.body, step);
        Some(format!(
            "the closure at {} runs where its iterator is used up, {}, and a step of the check stands before that, {}",
            self.program.told(made),
            self.program.told(end),
            self.program.told(step)
        ))
    }
}
