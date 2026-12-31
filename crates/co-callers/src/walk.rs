//! The ways from what a change changes up to the entry points.

use crate::{
    Asked,
    Caller,
    Changed,
    Entry,
    Kind,
    Named,
    Namer,
    Place,
    Reaches,
    Step,
    Upward,
    Way,
    change::Change,
    graph::{
        Graph,
        Names,
    },
    index::{
        How,
        Index,
        What,
    },
    texts::MOST_TEXT,
    traces::Traces,
};
use co_core::{
    Command,
    CommandRunner,
    Env,
    RunError,
    Sha,
};
use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
        BinaryHeap,
        HashMap,
        HashSet,
        btree_map,
    },
    path::Path,
    time::Duration,
};

/// How long git may take for one diff.
const GIT: Duration = Duration::from_secs(20);

impl Index {
    /// What `asked` reaches, by this index of its head. `before` is that of its base, which tells what is new.
    pub fn reaches(
        &self,
        asked: &Asked<'_>,
        before: Option<&Index>,
        runner: &dyn CommandRunner,
    ) -> Result<Reaches, RunError> {
        let diff = asked.diff(runner)?;
        let change = Change::read(&diff);
        Ok(self.walk(&Graph::of(self, &change, before)))
    }

    /// Every way between what `asked` changes and the entry points, by the same indexes.
    pub fn traces(
        &self,
        asked: &Asked<'_>,
        before: Option<&Index>,
        runner: &dyn CommandRunner,
    ) -> Result<Traces, RunError> {
        let diff = asked.diff(runner)?;
        let change = Change::read(&diff);
        let graph = Graph::of(self, &change, before);
        Ok(Traces::of(&Above::of(&graph), asked.head.clone(), self))
    }

    pub(crate) fn walk(&self, graph: &Graph<'_>) -> Reaches {
        let above = Above::of(graph);
        let nearest = above.nearest();
        let changed = graph.starts().map(|start| {
            let (ways, count) = above.ways(start);
            Changed {
                name: graph.name(start).to_owned(),
                new: graph.is_new(start),
                off: graph.is_off(start),
                at: graph.place(start),
                body: graph.body(start),
                callers: above.direct(start, &nearest),
                above: count,
                ways,
            }
        });
        let (numbers, named): (Vec<u32>, Vec<Named>) = graph.named().unzip();
        let mut types = TypesTold::of(graph, &named, &numbers);
        let (heads, outline) = graph.outline();
        let called = numbers.iter().zip(&named);
        let called = called.filter(|(_, one)| one.added && !one.is_type);
        let called: Vec<u32> = called.map(|(number, _)| *number).collect();
        Reaches {
            index: self.commit.clone(),
            source: self.source,
            changed: changed.collect(),
            named,
            steps: above.steps(&mut types),
            users: above.users(),
            by_type: above.by_type(),
            heads,
            outline,
            other_users: above.other_users(&called),
            gaps: graph.gaps(),
        }
    }
}

/// What stands above the names that a change changes, read from the graph once.
pub(crate) struct Above<'g, 'i> {
    pub(crate) graph: &'g Graph<'i>,
    /// Who names each item, each caller once, by the surest of its calls; none for what does not stand above a changed
    /// name. By the item's number, since each search looks here at every step.
    callers: Vec<Option<Vec<Names>>>,
}

/// The next step from an item up to the entry point nearest to it; none where it is one itself.
type Nearest = HashMap<u32, Option<Names>>;

impl<'g, 'i> Above<'g, 'i> {
    pub(crate) fn of(graph: &'g Graph<'i>) -> Above<'g, 'i> {
        let mut callers: Vec<Option<Vec<Names>>> = vec![None; graph.count()];
        let mut open: Vec<u32> = graph.starts().collect();
        while let Some(item) = open.pop() {
            if callers.get(item as usize).is_none_or(Option::is_some) {
                continue;
            }
            let mut surest: Vec<Names> = Vec::new();
            for names in graph.callers(item) {
                match surest.iter_mut().find(|known| known.by == names.by) {
                    None => surest.push(names),
                    Some(known) if names.how.rank() < known.how.rank() => *known = names,
                    Some(_) => {}
                }
            }
            open.extend(surest.iter().map(|names| names.by));
            if let Some(own) = callers.get_mut(item as usize) {
                *own = Some(surest);
            }
        }
        Above { graph, callers }
    }

    /// Everything above the changed names, those included.
    pub(crate) fn items(&self) -> impl Iterator<Item = u32> {
        self.known().map(|(item, _)| item)
    }

    /// The same, each with who names it.
    fn known(&self) -> impl Iterator<Item = (u32, &[Names])> {
        let callers = (0..).zip(&self.callers);
        callers.filter_map(|(item, callers)| Some((item, callers.as_deref()?)))
    }

    /// Who names `item`, each caller once.
    pub(crate) fn callers(&self, item: u32) -> &[Names] {
        let callers = self.callers.get(item as usize);
        callers.and_then(Option::as_deref).unwrap_or_default()
    }

    /// Who is named by each item, with how.
    pub(crate) fn below(&self) -> HashMap<u32, Vec<(u32, Names)>> {
        let mut below: HashMap<u32, Vec<(u32, Names)>> = HashMap::new();
        for (item, callers) in self.known() {
            for names in callers {
                below.entry(names.by).or_default().push((item, *names));
            }
        }
        below
    }

    /// The way up from each item that has an entry point above.
    fn nearest(&self) -> Nearest {
        let below = self.below();
        let mut near: HashMap<u32, u32> = HashMap::new();
        let mut nearest = Nearest::new();
        let mut open = BinaryHeap::new();
        for entry in self
            .items()
            .filter(|item| self.graph.entry(*item).is_some())
        {
            near.insert(entry, 0);
            nearest.insert(entry, None);
            open.push(Reverse((0, entry)));
        }
        while let Some(Reverse((far, by))) = open.pop() {
            if near.get(&by) != Some(&far) {
                continue;
            }
            for (item, names) in below.get(&by).into_iter().flatten() {
                let far = far + names.how.steps();
                if near.get(item).is_none_or(|known| far < *known) {
                    near.insert(*item, far);
                    nearest.insert(*item, Some(*names));
                    open.push(Reverse((far, *item)));
                }
            }
        }
        nearest
    }

    /// The shortest way from `start` to each entry point, the shortest first, and how many items stand above it.
    fn ways(&self, start: u32) -> (Vec<Way>, usize) {
        let mut ways = Vec::new();
        let mut arrived = HashSet::new();
        // Each item by its number: how far it is, and the one below it on its way with how it names that one.
        let mut reached: Vec<(u32, Option<(u32, Names)>)> =
            vec![(u32::MAX, None); self.callers.len()];
        let mut above = 0;
        if let Some(own) = reached.get_mut(start as usize) {
            own.0 = 0;
        }
        let mut open = BinaryHeap::from([Reverse((0, start))]);
        while let Some(Reverse((far, item))) = open.pop() {
            if reached.get(item as usize).is_none_or(|own| own.0 != far) {
                continue;
            }
            if let Some((kind, name, tested)) = self.graph.entry(item)
                && arrived.insert((kind, name))
            {
                let mut through = Vec::new();
                let mut at = item;
                while let Some((_, Some((next, names)))) = reached.get(at as usize) {
                    through.push(self.graph.step(*next, names));
                    at = *next;
                }
                through.reverse();
                let entry = self.graph.known_as(item, kind, name);
                ways.push(Way {
                    entry,
                    through,
                    tested,
                });
            }
            for names in self.callers(item) {
                let far = far + names.how.steps();
                if let Some(by) = reached.get_mut(names.by as usize)
                    && far < by.0
                {
                    above += usize::from(by.1.is_none());
                    *by = (far, Some((item, *names)));
                    open.push(Reverse((far, names.by)));
                }
            }
        }
        (ways, above)
    }

    /// Everything that names `start`, by file and line, each with its shortest way.
    fn direct(&self, start: u32, nearest: &Nearest) -> Vec<Caller> {
        let mut callers: Vec<Caller> = self
            .callers(start)
            .iter()
            .map(|names| Caller {
                step: self.graph.step(start, names),
                way: self.way(start, names, nearest),
            })
            .collect();
        callers.sort_by(|one, other| one.step.at.cmp(&other.step.at));
        callers
    }

    /// The shortest way that begins with `names`, which names `start`.
    fn way(&self, start: u32, names: &Names, nearest: &Nearest) -> Option<Way> {
        let mut through = vec![self.graph.step(start, names)];
        let mut at = names.by;
        while let Some(names) = nearest.get(&at)? {
            through.push(self.graph.step(at, names));
            at = names.by;
        }
        let (kind, name, tested) = self.graph.entry(at)?;
        let entry = self.graph.known_as(at, kind, name);
        Some(Way {
            entry,
            through,
            tested,
        })
    }
}

/// The types that a text shows, each beside the first that names it.
struct TypesTold<'g, 'i> {
    graph: &'g Graph<'i>,
    by: HashMap<u32, BTreeSet<u32>>,
    told: HashSet<u32>,
}

impl<'g, 'i> TypesTold<'g, 'i> {
    /// Those among `named`, whose `numbers` stand in the same order, are told.
    fn of(graph: &'g Graph<'i>, named: &[Named], numbers: &[u32]) -> TypesTold<'g, 'i> {
        let types = numbers.iter().zip(named).filter(|(_, one)| one.is_type);
        TypesTold {
            graph,
            by: graph.types_by(),
            told: types.map(|(number, _)| *number).collect(),
        }
    }

    /// Those that `items` name and that were not told before.
    fn of_items(&mut self, items: impl Iterator<Item = u32>) -> Vec<Named> {
        let named = items.filter_map(|item| self.by.get(&item));
        let named: BTreeSet<u32> = named.flatten().copied().collect();
        let new = named.into_iter().filter(|number| self.told.insert(*number));
        new.filter_map(|number| self.graph.beside(number)).collect()
    }
}

impl Above<'_, '_> {
    /// The functions above the changed ones, step by step, with the types that they name.
    fn steps(&self, types: &mut TypesTold<'_, '_>) -> Vec<Upward> {
        let is_code = |item: &u32| self.graph.what(*item) != What::Value;
        let mut nearer: Vec<u32> = self.graph.starts().filter(is_code).collect();
        let mut met: HashSet<u32> = self.graph.starts().collect();
        let mut steps = Vec::new();
        loop {
            let callers = self.over(&nearer, |names| names.how != How::Type);
            let callers: BTreeMap<u32, Namer> = callers
                .into_iter()
                .filter(|(by, _)| met.insert(*by))
                .collect();
            if callers.is_empty() {
                return steps;
            }
            nearer = callers.keys().copied().collect();
            steps.push(Upward {
                types: types.of_items(nearer.iter().copied()),
                callers: Namer::sorted(callers),
            });
        }
    }

    /// What names a changed type or reads a changed constant.
    fn users(&self) -> Vec<Namer> {
        let mut users =
            self.over(&self.changed(What::Type), |names| names.how == How::Type);
        for (by, more) in self.over(&self.changed(What::Value), |_| true) {
            match users.entry(by) {
                btree_map::Entry::Vacant(place) => {
                    place.insert(more);
                }
                btree_map::Entry::Occupied(mut known) => {
                    known.get_mut().joins(more.step, more.uses)
                }
            }
        }
        users.retain(|by, _| !self.graph.is_start(*by));
        Namer::sorted(users)
    }

    /// What names the type of a changed function that another repository's trait runs.
    fn by_type(&self) -> Vec<Namer> {
        let functions = self.changed(What::Function);
        let mut namers = self.over(&functions, |names| names.how == How::Type);
        namers.retain(|by, _| !self.graph.is_start(*by));
        Namer::sorted(namers)
    }

    /// For each of the `called` functions the shortest of the others that use it.
    fn other_users(&self, called: &[u32]) -> Vec<Namer> {
        let starts = self.changed(What::Function);
        let near = starts.iter().flat_map(|item| self.callers(*item));
        let near: HashSet<u32> = near.map(|names| names.by).collect();
        let mut others: BTreeMap<u32, Namer> = BTreeMap::new();
        for item in called {
            let callers = self.graph.callers(*item);
            let callers = callers.filter(|names| {
                names.how != How::Type
                    && !self.graph.is_start(names.by)
                    && !near.contains(&names.by)
            });
            let Some(names) = callers.min_by_key(|names| self.graph.body(names.by).len())
            else {
                continue;
            };
            let step = self.graph.step(*item, &names);
            let one = others.entry(names.by).or_insert_with(|| Namer {
                step: step.clone(),
                uses: Vec::new(),
            });
            one.joins(step, [self.graph.name(*item).to_owned()]);
        }
        Namer::sorted(others)
    }

    /// The changed ones that are `what`.
    fn changed(&self, what: What) -> Vec<u32> {
        let starts = self.graph.starts();
        starts
            .filter(|item| self.graph.what(*item) == what)
            .collect()
    }

    /// Who names one of `items` in a way that `counts`, each once.
    fn over(
        &self,
        items: &[u32],
        counts: impl Fn(&Names) -> bool,
    ) -> BTreeMap<u32, Namer> {
        let mut over: BTreeMap<u32, Namer> = BTreeMap::new();
        for item in items {
            for names in self.callers(*item).iter().filter(|names| counts(names)) {
                let step = self.graph.step(*item, names);
                let one = over.entry(names.by).or_insert_with(|| Namer {
                    step: step.clone(),
                    uses: Vec::new(),
                });
                one.joins(step, [self.graph.name(*item).to_owned()]);
            }
        }
        over
    }
}

impl Namer {
    /// `namers`, by file and line.
    pub(crate) fn sorted(namers: BTreeMap<u32, Namer>) -> Vec<Namer> {
        let mut sorted: Vec<Namer> = namers.into_values().collect();
        sorted.sort_by(|one, other| one.step.at.cmp(&other.step.at));
        sorted
    }
}

impl Graph<'_> {
    fn known_as(&self, item: u32, kind: Kind, name: &str) -> Entry {
        Entry {
            kind,
            name: name.to_owned(),
            at: self.place(item),
        }
    }

    /// The caller that `names` the item `of`.
    pub(crate) fn step(&self, of: u32, names: &Names) -> Step {
        Step {
            name: self.name(names.by).to_owned(),
            at: Place {
                file: self.place(names.by).file,
                line: names.line,
            },
            body: self.body(names.by),
            unsure: names.how.unsure(self.what(of)),
        }
    }
}

impl Asked<'_> {
    /// What git writes of all files between the base and the head.
    fn diff(&self, runner: &dyn CommandRunner) -> Result<String, RunError> {
        let ends = [self.base.as_str(), self.head.as_str()];
        Asked::written(self.clone, &ends, runner)
    }

    /// The words that ask git for the same between `commit` and the commit `to`, or a folder as it stands now where that is
    /// none, without submodules.
    pub(crate) fn words_to<'w>(commit: &'w Sha, to: Option<&'w Sha>) -> Vec<&'w str> {
        let ends = ["--ignore-submodules=all", commit.as_str()];
        let ends: Vec<&str> = ends.into_iter().chain(to.map(Sha::as_str)).collect();
        let mut words = Asked::words(&ends);
        // Git would else write the index anew, and a commit that runs beside it finds that locked.
        words.splice(0..0, ["-c", "diff.autoRefreshIndex=false"]);
        words
    }

    fn written(
        clone: &Path,
        ends: &[&str],
        runner: &dyn CommandRunner,
    ) -> Result<String, RunError> {
        let command = Command::git(Asked::words(ends), GIT)
            .cwd(clone)
            .env(Env::current().real().for_repo())
            .at_most("the lines that the change touches", MOST_TEXT);
        let done = runner.run(&command)?.checked()?;
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }

    fn words<'w>(ends: &[&'w str]) -> Vec<&'w str> {
        let fixed = [
            "-c",
            "core.quotePath=false",
            "diff",
            "-U0",
            "--no-color",
            "--no-ext-diff",
            // Else the clone's settings name a program that writes each file anew for the diff.
            "--no-textconv",
            "--no-renames",
            "--src-prefix=a/",
            "--dst-prefix=b/",
        ];
        fixed.iter().chain(ends).chain(&["--"]).copied().collect()
    }
}
