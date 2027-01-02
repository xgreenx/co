//! What is put into a local by a borrow or a pointer that leads there, such as by `lent.path = other` or `lent.push(other)`.

use crate::{
    facts::{
        End,
        Local,
        Makes,
        Step,
        Value,
    },
    program::Code,
};
use std::{
    collections::BTreeSet,
    iter,
    mem,
};

/// What is put into the locals of a body so.
#[derive(Default)]
pub(crate) struct Put {
    at: Vec<Through>,
    /// Those of `at` that are writes.
    written: Marks,
    /// Those that are calls which are given what something may be changed by, and then the others.
    changes: Marks,
    looks: Marks,
    /// Which of `at` put something into each local; none where nothing is put so.
    into: Vec<Marks>,
}

/// What is put somewhere at one place.
#[derive(Clone, Copy)]
pub(crate) enum Puts {
    /// What is made at this block and this place there.
    Made(usize, usize),
    /// What the call at the end of this block is given beside this argument.
    Given(usize, usize),
}

/// One place at which something is put where a local leads to.
struct Through {
    local: usize,
    block: usize,
    by: Way,
}

#[derive(Clone, Copy)]
enum Way {
    /// The write at this place of the block, or the answer of the call behind them all.
    Written(usize),
    /// The call, by this argument, which may be one to change something by.
    Lent { arg: usize, changes: bool },
}

/// Some of the places at which something is put, a bit for each.
#[derive(Clone, Default)]
pub(crate) struct Marks(Vec<u64>);

impl Marks {
    fn put(&mut self, at: usize) {
        let word = at / 64;
        if self.0.len() <= word {
            self.0.resize(word + 1, 0);
        }
        self.0[word] |= 1 << (at % 64);
    }

    /// Takes in all of `other`, and answers whether one of them is new.
    fn add(&mut self, other: &Self) -> bool {
        if self.0.len() < other.0.len() {
            self.0.resize(other.0.len(), 0);
        }
        let mut new = 0;
        for (word, more) in self.0.iter_mut().zip(&other.0) {
            new |= more & !*word;
            *word |= more;
        }
        new != 0
    }

    /// Those that are in `other` too.
    fn both(&self, other: &Self) -> Self {
        let words = self.0.iter().zip(&other.0);
        Self(words.map(|(one, two)| one & two).collect())
    }

    fn is_empty(&self) -> bool {
        self.0.iter().all(|word| *word == 0)
    }

    /// Takes in all of `other`, and goes through those that are new: all of them are to be asked for.
    fn take_each(&mut self, other: &Self) -> impl Iterator<Item = usize> {
        if self.0.len() < other.0.len() {
            self.0.resize(other.0.len(), 0);
        }
        let words = self.0.iter_mut().zip(&other.0).enumerate();
        words.flat_map(|(at, (word, more))| {
            let new = more & !*word;
            *word |= more;
            bits(at, new)
        })
    }
}

/// The numbers that the bits of one word stand for.
fn bits(at: usize, mut left: u64) -> impl Iterator<Item = usize> {
    iter::from_fn(move || {
        let bit = left.trailing_zeros();
        left &= left.checked_sub(1)?;
        Some(at * 64 + bit as usize)
    })
}

impl<'f> Code<'f> {
    /// What is put into a local and is not among `seen` yet, which takes it in.
    pub(crate) fn put_into(
        &self,
        local: usize,
        seen: &mut Marks,
    ) -> impl Iterator<Item = Puts> {
        let put = self.all_put();
        let marks = put.into.get(local);
        let new = marks.map(|marks| seen.take_each(marks));
        new.into_iter().flatten().map(|at| {
            let one = &put.at[at];
            match one.by {
                Way::Written(at) => Puts::Made(one.block, at),
                Way::Lent { arg, .. } => Puts::Given(one.block, arg),
            }
        })
    }

    /// The locals other than `lender` into which what is used at a place may be put there; `arg` is the argument that it is.
    pub(crate) fn puts_at(
        &self,
        (block, at): (usize, usize),
        arg: Option<usize>,
        lender: Option<usize>,
    ) -> Vec<usize> {
        let put = self.all_put();
        let mut there = Marks::default();
        for (number, one) in put.at.iter().enumerate() {
            let is_there = match (one.by, arg) {
                (Way::Written(by), None) => by == at,
                (Way::Lent { arg: by, .. }, Some(arg)) => by != arg,
                (Way::Written(_), Some(_)) | (Way::Lent { .. }, None) => false,
            };
            if one.block == block && is_there {
                there.put(number);
            }
        }
        let all = put.into.iter().enumerate();
        let all = all.filter(|(local, marks)| {
            Some(*local) != lender && !marks.both(&there).is_empty()
        });
        all.map(|(local, _)| local).collect()
    }

    /// What a call is given beside one argument.
    pub(crate) fn beside(
        &self,
        block: usize,
        by: usize,
    ) -> impl Iterator<Item = &Value<&'f str>> {
        let args = self.args_of(block).iter().enumerate();
        args.filter_map(move |(arg, value)| (arg != by).then_some(value))
    }

    pub(crate) fn args_of(&self, block: usize) -> &[Value<&'f str>] {
        match &self.blocks()[block].end {
            End::Call(call) => &call.args,
            End::Switch { .. }
            | End::Drop { .. }
            | End::Go(_)
            | End::Return
            | End::Dead => &[],
        }
    }

    /// The values that may lie in what is made at a place.
    fn given_by(&self, block: usize, at: usize) -> &[Value<&'f str>] {
        let Some(write) = self.blocks()[block].writes.get(at) else {
            return self.args_of(block);
        };
        match write.makes {
            Makes::Same
            | Makes::Borrow
            | Makes::Made(_)
            | Makes::Closure(_)
            | Makes::Tuple
            | Makes::Untold => &write.of,
            Makes::VariantOf(_)
            | Makes::Compared { .. }
            | Makes::Not
            | Makes::Computed => &[],
        }
    }

    /// All that is put so. Each local takes over the marks of those that lead to it, until none has a new one: what is put
    /// somewhere may lead further itself.
    pub(crate) fn find_put(&self) -> Put {
        let mut put = Put {
            at: self.puts_through(),
            ..Put::default()
        };
        if put.at.is_empty() {
            return put;
        }
        let mut into = vec![Marks::default(); self.locals().len()];
        for (number, one) in put.at.iter().enumerate() {
            into[one.local].put(number);
            match one.by {
                Way::Written(_) => &mut put.written,
                Way::Lent { changes: true, .. } => &mut put.changes,
                Way::Lent { changes: false, .. } => &mut put.looks,
            }
            .put(number);
        }
        // Where the marks of each local go, and for which of them that is known.
        let mut to: Vec<Option<(BTreeSet<usize>, Marks)>> = vec![None; into.len()];
        let mut todo: BTreeSet<usize> = put.at.iter().map(|one| one.local).collect();
        while let Some(local) = todo.pop_last() {
            let of = &self.locals()[local];
            if !of.may_change && !of.holds {
                continue;
            }
            let (to, known) = to[local].get_or_insert_with(|| {
                let given = self.given_at(local).iter();
                let given = given.flat_map(|(block, at)| self.given_by(*block, *at));
                let to = given.filter_map(Value::place).map(|place| place.local);
                (to.collect(), Marks::default())
            });
            let marks = mem::take(&mut into[local]);
            for number in known.take_each(&put.taken(&marks, of)) {
                let one = &put.at[number];
                match one.by {
                    Way::Written(at) => {
                        let values = self.given_by(one.block, at).iter();
                        to.extend(
                            values.filter_map(Value::place).map(|place| place.local),
                        );
                    }
                    Way::Lent { arg, .. } => {
                        let values = self.beside(one.block, arg);
                        to.extend(
                            values.filter_map(Value::place).map(|place| place.local),
                        );
                    }
                }
            }
            for to in to.iter().filter(|to| **to != local) {
                if into[*to].add(&marks) {
                    todo.insert(*to);
                }
            }
            into[local] = marks;
        }
        let all = into.iter().zip(self.locals());
        let all = all.map(|(marks, of)| put.taken(marks, of));
        put.into = all
            .map(|marks| match marks.is_empty() {
                true => Marks::default(),
                false => marks,
            })
            .collect();
        put
    }

    fn puts_through(&self) -> Vec<Through> {
        let mut all = Vec::new();
        // Where no local can take in what a call only looks at, no such call counts.
        let looks = self.locals().iter().any(|of| of.holds && of.lends);
        for (block, at, write) in self.writes() {
            if write.to.steps.contains(&Step::Behind) && may_lie(&write.of) {
                all.push(Through {
                    local: write.to.local,
                    block,
                    by: Way::Written(at),
                });
            }
        }
        for (block, call) in self.calls() {
            if call.result.steps.contains(&Step::Behind) {
                all.push(Through {
                    local: call.result.local,
                    block,
                    by: Way::Written(self.blocks()[block].writes.len()),
                });
            }
            if call.args.len() < 2 || !may_lie(&call.args) {
                continue;
            }
            for (arg, value) in call.args.iter().enumerate() {
                let Value::Place(place) = value else {
                    continue;
                };
                let of = &self.locals()[place.local];
                let changes = of.may_change || of.lends;
                if changes || of.holds && looks {
                    all.push(Through {
                        local: place.local,
                        block,
                        by: Way::Lent { arg, changes },
                    });
                }
            }
        }
        all
    }
}

impl Put {
    /// Those of `marks` that put something into such a local, which they lead to.
    fn taken(&self, marks: &Marks, of: &Local<&str>) -> Marks {
        let mut by = self.written.clone();
        if of.holds {
            by.add(&self.changes);
        }
        if of.holds && of.lends {
            by.add(&self.looks);
        }
        marks.both(&by)
    }
}

/// Whether one of these is more than a fixed value.
fn may_lie(values: &[Value<&str>]) -> bool {
    let mut values = values.iter();
    values.any(|value| !matches!(value, Value::Fixed(_) | Value::Named(_)))
}
