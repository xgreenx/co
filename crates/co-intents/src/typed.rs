//! Whether what a call is given has a type. A type that is a parameter of the function around is that of each of its callers.

use crate::{
    bound::Left,
    facts::TypeOf,
    names::{
        short,
        unmarked,
    },
    program::{
        Program,
        Spot,
    },
    truth::Ways,
};
use std::{
    collections::{
        BTreeSet,
        HashSet,
    },
    rc::Rc,
};

/// The types that are asked about.
pub(crate) struct Typed<'p, 'f> {
    program: &'p Program<'f>,
    wanted: BTreeSet<&'f str>,
    bound: Rc<Left>,
}

impl<'p, 'f> Typed<'p, 'f> {
    pub(crate) fn new(
        program: &'p Program<'f>,
        wanted: BTreeSet<&'f str>,
        bound: Rc<Left>,
    ) -> Self {
        Self {
            program,
            wanted,
            bound,
        }
    }

    /// Takes in the types of another: each way may have one of either.
    pub(crate) fn join(&mut self, other: Self) {
        self.wanted.extend(other.wanted);
    }

    /// Whether `of`, the type of what the call at `spot` is given, is one of them, for each that may run the code there.
    pub(crate) fn of(&self, spot: Spot, of: TypeOf<&'f str>) -> Ways<'p, 'f> {
        let program = self.program;
        let mut all = Ways::default();
        let (mut todo, mut seen) = (vec![(spot, of)], HashSet::new());
        while let Some((at, of)) = todo.pop() {
            self.bound.take(1);
            if self.bound.is_over() {
                all.add(Ways::open(|| Left::WHY.to_owned()));
                break;
            }
            let whence = move || match at == spot {
                true => String::new(),
                false => format!(" by the call at {}", program.told(at)),
            };
            match of {
                TypeOf::Named(path) => {
                    let holds = self.wanted.contains(path);
                    all.add(Ways::told(holds, move || {
                        format!("it is a `{}`{}", unmarked(path), whence())
                    }));
                }
                TypeOf::Dynamic => {
                    all.add(Ways::open(move || {
                        format!(
                            "its type is behind `dyn`{}, so only the running program knows it",
                            whence()
                        )
                    }));
                }
                TypeOf::Untold => {
                    all.add(Ways::open(move || {
                        format!("the facts do not tell its type{}", whence())
                    }));
                }
                TypeOf::Parameter(number) => {
                    if seen.insert((at.body, number)) {
                        todo.extend(self.callers(at.body, number, &mut all));
                    }
                }
            }
        }
        all
    }

    /// What each that runs `body` has it run for as its parameter `number`. What is not known of them goes into `all`.
    fn callers(
        &self,
        body: usize,
        number: usize,
        all: &mut Ways<'p, 'f>,
    ) -> Vec<(Spot, TypeOf<&'f str>)> {
        let program = self.program;
        let code = &program.bodies[body];
        let path = code.facts.path;
        let (callers, unseen) = program.runs_of(body);
        if let Some(why) = unseen {
            all.add(Ways::open(move || {
                format!("its type is that of each caller, and {why}")
            }));
        } else if callers.is_empty() {
            all.add(Ways::open(move || {
                format!(
                    "its type is that of each caller, and nothing here calls {}",
                    short(path)
                )
            }));
        }
        if let Some(caller) = callers.perhaps.first().copied() {
            all.add(Ways::open(move || program.by_trait(caller, body)));
        }
        let sure = callers.sure.iter().map(|caller| {
            let of = match program.call(*caller) {
                _ if code.is_closure() => TypeOf::Parameter(number),
                Some(call) => {
                    let of = call.made_for.get(number).copied();
                    of.unwrap_or(TypeOf::Untold)
                }
                None => TypeOf::Untold,
            };
            (*caller, of)
        });
        sure.collect()
    }
}
