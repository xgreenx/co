//! Whether a place runs in a loop, and whether each round of that loop comes to it.
//!
//! A function may miss a place only where it answers with a failure, as by a `?`. What comes of that is told by who calls
//! it: a failure that ends the loop leaves no round without the place, and one that is passed over does.

use crate::{
    above::{
        Along,
        GoesOn,
    },
    cases::{
        Case,
        Edge,
    },
    facts::{
        Block,
        End,
        Kind,
    },
    names::Hands,
    order::Said,
    program::{
        Code,
        Program,
        Spot,
    },
    truth::{
        Aside,
        Ways,
    },
};
use std::{
    collections::{
        BTreeMap,
        BTreeSet,
        VecDeque,
    },
    mem,
    rc::Rc,
};

/// The cases of an answer that is no failure.
const GOOD: [&str; 2] = ["Ok", "Some"];
/// How many ways to a block that differ in what the function answers are told apart.
const MOST: usize = 64;

/// The ways that the code does not take behind a call, from which block to which.
type Shut = BTreeSet<(usize, usize)>;

/// Whether a place stands in a loop, or runs in one.
pub(crate) struct Loops<'p, 'f>(pub(crate) &'p Program<'f>);

/// How a block stands to the loops of its body.
enum Round {
    /// It runs once.
    Once,
    /// Each round of one of them comes to it, and to the place behind it.
    Each,
    /// This may turn each of them aside.
    Past(Turn),
}

/// Where the code may be turned aside.
#[derive(Clone, Copy)]
enum Turn {
    /// By the branch at the end of this block.
    At(usize),
    /// Further down.
    Below,
}

/// The ways through a body that do not come to a place: what turned them aside.
#[derive(Default)]
struct Missed {
    /// Those that answer with a failure.
    failing: Option<Turn>,
    /// The others.
    other: Option<Turn>,
}

/// A way through a body up to the start of a block.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Way<'f> {
    block: usize,
    /// Whether it has run the call, whose function failed and did not come to the place.
    behind: bool,
    /// What the function answers by now.
    said: Said<'f>,
}

impl<'f> Loops<'_, 'f> {
    fn code(&self, spot: Spot) -> &Code<'f> {
        &self.0.bodies[spot.body]
    }

    /// Whether a list runs the body of a spot, a closure, for each thing in it.
    fn is_each(&self, spot: Spot) -> bool {
        self.code(spot).facts.kind == Kind::Closure && self.0.ran(spot.body).many
    }

    /// The loop that stands around a place in the function which it is written in, closures included: where it repeats.
    fn around(&self, spot: Spot) -> Option<Spot> {
        let mut seen = BTreeSet::new();
        let mut todo = vec![spot];
        while let Some(spot) = todo.pop() {
            if self.is_each(spot) || self.code(spot).repeats(spot.block) {
                return Some(spot);
            }
            if !seen.insert(spot.body) {
                continue;
            }
            match self.code(spot).facts.kind {
                Kind::Closure => todo.extend(&self.0.ran(spot.body).places),
                Kind::Async => todo.extend(self.0.maker(spot.body)),
                Kind::Function | Kind::Constant => {}
            }
        }
        None
    }

    /// The ways that the code takes only where the call at a spot answered with no failure.
    fn good(&self, spot: Spot) -> Shut {
        let code = self.code(spot);
        let good = GOOD.into_iter().map(|case| -> Shut {
            let case = Case(vec![case.to_owned()]);
            let decided = code.decided(self.0, spot.body, spot.block, &case);
            let good = decided.edges.into_iter();
            good.filter(|(_, edge)| *edge == Edge::Right)
                .map(|(way, _)| way)
                .collect()
        });
        // An answer has one of these cases and not the other.
        good.into_iter()
            .find(|good| !good.is_empty())
            .unwrap_or_default()
    }

    /// How the ways go on above the function of a spot, where `shut` are those that it does not take once it has failed.
    fn goes_on(&self, spot: Spot, shut: Option<&Shut>) -> GoesOn {
        let missed = self.missed(spot, shut);
        let aside = |turn| self.aside(spot.body, turn);
        // What a library does with the failure of a closure is not told.
        let is_closure = self.code(spot).facts.kind == Kind::Closure;
        let (failing, other) = match (missed.failing, missed.other) {
            (failing, other) if is_closure => (None, other.or(failing)),
            (_, other @ Some(_)) => (None, other),
            (failing, None) => (failing, None),
        };
        GoesOn {
            free: failing.is_none() && other.is_none(),
            past: other.map(aside),
            failing: failing.map(aside),
            ..GoesOn::default()
        }
    }

    /// What may keep a call from what it leads to: a function of the language may not run the closure that it is handed.
    fn holds_back(&self, spot: Spot) -> Option<Aside> {
        let call = self.0.call(spot)?;
        (Hands::of(call) == Hands::MayRun).then(|| {
            let at = self.0.told(spot);
            Aside::At(format!("the call at {at}, which may not run its closure").into())
        })
    }

    fn aside(&self, body: usize, turn: Turn) -> Aside {
        match turn {
            Turn::At(block) => {
                let at = self.0.told_branch(body, block);
                Aside::At(format!("the branch at {at}").into())
            }
            Turn::Below => Aside::Below,
        }
    }

    /// How a spot stands to the loops of its body.
    fn round(&self, spot: Spot, shut: Option<&Shut>) -> Round {
        let (code, block) = (self.code(spot), spot.block);
        let behind = code.behind(block);
        if !behind[block] {
            return Round::Once;
        }
        let mut past = None;
        for lap in code.laps(&behind) {
            if !lap.within[block] {
                continue;
            }
            let branch = lap.turned_aside(block).map(Turn::At);
            let fails = || shut.is_some_and(|shut| lap.comes_back(block, shut));
            match branch.or_else(|| fails().then_some(Turn::Below)) {
                Some(turn) => past = past.or(Some(turn)),
                None => return Round::Each,
            }
        }
        past.map_or(Round::Each, Round::Past)
    }

    /// The ways through the function of a spot that answer and did not come to the place. One that ends the program is none.
    fn missed(&self, spot: Spot, shut: Option<&Shut>) -> Missed {
        let code = self.code(spot);
        let mut missed = Missed::default();
        let at_call = BTreeSet::from([spot.block]);
        let without = code.reached(&[0], &at_call).into_iter();
        let mut without = without.zip(code.blocks());
        let answers =
            |(reached, one): (bool, &Block<_>)| reached && matches!(one.end, End::Return);
        if shut.is_none() && !without.any(answers) {
            return missed;
        }
        let leading = code.back_from(&[spot.block], |_| false);
        if !leading[0] {
            return missed;
        }
        // What is put into the answer through a borrow is not followed.
        let untold = code.may_be_changed(0);
        let first = Way {
            block: 0,
            behind: false,
            said: Said::Untold,
        };
        let mut seen = BTreeSet::from([first]);
        let mut differ = vec![0; code.blocks().len()];
        let mut todo = VecDeque::from([(first, Turn::Below)]);
        while let Some((way, turn)) = todo.pop_front() {
            let Way { block, behind, .. } = way;
            differ[block] += 1;
            let own = || code.said(Some((self.0, spot.body)), block);
            let said = match untold || differ[block] > MOST {
                true => Said::Untold,
                false => own().unwrap_or(way.said),
            };
            if let End::Return = code.blocks()[block].end {
                let fails = match said {
                    Said::Is(case) => matches!(case, "Err" | "None" | "Break"),
                    Said::Of { block, .. } => behind && block == spot.block,
                    Said::Given { .. } | Said::Untold => false,
                };
                let missed = match fails {
                    true => &mut missed.failing,
                    false => &mut missed.other,
                };
                missed.get_or_insert(turn);
                continue;
            }
            let behind = match block == spot.block {
                true if shut.is_none() || behind => continue,
                true => true,
                false => behind,
            };
            for to in code.next(block) {
                if behind && shut.is_some_and(|shut| shut.contains(&(block, to))) {
                    continue;
                }
                let turn = match !behind && leading[block] && !leading[to] {
                    true => Turn::At(block),
                    false => turn,
                };
                let way = Way {
                    block: to,
                    behind,
                    said,
                };
                if seen.insert(way) {
                    todo.push_back((way, turn));
                }
            }
        }
        missed
    }
}

impl<'p, 'f> Loops<'p, 'f> {
    /// What a call on a way up says, where `shut` are the ways that the code does not take once its function has failed.
    fn on_the_way(&self, spot: Spot, shut: Option<&Shut>) -> (Ways<'p, 'f>, GoesOn) {
        let past = match self.round(spot, shut) {
            Round::Each => None,
            _ if self.is_each(spot) => self.goes_on(spot, shut).past,
            Round::Past(turn) => Some(self.aside(spot.body, turn)),
            Round::Once => {
                let goes_on = match self.holds_back(spot) {
                    None => self.goes_on(spot, shut),
                    past => GoesOn {
                        past,
                        ..GoesOn::default()
                    },
                };
                return (Ways::default(), goes_on);
            }
        };
        let ways = Ways::repeats(self.0, spot);
        let ways = match past.or_else(|| self.holds_back(spot)) {
            Some(past) => ways.turned_aside(&past),
            None => ways,
        };
        (ways, GoesOn::default())
    }

    /// Whether the future that is made at a spot is what its function answers, so that it fails where that one does.
    fn is_answer(&self, spot: Spot) -> bool {
        let made = self.0.write(spot).map(|write| &write.to);
        made.is_some_and(|to| to.local == 0 && to.steps.is_empty())
    }
}

impl<'p, 'f> Along<'p, 'f> for Loops<'p, 'f> {
    /// A loop that is written around the place itself is one, whatever branches it has.
    fn itself(&self, spot: Spot) -> (Ways<'p, 'f>, GoesOn) {
        match self.around(spot) {
            Some(at) => (Ways::repeats(self.0, at), GoesOn::default()),
            None => (Ways::default(), self.goes_on(spot, None)),
        }
    }

    fn here(&self, spot: Spot) -> (Ways<'p, 'f>, GoesOn) {
        self.on_the_way(spot, None)
    }

    fn failing(&self, spot: Spot) -> (Ways<'p, 'f>, GoesOn) {
        if self.is_answer(spot) {
            let goes_on = GoesOn {
                failing: Some(Aside::Below),
                ..GoesOn::default()
            };
            return (Ways::default(), goes_on);
        }
        self.on_the_way(spot, Some(&self.good(spot)))
    }

    fn again(&self, _: Spot) -> Option<Rc<str>> {
        None
    }
}

impl<'p> Ways<'p, '_> {
    /// The yes of a place that a loop comes to.
    fn repeats(program: &'p Program<'_>, spot: Spot) -> Self {
        Self::yes(move || format!("it repeats at {}", program.told(spot)))
    }
}

/// A loop of a body.
struct Lap<'c, 'f> {
    code: &'c Code<'f>,
    /// Its first block.
    head: usize,
    /// Those from which the code goes back to that one.
    ends: Vec<usize>,
    /// The blocks that belong to it.
    within: Vec<bool>,
}

impl<'f> Code<'f> {
    /// The loops whose first block is among these.
    fn laps(&self, among: &[bool]) -> Vec<Lap<'_, 'f>> {
        #[derive(Clone, Copy, PartialEq)]
        enum Seen {
            Not,
            /// The code goes on from there.
            On,
            Done,
        }
        let mut heads: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        let mut seen = vec![Seen::Not; self.blocks().len()];
        seen[0] = Seen::On;
        let mut way = vec![(0, self.next(0))];
        while let Some((block, next)) = way.last_mut() {
            let block = *block;
            let Some(to) = next.pop() else {
                seen[block] = Seen::Done;
                way.pop();
                continue;
            };
            match seen[to] {
                Seen::Not => {
                    seen[to] = Seen::On;
                    way.push((to, self.next(to)));
                }
                Seen::On if among[to] => heads.entry(to).or_default().push(block),
                Seen::On | Seen::Done => {}
            }
        }
        let laps = heads.into_iter().map(|(head, ends)| {
            let back = self.back_from(&ends, |block| block == head);
            let within = back.into_iter().zip(self.behind(head));
            Lap {
                code: self,
                head,
                ends,
                within: within.map(|(back, behind)| back && behind).collect(),
            }
        });
        laps.collect()
    }

    /// The blocks from which the code comes to one of `to`, these among them, where no way goes on back from those that
    /// `stops` names.
    fn back_from(&self, to: &[usize], stops: impl Fn(usize) -> bool) -> Vec<bool> {
        let mut leading = vec![false; self.blocks().len()];
        let mut todo = to.to_vec();
        while let Some(block) = todo.pop() {
            if !leading[block] {
                leading[block] = true;
                if !stops(block) {
                    todo.extend(self.before(block));
                }
            }
        }
        leading
    }
}

impl Lap<'_, '_> {
    /// The first branch by which a round may come to its end without `block`.
    fn turned_aside(&self, block: usize) -> Option<usize> {
        if block == self.head {
            return None;
        }
        let is_head = |one| one == self.head;
        let leading = self.code.back_from(&[block], is_head);
        let ending = self.code.back_from(&self.ends, is_head);
        let mut seen = vec![false; self.within.len()];
        seen[self.head] = true;
        let mut todo = VecDeque::from([self.head]);
        while let Some(one) = todo.pop_front() {
            for to in self.code.next(one) {
                if to == block || !self.within[to] {
                    continue;
                }
                if is_head(to) || (!leading[to] && ending[to]) {
                    return Some(one);
                }
                if leading[to] && !mem::replace(&mut seen[to], true) {
                    todo.push_back(to);
                }
            }
        }
        None
    }

    /// Whether the code goes from the call at the end of `block` to the next round, but for the ways that are `shut`.
    fn comes_back(&self, block: usize, shut: &Shut) -> bool {
        let mut seen = vec![false; self.within.len()];
        let mut todo = vec![block];
        while let Some(one) = todo.pop() {
            for to in self.code.next(one) {
                if shut.contains(&(one, to)) {
                    continue;
                }
                if to == self.head {
                    return true;
                }
                if to != block && self.within[to] && !mem::replace(&mut seen[to], true) {
                    todo.push(to);
                }
            }
        }
        false
    }
}
