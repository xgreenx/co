//! The ways from what a change changes up to the entry points.

use crate::change::Change;
use crate::graph::{Graph, Names};
use crate::index::Index;
use crate::texts::Files;
use crate::traces::Traces;
use crate::{Asked, Caller, Changed, Entry, Kind, Place, Reaches, Step, Way};
use co_core::{Command, CommandRunner, RunError, Sha};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::time::Duration;

/// How long git may take for one diff.
const GIT: Duration = Duration::from_secs(20);

impl Index {
    /// What `asked` reaches, by this index of its head, its base or a commit shortly before that.
    pub fn reaches(&self, asked: &Asked<'_>, runner: &dyn CommandRunner) -> Result<Reaches, RunError> {
        self.over(asked, runner, |graph, behind| self.walk(graph, behind))
    }

    /// Every way between what `asked` changes and the entry points, by the same index.
    pub fn traces(&self, asked: &Asked<'_>, runner: &dyn CommandRunner) -> Result<Traces, RunError> {
        self.over(asked, runner, |graph, behind| {
            Traces::of(&Above::of(graph), asked.head.clone(), self.commit.clone(), behind)
        })
    }

    /// What `read` reads from the code at the head of `asked`, given how many commits this index is behind its base.
    fn over<T>(
        &self,
        asked: &Asked<'_>,
        runner: &dyn CommandRunner,
        read: impl FnOnce(&Graph<'_>, u32) -> T,
    ) -> Result<T, RunError> {
        let own = asked.diff(&asked.base, &[], runner)?;
        let own = Change::read(&own);
        let files: Vec<&str> = own.0.keys().copied().collect();
        let since;
        let change = if self.commit == asked.base {
            own
        } else if self.commit == asked.head {
            own.after()
        } else {
            since = asked.diff(&self.commit, &files, runner)?;
            Change::read(&since).only_with(&own)
        };
        let new = change
            .0
            .iter()
            .filter(|(_, hunks)| hunks.0.iter().any(|hunk| !hunk.added.is_empty()));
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
        Ok(read(&Graph::of(self, &change, &texts, &asked.head), behind))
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
                ways,
            }
        });
        Reaches {
            index: self.commit.clone(),
            behind,
            changed: changed.collect(),
            gaps: self.gaps.clone(),
        }
    }
}

/// What stands above the names that a change changes, read from the graph once.
pub(crate) struct Above<'g, 'i> {
    pub(crate) graph: &'g Graph<'i>,
    /// Who names each item, each caller once, by the surest of its calls.
    callers: HashMap<u32, Vec<Names>>,
}

/// The next step from an item up to the entry point nearest to it; none where it is one itself.
type Nearest = HashMap<u32, Option<Names>>;

impl<'g, 'i> Above<'g, 'i> {
    pub(crate) fn of(graph: &'g Graph<'i>) -> Above<'g, 'i> {
        let mut callers: HashMap<u32, Vec<Names>> = HashMap::new();
        let mut open: Vec<u32> = graph.starts().collect();
        while let Some(item) = open.pop() {
            if callers.contains_key(&item) {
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
            callers.insert(item, surest);
        }
        Above { graph, callers }
    }

    /// Everything above the changed names, those included.
    pub(crate) fn items(&self) -> impl Iterator<Item = u32> {
        self.callers.keys().copied()
    }

    /// Who names `item`, each caller once.
    pub(crate) fn callers(&self, item: u32) -> &[Names] {
        self.callers.get(&item).map_or(&[], Vec::as_slice)
    }

    /// Who is named by each item, with how.
    pub(crate) fn below(&self) -> HashMap<u32, Vec<(u32, Names)>> {
        let mut below: HashMap<u32, Vec<(u32, Names)>> = HashMap::new();
        for (item, callers) in &self.callers {
            for names in callers {
                below.entry(names.by).or_default().push((*item, *names));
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
        for entry in self.items().filter(|item| self.graph.entry(*item).is_some()) {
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
        // Each item above, with the one below it on its way and how it names that one.
        let mut below: HashMap<u32, (u32, Names)> = HashMap::new();
        let mut near = HashMap::from([(start, 0)]);
        let mut open = BinaryHeap::from([Reverse((0, start))]);
        while let Some(Reverse((far, item))) = open.pop() {
            if near.get(&item) != Some(&far) {
                continue;
            }
            if let Some((kind, name, tested)) = self.graph.entry(item)
                && arrived.insert((kind, name))
            {
                let mut through = Vec::new();
                let mut at = item;
                while let Some((next, names)) = below.get(&at) {
                    through.push(self.graph.step(names));
                    at = *next;
                }
                through.reverse();
                let entry = self.graph.known_as(item, kind, name);
                ways.push(Way { entry, through, tested });
            }
            for names in self.callers(item) {
                let far = far + names.how.steps();
                if near.get(&names.by).is_none_or(|known| far < *known) {
                    near.insert(names.by, far);
                    below.insert(names.by, (item, *names));
                    open.push(Reverse((far, names.by)));
                }
            }
        }
        (ways, below.len())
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
        Some(Way { entry, through, tested })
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
        for hunk in self.0.values_mut().flat_map(|hunks| &mut hunks.0) {
            hunk.old = hunk.new.clone();
        }
        self
    }

    /// Its hunks whose new lines `own` changes too.
    fn only_with(mut self, own: &Change<'_>) -> Change<'d> {
        for (file, hunks) in &mut self.0 {
            let own = own.0.get(file).map_or(&[][..], |own| &own.0);
            for hunk in &mut hunks.0 {
                let meets = own
                    .iter()
                    .any(|own| own.new.start <= hunk.new.end && hunk.new.start <= own.new.end);
                if !meets {
                    // Its lines still move those below them.
                    hunk.removed.clear();
                    hunk.added.clear();
                } else {
                    let theirs = |line: &u32| !own.iter().any(|own| own.new.contains(line));
                    hunk.others = hunk.new.clone().filter(theirs).collect();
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
        let command = Command::git(["rev-list", "--count", &range, "--"], GIT).cwd(self.clone);
        let done = runner.run(&command)?.checked()?;
        Ok(String::from_utf8_lossy(&done.stdout).trim().parse().unwrap_or(u32::MAX))
    }

    /// What git writes of `files` between `from` and the head, all files where none are named.
    fn diff(&self, from: &Sha, files: &[&str], runner: &dyn CommandRunner) -> Result<String, RunError> {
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
        let command = Command::git(fixed.iter().chain(&ends).chain(files), GIT).cwd(self.clone);
        let done = runner.run(&command)?.checked()?;
        Ok(String::from_utf8_lossy(&done.stdout).into_owned())
    }
}
