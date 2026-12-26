//! Every way between a change and the entry points that reach it, kept as the graph they lie in: the ways can be more than
//! anybody counts, the graph stays small, and each way is read from it again.

#[cfg(doc)]
use crate::Changed;
use crate::{
    Entry,
    Kind,
    Place,
    Source,
    Step,
    Way,
    index::Index,
    walk::Above,
};
use co_core::Sha;
use serde::{
    Deserialize,
    Serialize,
};
use std::{
    collections::{
        BTreeSet,
        HashMap,
        HashSet,
        VecDeque,
        hash_map,
    },
    fmt,
    ops::Range,
};

/// The form that [`Traces::written`] writes. A later form reads this one too: it adds fields that may be missing.
const FORM: u32 = 2;
/// Where [`Traces::count`] stops where names call each other in a circle, so that it has to go each way.
pub const COUNTED: usize = 100_000;
/// How many steps it takes there at the most: ways that end nowhere take steps too.
const STEPS: usize = 500_000;

/// All ways between the names that a change changes and the entry points.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Traces {
    /// The form it is written in.
    form: u32,
    /// The change's last commit.
    pub head: Sha,
    /// The commit whose index served.
    pub index: Sha,
    /// Who made that index.
    #[serde(default, skip_serializing_if = "Source::is_run")]
    pub source: Source,
    /// How many commits the change's base holds that the index does not know.
    pub behind: u32,
    /// What is missing from the index, a sentence each.
    #[serde(default)]
    pub gaps: Vec<String>,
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
    /// As in [`Changed::open_end`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    open_end: Option<String>,
}

/// A changed name, wherever it stands or at one place alone.
#[derive(Clone, Copy, Debug)]
pub struct Pick<'p> {
    name: &'p str,
    at: Option<&'p Place>,
}

impl<'p> From<&'p str> for Pick<'p> {
    fn from(name: &'p str) -> Pick<'p> {
        Pick { name, at: None }
    }
}

impl<'p> From<(&'p str, &'p Place)> for Pick<'p> {
    fn from((name, at): (&'p str, &'p Place)) -> Pick<'p> {
        Pick { name, at: Some(at) }
    }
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

impl Count {
    /// How many are left once `told` of them are told.
    pub fn without(self, told: usize) -> Count {
        match self {
            Count::All(count) => Count::All(count.saturating_sub(told)),
            Count::MoreThan(count) => Count::MoreThan(count.saturating_sub(told)),
        }
    }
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
    pub(crate) fn of(
        above: &Above<'_, '_>,
        head: Sha,
        index: &Index,
        behind: u32,
    ) -> Traces {
        let graph = above.graph;
        let starts: BTreeSet<u32> = graph.starts().collect();
        // What has an entry point above it, and each changed name.
        let below = above.below();
        let mut open: Vec<u32> = above
            .items()
            .filter(|item| graph.entry(*item).is_some())
            .collect();
        let mut kept: BTreeSet<u32> = open.iter().copied().collect();
        while let Some(by) = open.pop() {
            for (item, _) in below.get(&by).into_iter().flatten() {
                if kept.insert(*item) {
                    open.push(*item);
                }
            }
        }
        let unreached: BTreeSet<u32> = starts.difference(&kept).copied().collect();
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
            index: index.commit.clone(),
            source: index.source,
            behind,
            gaps: above.gaps(),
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
                    open_end: unreached
                        .contains(item)
                        .then(|| above.open_end(*item))
                        .flatten(),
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

    /// The open end of each changed name that has one, as in [`Changed::open_end`], by where the name stands.
    pub fn open_ends(&self) -> HashMap<&Place, &str> {
        let changed = self.items.iter().filter(|item| item.changed);
        changed
            .filter_map(|item| Some((&item.at, item.open_end.as_deref()?)))
            .collect()
    }

    /// How many functions and constants lie on the ways, and how many calls.
    pub fn size(&self) -> (usize, usize) {
        (self.items.len(), self.calls.len())
    }

    /// Whether `file` holds something that lies on a way.
    pub fn passes(&self, file: &str) -> bool {
        self.items.iter().any(|item| item.at.file == file)
    }

    /// Every way from the changed names `of` up to an entry point, one after the other. A function stands once on a way.
    pub fn each<'t, 'p>(&'t self, of: impl Into<Pick<'p>>) -> Each<'t> {
        Each {
            traces: self,
            above: self.above(),
            starts: self.starts(of.into()).collect(),
            open: Vec::new(),
            way: Vec::new(),
            on: vec![false; self.items.len()],
            steps: 0,
        }
    }

    /// The shortest of them to each entry point, the shortest first.
    pub fn shortest<'p>(&self, of: impl Into<Pick<'p>>) -> Vec<Way> {
        let above = self.above();
        let mut open: VecDeque<usize> = self.starts(of.into()).collect();
        let mut came: HashMap<usize, Option<&Link>> =
            open.iter().map(|start| (*start, None)).collect();
        let mut arrived = HashSet::new();
        let mut ways = Vec::new();
        while let Some(item) = open.pop_front() {
            let known = self.items.get(item).and_then(|item| item.entry.as_ref());
            if known.is_some_and(|known| arrived.insert((known.kind, &known.name))) {
                let mut links = Vec::new();
                let mut at = item;
                while let Some(Some(link)) = came.get(&at) {
                    links.push(*link);
                    at = link.to;
                }
                links.reverse();
                ways.extend(self.way(item, &links));
            }
            for link in above.get(item).into_iter().flatten() {
                if let hash_map::Entry::Vacant(first) = came.entry(link.by) {
                    first.insert(Some(link));
                    open.push_back(link.by);
                }
            }
        }
        ways
    }

    /// Who names each item.
    fn above(&self) -> Vec<Vec<&Link>> {
        let mut above: Vec<Vec<&Link>> = vec![Vec::new(); self.items.len()];
        for link in &self.calls {
            if let Some(callers) = above.get_mut(link.to) {
                callers.push(link);
            }
        }
        above
    }

    /// The changed items that `of` picks.
    fn starts(&self, of: Pick<'_>) -> impl Iterator<Item = usize> {
        let items = self.items.iter().zip(0..);
        items
            .filter(move |(item, _)| {
                item.changed
                    && item.name == of.name
                    && of.at.is_none_or(|at| item.at == *at)
            })
            .map(|(_, at)| at)
    }

    /// The way up by `links`, which ends at the entry point `last`.
    fn way(&self, last: usize, links: &[&Link]) -> Option<Way> {
        let last = self.items.get(last)?;
        let known = last.entry.as_ref()?;
        let step = |link: &&Link| {
            let by = self.items.get(link.by)?;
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
                at: last.at.clone(),
            },
            through: links.iter().filter_map(step).collect(),
            tested: known.tested,
        })
    }

    /// How many ways [`Traces::each`] gives: all of them, or more than [`COUNTED`] where names above `of` call each other
    /// in a circle.
    pub fn count<'p>(&self, of: impl Into<Pick<'p>>) -> Count {
        let of = of.into();
        let above = self.above();
        let mut known = HashMap::new();
        let sum = self.starts(of).try_fold(0_usize, |sum, start| {
            sum.checked_add(self.sum(start, &above, &mut known)?)
        });
        sum.map_or_else(|| self.counted(of), Count::All)
    }

    /// How many ways lead up from `start`, by those from each of its callers, which `known` keeps; none where they come
    /// back in a circle, or are too many for a number.
    fn sum(
        &self,
        start: usize,
        above: &[Vec<&Link>],
        known: &mut HashMap<usize, usize>,
    ) -> Option<usize> {
        // Each item that is open, with how many of its callers are summed, and that sum.
        let mut open: Vec<(usize, usize, usize)> = Vec::new();
        let mut on: HashSet<usize> = HashSet::new();
        let mut next = Some(start);
        loop {
            if let Some(item) = next.take() {
                let own = self.items.get(item)?.entry.is_some();
                if !on.insert(item) {
                    return None;
                }
                open.push((item, 0, usize::from(own)));
            }
            let (item, tried, sum) = open.last_mut()?;
            match above.get(*item)?.get(*tried) {
                Some(link) => match known.get(&link.by) {
                    Some(count) => {
                        *sum = sum.checked_add(*count)?;
                        *tried += 1;
                    }
                    None => next = Some(link.by),
                },
                None => {
                    let (item, sum) = (*item, *sum);
                    known.insert(item, sum);
                    on.remove(&item);
                    open.pop();
                    if open.is_empty() {
                        return Some(sum);
                    }
                }
            }
        }
    }

    /// How many there are, by going each of them.
    fn counted(&self, of: Pick<'_>) -> Count {
        let mut each = self.each(of);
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
    fn after(
        item: usize,
        next: &[Vec<usize>],
        seen: &mut [bool],
        order: &mut Vec<usize>,
    ) {
        let mut open = vec![(item, 0)];
        if seen.get(item).copied().unwrap_or(true) {
            return;
        }
        seen.iter_mut()
            .skip(item)
            .take(1)
            .for_each(|seen| *seen = true);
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
            let link = self
                .above
                .get(item)
                .and_then(|above| above.get(*tried))
                .copied();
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
        self.advance(usize::MAX)?;
        let (last, _) = self.open.last()?;
        self.traces.way(*last, &self.way)
    }
}
