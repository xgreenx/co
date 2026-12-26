//! Every way between a change and the entry points that reach it, kept as the graph they lie in: the ways can be more than
//! anybody counts, the graph stays small, and each way is read from it again.

use crate::walk::Above;
use crate::{Entry, Kind, Place, Step, Way};
use co_core::Sha;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::fmt;
use std::ops::Range;

/// The form that [`Traces::written`] writes. A later form reads this one too: it adds fields that may be missing.
const FORM: u32 = 1;
/// Where [`Traces::count`] stops.
pub const COUNTED: usize = 100_000;
/// How many steps it takes at the most: ways that end nowhere take steps too.
const STEPS: usize = 5_000_000;

/// All ways between the names that a change changes and the entry points.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Traces {
    /// The form it is written in.
    form: u32,
    /// The change's last commit.
    pub head: Sha,
    /// The commit whose index served.
    pub index: Sha,
    /// How many commits the change's base holds that the index does not know.
    pub behind: u32,
    /// What lies on a way, and each changed name.
    items: Vec<Node>,
    /// Who names whom.
    calls: Vec<Link>,
}

/// A function or a constant.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Node {
    name: String,
    at: Place,
    body: Range<u32>,
    /// Whether the change changes or adds it.
    #[serde(default)]
    changed: bool,
    #[serde(default)]
    entry: Option<Known>,
}

/// What a person or a program knows a function as.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    kind: Kind,
    name: String,
    /// Whether a test starts there.
    tested: bool,
}

/// `by` names `to` on the line `line` of its own file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Link {
    to: usize,
    by: usize,
    line: u32,
    #[serde(default)]
    unsure: bool,
}

/// How many ways there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Count {
    /// So many.
    All(usize),
    /// More than so many: nobody counted on.
    MoreThan(usize),
}

impl fmt::Display for Count {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Count::All(count) => count.fmt(f),
            Count::MoreThan(count) => write!(f, "more than {count}"),
        }
    }
}

impl Traces {
    pub(crate) fn of(above: &Above<'_, '_>, head: Sha, index: Sha, behind: u32) -> Traces {
        let graph = above.graph;
        let starts: BTreeSet<u32> = graph.starts().collect();
        // What has an entry point above it, and each changed name.
        let below = above.below();
        let mut open: Vec<u32> = above.items().filter(|item| graph.entry(*item).is_some()).collect();
        let mut kept: BTreeSet<u32> = open.iter().copied().collect();
        while let Some(by) = open.pop() {
            for (item, _) in below.get(&by).into_iter().flatten() {
                if kept.insert(*item) {
                    open.push(*item);
                }
            }
        }
        kept.extend(&starts);
        let places: HashMap<u32, usize> = kept.iter().copied().zip(0..).collect();
        let links = kept.iter().zip(0..).flat_map(|(item, to)| {
            above.callers(*item).iter().filter_map({
                let places = &places;
                move |names| {
                    Some(Link {
                        to,
                        by: *places.get(&names.by)?,
                        line: names.line,
                        unsure: names.how.unsure(),
                    })
                }
            })
        });
        Traces {
            form: FORM,
            head,
            index,
            behind,
            calls: links.collect(),
            items: kept
                .iter()
                .map(|item| Node {
                    name: graph.name(*item).to_owned(),
                    at: graph.place(*item),
                    body: graph.body(*item),
                    changed: starts.contains(item),
                    entry: graph.entry(*item).map(|(kind, name, tested)| Known {
                        kind,
                        name: name.to_owned(),
                        tested,
                    }),
                })
                .collect(),
        }
    }

    /// It as a file holds it.
    pub fn written(&self) -> serde_json::Result<Vec<u8>> {
        serde_json::to_vec(self)
    }

    /// Those that `bytes` hold.
    pub fn read(bytes: &[u8]) -> serde_json::Result<Traces> {
        serde_json::from_slice(bytes)
    }

    /// The changed names, each with where it stands.
    pub fn changed(&self) -> impl Iterator<Item = (&str, &Place)> {
        let changed = self.items.iter().filter(|item| item.changed);
        changed.map(|item| (item.name.as_str(), &item.at))
    }

    /// How many functions and constants lie on the ways, and how many calls.
    pub fn size(&self) -> (usize, usize) {
        (self.items.len(), self.calls.len())
    }

    /// Whether `file` holds something that lies on a way.
    pub fn passes(&self, file: &str) -> bool {
        self.items.iter().any(|item| item.at.file == file)
    }

    /// Every way from the changed names `name` up to an entry point, one after the other. A function stands once on a
    /// way.
    pub fn each<'t>(&'t self, name: &str) -> Each<'t> {
        let mut above: Vec<Vec<&Link>> = vec![Vec::new(); self.items.len()];
        for link in &self.calls {
            if let Some(callers) = above.get_mut(link.to) {
                callers.push(link);
            }
        }
        let starts = self.items.iter().enumerate();
        let starts = starts
            .filter(|(_, item)| item.changed && item.name == name)
            .map(|(at, _)| at);
        Each {
            traces: self,
            above,
            starts: starts.collect(),
            open: Vec::new(),
            way: Vec::new(),
            on: vec![false; self.items.len()],
            steps: 0,
        }
    }

    /// How many ways [`Traces::each`] gives, up to [`COUNTED`].
    pub fn count(&self, name: &str) -> Count {
        let mut each = self.each(name);
        let mut count = 0;
        loop {
            if each.steps > STEPS || count > COUNTED {
                return Count::MoreThan(count.min(COUNTED));
            }
            match each.advance(STEPS) {
                Some(_) => count += 1,
                None if each.steps > STEPS => {}
                None => return Count::All(count),
            }
        }
    }

    /// The names that call each other in a circle, each circle once: a way passes through each of them once at the most.
    pub fn loops(&self) -> Vec<Vec<&str>> {
        let count = self.items.len();
        let (mut up, mut down) = (vec![Vec::new(); count], vec![Vec::new(); count]);
        for link in &self.calls {
            if let (Some(up), Some(down)) = (up.get_mut(link.to), down.get_mut(link.by)) {
                up.push(link.by);
                down.push(link.to);
            }
        }
        // The items in the order in which all above them were seen; from the last one down, what it reaches is its circle.
        let mut order = Vec::with_capacity(count);
        let mut seen = vec![false; count];
        for item in 0..count {
            Self::after(item, &up, &mut seen, &mut order);
        }
        let mut seen = vec![false; count];
        let mut loops = Vec::new();
        for item in order.into_iter().rev() {
            let mut circle = Vec::new();
            Self::after(item, &down, &mut seen, &mut circle);
            if circle.len() > 1 {
                let names = circle.iter().filter_map(|item| self.items.get(*item));
                loops.push(names.map(|item| item.name.as_str()).collect());
            }
        }
        loops
    }

    /// Adds what `item` reaches by `next` and `seen` lacks to `order`, each after all that it reaches.
    fn after(item: usize, next: &[Vec<usize>], seen: &mut [bool], order: &mut Vec<usize>) {
        let mut open = vec![(item, 0)];
        if seen.get(item).copied().unwrap_or(true) {
            return;
        }
        seen.iter_mut().skip(item).take(1).for_each(|seen| *seen = true);
        while let Some((item, at)) = open.pop() {
            match next.get(item).and_then(|next| next.get(at)) {
                None => order.push(item),
                Some(reached) => {
                    open.push((item, at + 1));
                    if let Some(seen) = seen.get_mut(*reached).filter(|seen| !**seen) {
                        *seen = true;
                        open.push((*reached, 0));
                    }
                }
            }
        }
    }
}

/// The ways of [`Traces::each`].
#[derive(Debug)]
pub struct Each<'t> {
    traces: &'t Traces,
    /// Who names each item.
    above: Vec<Vec<&'t Link>>,
    /// The changed names not yet begun.
    starts: Vec<usize>,
    /// The items on the way, each with how many of its callers were gone up.
    open: Vec<(usize, usize)>,
    /// The calls between them.
    way: Vec<&'t Link>,
    /// Whether an item is on the way.
    on: Vec<bool>,
    steps: usize,
}

impl<'t> Each<'t> {
    /// Goes on to the next entry point; none where there is none left, or after `most` steps in all.
    fn advance(&mut self, most: usize) -> Option<&'t Known> {
        while self.steps <= most {
            self.steps += 1;
            let Some((item, tried)) = self.open.last_mut() else {
                let start = self.starts.pop()?;
                if let Some(known) = self.enter(start) {
                    return Some(known);
                }
                continue;
            };
            let item = *item;
            let link = self.above.get(item).and_then(|above| above.get(*tried)).copied();
            *tried += 1;
            match link {
                Some(link) if self.on.get(link.by) == Some(&false) => {
                    self.way.push(link);
                    if let Some(known) = self.enter(link.by) {
                        return Some(known);
                    }
                }
                Some(_) => {}
                None => {
                    self.open.pop();
                    self.way.pop();
                    self.mark(item, false);
                }
            }
        }
        None
    }

    /// Goes up to `item`, and says what a person knows it as.
    fn enter(&mut self, item: usize) -> Option<&'t Known> {
        self.open.push((item, 0));
        self.mark(item, true);
        self.traces.items.get(item)?.entry.as_ref()
    }

    fn mark(&mut self, item: usize, on: bool) {
        if let Some(mark) = self.on.get_mut(item) {
            *mark = on;
        }
    }
}

impl Iterator for Each<'_> {
    type Item = Way;

    fn next(&mut self) -> Option<Way> {
        let known = self.advance(usize::MAX)?;
        let (last, _) = self.open.last()?;
        let step = |link: &&Link| {
            let by = self.traces.items.get(link.by)?;
            Some(Step {
                name: by.name.clone(),
                at: Place {
                    file: by.at.file.clone(),
                    line: link.line,
                },
                body: by.body.clone(),
                unsure: link.unsure,
            })
        };
        Some(Way {
            entry: Entry {
                kind: known.kind,
                name: known.name.clone(),
                at: self.traces.items.get(*last)?.at.clone(),
            },
            through: self.way.iter().filter_map(step).collect(),
            tested: known.tested,
        })
    }
}
