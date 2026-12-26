//! The ways from what a change changes up to the entry points.

use crate::change::Change;
use crate::graph::{Caller, Graph};
use crate::index::Index;
use crate::{Answer, Asked, Changed, Entry, Place, Reaches, Step, Way, texts};
use co_core::{Command, CommandRunner, RunError, Sha};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap};
use std::time::{Duration, Instant};

/// How long git may take for one diff.
const GIT: Duration = Duration::from_secs(20);
/// How long the walk may take over all names; the rest are left out.
const WALK: Duration = Duration::from_secs(2);

impl Index {
    /// What `asked` reaches, by this index of its base or of a commit shortly before it.
    pub fn reaches(&self, asked: &Asked<'_>, runner: &dyn CommandRunner) -> Result<Answer, RunError> {
        let own = asked.diff(&asked.base, &[], runner)?;
        let own = Change::read(&own);
        let files: Vec<&str> = own.0.keys().copied().collect();
        let since;
        let change = if self.commit == asked.base {
            own
        } else {
            since = asked.diff(&self.commit, &files, runner)?;
            Change::read(&since).only_with(&own)
        };
        let new = change
            .0
            .iter()
            .filter(|(_, hunks)| hunks.0.iter().any(|hunk| !hunk.added.is_empty()));
        let texts = texts::read(asked.clone, &asked.head, new.map(|(file, _)| *file), runner)?;
        let behind = asked.since(&self.commit, runner)?;
        Ok(Answer::Reaches(self.walk(&Graph::of(self, &change, &texts), behind)))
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
            reaches.changed.push(Changed {
                name,
                at: graph.place(start),
                ways: graph.ways(start),
            });
        }
        reaches
    }
}

impl Graph<'_> {
    /// The shortest way from `start` to each entry point above it, the shortest first.
    fn ways(&self, start: u32) -> Vec<Way> {
        // By item: the one below it on its way, and how it names that one.
        let mut below: HashMap<u32, (u32, Caller)> = HashMap::new();
        let mut near = HashMap::from([(start, 0)]);
        let mut open = BinaryHeap::from([Reverse((0, start))]);
        let mut ways: Vec<Way> = Vec::new();
        while let Some(Reverse((far, number))) = open.pop() {
            if near.get(&number) != Some(&far) {
                continue;
            }
            if let Some((kind, name, tested)) = self.entry(number)
                && !ways.iter().any(|way| way.entry.kind == kind && way.entry.name == name)
            {
                ways.push(Way {
                    entry: Entry {
                        kind,
                        name: name.to_owned(),
                        at: self.place(number),
                    },
                    through: self.steps(number, &below),
                    tested,
                });
            }
            for caller in self.callers(number) {
                let far = far + caller.how.steps();
                if near.get(&caller.by).is_none_or(|known| far < *known) {
                    near.insert(caller.by, far);
                    below.insert(caller.by, (number, caller));
                    open.push(Reverse((far, caller.by)));
                }
            }
        }
        ways
    }

    /// Each caller on the way up to `entry`, that one last.
    fn steps(&self, entry: u32, below: &HashMap<u32, (u32, Caller)>) -> Vec<Step> {
        let mut steps = Vec::new();
        let mut at = entry;
        while let Some((next, caller)) = below.get(&at) {
            steps.push(Step {
                name: self.name(at).to_owned(),
                at: Place {
                    file: self.place(at).file,
                    line: caller.line,
                },
                unsure: caller.how.unsure(),
            });
            at = *next;
        }
        steps.reverse();
        steps
    }
}

impl<'d> Change<'d> {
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
