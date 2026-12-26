//! The ways from what a change changes up to the entry points.

use crate::change::Change;
use crate::graph::{Graph, Names};
use crate::index::Index;
use crate::{Answer, Asked, Caller, Changed, Entry, Place, Reaches, Step, Way, texts};
use co_core::{Command, CommandRunner, RunError, Sha};
use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, HashMap};
use std::time::{Duration, Instant};

/// How long git may take for one diff.
const GIT: Duration = Duration::from_secs(20);
/// How long the walk may take over all names; the rest are left out.
const WALK: Duration = Duration::from_secs(2);

impl Index {
    /// What `asked` reaches, by this index of its head, its base or a commit shortly before that.
    pub fn reaches(&self, asked: &Asked<'_>, runner: &dyn CommandRunner) -> Result<Answer, RunError> {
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
        let texts = texts::read(asked.clone, &asked.head, new.map(|(file, _)| *file), runner)?;
        let behind = match self.commit == asked.head {
            true => 0,
            false => asked.since(&self.commit, runner)?,
        };
        Ok(Answer::Reaches(
            self.walk(&Graph::of(self, &change, &texts, &asked.head), behind),
        ))
    }

    fn walk(&self, graph: &Graph<'_>, behind: u32) -> Reaches {
        let begun = Instant::now();
        let mut reaches = Reaches {
            index: self.commit.clone(),
            behind,
            changed: Vec::new(),
            left_out: Vec::new(),
        };
        for start in graph.starts() {
            let name = graph.name(start).to_owned();
            if begun.elapsed() > WALK {
                reaches.left_out.push(name);
                continue;
            }
            let above = Above::of(graph, start, false);
            reaches.changed.push(Changed {
                name,
                new: graph.is_new(start),
                at: graph.place(start),
                body: graph.body(start),
                callers: graph.direct(start),
                above: above.below.len(),
                ways: above.ways,
            });
        }
        reaches
    }
}

/// What stands above an item.
struct Above<'g, 'i> {
    graph: &'g Graph<'i>,
    /// Each item above, with the one below it on its way and how it names that one.
    below: HashMap<u32, (u32, Names)>,
    /// The shortest way to each entry point, the shortest first.
    ways: Vec<Way>,
}

impl<'g, 'i> Above<'g, 'i> {
    /// All above `start`, or no more than it takes to find the `nearest` entry point.
    fn of(graph: &'g Graph<'i>, start: u32, nearest: bool) -> Above<'g, 'i> {
        let mut above = Above {
            graph,
            below: HashMap::new(),
            ways: Vec::new(),
        };
        let mut near = HashMap::from([(start, 0)]);
        let mut open = BinaryHeap::from([Reverse((0, start))]);
        while let Some(Reverse((far, number))) = open.pop() {
            if near.get(&number) != Some(&far) {
                continue;
            }
            above.arrive(number);
            if nearest && !above.ways.is_empty() {
                break;
            }
            for names in graph.callers(number) {
                let far = far + names.how.steps();
                if near.get(&names.by).is_none_or(|known| far < *known) {
                    near.insert(names.by, far);
                    above.below.insert(names.by, (number, names));
                    open.push(Reverse((far, names.by)));
                }
            }
        }
        above
    }

    /// Takes in the way to `number`, where that is an entry point with none yet.
    fn arrive(&mut self, number: u32) {
        let Some((kind, name, tested)) = self.graph.entry(number) else {
            return;
        };
        if self
            .ways
            .iter()
            .any(|way| way.entry.kind == kind && way.entry.name == name)
        {
            return;
        }
        let entry = Entry {
            kind,
            name: name.to_owned(),
            at: self.graph.place(number),
        };
        let through = self.steps(number);
        self.ways.push(Way { entry, through, tested });
    }

    /// Each caller on the way up to `entry`, that one last.
    fn steps(&self, entry: u32) -> Vec<Step> {
        let mut steps = Vec::new();
        let mut at = entry;
        while let Some((next, names)) = self.below.get(&at) {
            steps.push(self.graph.step(names));
            at = *next;
        }
        steps.reverse();
        steps
    }
}

impl Graph<'_> {
    /// Everything that names `start`, by file and line, each with its shortest way.
    fn direct(&self, start: u32) -> Vec<Caller> {
        let mut seen = BTreeSet::new();
        let names = self.callers(start).into_iter().filter(|names| seen.insert(names.by));
        let mut callers: Vec<Caller> = names
            .map(|names| {
                let step = self.step(&names);
                let way = Above::of(self, names.by, true).ways.pop().map(|mut way| {
                    way.through.insert(0, step.clone());
                    way
                });
                Caller { step, way }
            })
            .collect();
        callers.sort_by(|one, other| one.step.at.cmp(&other.step.at));
        callers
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
