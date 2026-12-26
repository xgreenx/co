//! The ways from what a change changes up to the entry points.

use crate::{
    Asked,
    Caller,
    Changed,
    Entry,
    Kind,
    Place,
    Reaches,
    Step,
    Uncalled,
    Way,
    change::Change,
    graph::{
        Differs,
        Graph,
        Names,
    },
    index::Index,
    texts::Files,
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
        BTreeSet,
        BinaryHeap,
        HashMap,
        HashSet,
        VecDeque,
    },
    ffi::OsStr,
    path::Path,
    time::Duration,
};

/// How long git may take for one diff.
const GIT: Duration = Duration::from_secs(20);

impl Index {
    /// What `asked` reaches, by this index of its head, its base or a commit shortly before that.
    pub fn reaches(
        &self,
        asked: &Asked<'_>,
        runner: &dyn CommandRunner,
    ) -> Result<Reaches, RunError> {
        self.over(asked, runner, |graph, behind| self.walk(graph, behind))
    }

    /// Every way between what `asked` changes and the entry points, by the same index.
    pub fn traces(
        &self,
        asked: &Asked<'_>,
        runner: &dyn CommandRunner,
    ) -> Result<Traces, RunError> {
        self.over(asked, runner, |graph, behind| {
            Traces::of(&Above::of(graph), asked.head.clone(), self, behind)
        })
    }

    /// What `asked` adds or leaves behind without a caller outside tests, by this index of its base or of a commit shortly
    /// before that; `head` is that of its head, where there is one.
    pub fn uncalled(
        &self,
        asked: &Asked<'_>,
        head: Option<&Index>,
        runner: &dyn CommandRunner,
    ) -> Result<Vec<Uncalled>, RunError> {
        self.over(asked, runner, |graph, _| graph.uncalled(head))
    }

    /// What `tell` tells of the code at the head of `asked`, given how many commits this index is behind its base.
    fn over<T>(
        &self,
        asked: &Asked<'_>,
        runner: &dyn CommandRunner,
        tell: impl FnOnce(&Graph<'_>, u32) -> T,
    ) -> Result<T, RunError> {
        let diff = asked.diff(&asked.base, runner)?;
        let own = Change::read(&diff);
        let since;
        let differs = if self.commit == asked.base {
            Differs {
                change: own,
                moves: Change::whole(&diff),
                beside: None,
            }
        } else if self.commit == asked.head {
            Differs {
                change: own.after(),
                ..Differs::default()
            }
        } else {
            since = asked.diff(&self.commit, runner)?;
            Differs {
                change: Change::read(&since).only_with(&own),
                moves: Change::whole(&since),
                beside: Some(own),
            }
        };
        let read = match self.commit == asked.head {
            true => &differs.change,
            false => &differs.moves,
        };
        // Of those that another change changed, the ones in a language that the index knows.
        let kind = |file: &str| Path::new(file).extension().map(OsStr::to_owned);
        let kinds: HashSet<_> =
            self.items.iter().map(|item| kind(&item.at.file)).collect();
        let new = read.files.iter().filter(|(file, hunks)| {
            let known =
                differs.change.files.contains_key(*file) || kinds.contains(&kind(file));
            known && !hunks.gone
        });
        let head = Files {
            clone: asked.clone,
            commit: &asked.head,
            runner,
        };
        let texts = head.texts(new.map(|(file, _)| *file))?;
        let behind = match self.commit == asked.head {
            true => 0,
            false => asked.since(&self.commit, runner)?,
        };
        Ok(tell(
            &Graph::of(self, &differs, &texts, &asked.head),
            behind,
        ))
    }

    fn walk(&self, graph: &Graph<'_>, behind: u32) -> Reaches {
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
                open_end: ways.is_empty().then(|| above.open_end(start)).flatten(),
                ways,
            }
        });
        Reaches {
            index: self.commit.clone(),
            source: self.source,
            behind,
            changed: changed.collect(),
            gaps: above.gaps(),
        }
    }
}

/// What stands above the names that a change changes, read from the graph once.
pub(crate) struct Above<'g, 'i> {
    pub(crate) graph: &'g Graph<'i>,
    /// Who names each item, each caller once, by the surest of its calls; none for what does not stand above a changed
    /// name. By the item's number, since each search looks here at every step.
    callers: Vec<Option<Vec<Names>>>,
    /// The calls that the index knows and the base no longer has: who called, then whom.
    gone: BTreeSet<(u32, u32)>,
}

/// The next step from an item up to the entry point nearest to it; none where it is one itself.
type Nearest = HashMap<u32, Option<Names>>;

impl<'g, 'i> Above<'g, 'i> {
    pub(crate) fn of(graph: &'g Graph<'i>) -> Above<'g, 'i> {
        let mut callers: Vec<Option<Vec<Names>>> = vec![None; graph.count()];
        let mut gone = BTreeSet::new();
        let mut open: Vec<u32> = graph.starts().collect();
        while let Some(item) = open.pop() {
            if callers.get(item as usize).is_none_or(Option::is_some) {
                continue;
            }
            let mut surest: Vec<Names> = Vec::new();
            let known = graph.callers(item);
            gone.extend(known.gone.into_iter().map(|by| (by, item)));
            for names in known.names {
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
        Above {
            graph,
            callers,
            gone,
        }
    }

    /// What is missing, a sentence each: from the index, and of its calls since it was made.
    pub(crate) fn gaps(&self) -> Vec<String> {
        let name = |number: u32| self.graph.name(number);
        let gone = self.gone.first().map(|(by, item)| {
            let calls = match self.gone.len() {
                1 => "1 call is".to_owned(),
                calls => format!("{calls} calls are"),
            };
            format!(
                "{calls} gone since the index was made, such as that of `{}` in `{}`.",
                name(*item),
                name(*by)
            )
        });
        self.graph.gaps().into_iter().chain(gone).collect()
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

    /// The name of the first item from `start` up that the index does not hold and that no new line names: who calls it is
    /// not known. It may be `start` itself.
    pub(crate) fn open_end(&self, start: u32) -> Option<String> {
        let mut seen = HashSet::from([start]);
        let mut open = VecDeque::from([start]);
        while let Some(item) = open.pop_front() {
            let callers = self.callers(item);
            if callers.is_empty() && self.graph.is_beyond(item) {
                return Some(self.graph.name(item).to_owned());
            }
            open.extend(
                callers
                    .iter()
                    .map(|names| names.by)
                    .filter(|by| seen.insert(*by)),
            );
        }
        None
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
                    through.push(self.graph.step(names));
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
                step: self.graph.step(names),
                way: self.way(names, nearest),
            })
            .collect();
        callers.sort_by(|one, other| one.step.at.cmp(&other.step.at));
        callers
    }

    /// The shortest way that begins with `names`.
    fn way(&self, names: &Names, nearest: &Nearest) -> Option<Way> {
        let mut through = vec![self.graph.step(names)];
        let mut at = names.by;
        while let Some(names) = nearest.get(&at)? {
            through.push(self.graph.step(names));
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

impl Graph<'_> {
    fn known_as(&self, item: u32, kind: Kind, name: &str) -> Entry {
        Entry {
            kind,
            name: name.to_owned(),
            at: self.place(item),
        }
    }

    fn step(&self, names: &Names) -> Step {
        Step {
            name: self.name(names.by).to_owned(),
            at: Place {
                file: self.place(names.by).file,
                line: names.line,
            },
            body: self.body(names.by),
            unsure: names.how.unsure(),
        }
    }
}

impl<'d> Change<'d> {
    /// Itself as the lines after it tell it: for an index that knows them.
    fn after(mut self) -> Change<'d> {
        for hunk in self.files.values_mut().flat_map(|hunks| &mut hunks.parts) {
            hunk.old = hunk.new.clone();
        }
        self
    }

    /// Its hunks whose new lines `own` changes too.
    fn only_with(mut self, own: &Change<'d>) -> Change<'d> {
        self.gone.clone_from(&own.gone);
        self.files.retain(|file, _| own.files.contains_key(file));
        for (file, hunks) in &mut self.files {
            let own = own.files.get(file).map_or(&[][..], |own| &own.parts);
            for hunk in &mut hunks.parts {
                let meets = own.iter().any(|own| {
                    own.new.start <= hunk.new.end && hunk.new.start <= own.new.end
                });
                if !meets {
                    // Its lines still move those below them.
                    hunk.removed.clear();
                    hunk.added.clear();
                }
            }
        }
        self
    }
}

impl Asked<'_> {
    /// How many commits the base holds that `index` does not.
    fn since(&self, index: &Sha, runner: &dyn CommandRunner) -> Result<u32, RunError> {
        if *index == self.base {
            return Ok(0);
        }
        let range = format!("{index}..{}", self.base);
        let command = Command::git(["rev-list", "--count", &range, "--"], GIT)
            .cwd(self.clone)
            .env(Env::current().real().for_repo());
        let done = runner.run(&command)?.checked()?;
        Ok(String::from_utf8_lossy(&done.stdout)
            .trim()
            .parse()
            .unwrap_or(u32::MAX))
    }

    /// What git writes of all files between `from` and the head.
    fn diff(&self, from: &Sha, runner: &dyn CommandRunner) -> Result<String, RunError> {
        let fixed = [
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
        let ends = [from.as_str(), self.head.as_str(), "--"];
        let command = Command::git(fixed.iter().chain(&ends), GIT)
            .cwd(self.clone)
            .env(Env::current().real().for_repo());
        let done = runner.run(&command)?.checked()?;
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }
}
