//! The decisions that hold for a task or a wider level, those that are over, and the task's page of them.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    sync::LazyLock,
};

use co_core::{
    DecisionId,
    EveryLine,
    company::OWNER,
};
use co_store::task::{
    Task,
    TaskFile,
    Tasks,
};

use super::{
    Decision,
    Hold,
    Ledger,
    Level,
    Moment,
    Over,
    Reach,
    RowName,
    asker::{
        Nearness,
        Work,
    },
};

use crate::projects::Projects;

/// A task's page of its decisions, in its folder: a print for people, which co never reads.
pub const PAGE: TaskFile = TaskFile::Decisions;

/// The sentence that stands once above each list of decisions that hold.
pub static WORDS_DECIDE: LazyLock<String> = LazyLock::new(|| {
    format!(
        "{OWNER}'s words decide, not the summary: before a merge, a release, a key, money or a deletion, read them with \
         `co decision show <id>`."
    )
});

/// A decision that holds, with its reach.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Held<'l> {
    /// The decision.
    pub decision: &'l Decision,
    /// For whom it holds, and until when.
    pub reach: &'l Reach,
}

/// The decisions of a task or a wider level at a moment, each list in the order they were recorded.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Holding<'l> {
    /// Its own that hold.
    pub own: Vec<Held<'l>>,
    /// For a task, those that hold for its repositories, for their projects and for the company.
    pub wider: Vec<Held<'l>>,
    /// Its own that are over, and why.
    pub over: Vec<(&'l Decision, Over)>,
    /// How many recorded in the task nobody has sorted.
    pub unsorted: usize,
}

impl Ledger {
    /// The decisions of `task` at `moment`, and the wider ones that touch it.
    pub fn holding<'l>(
        &'l self,
        task: &Task,
        projects: &Projects,
        moment: &Moment<'_, impl Tasks + ?Sized>,
    ) -> Holding<'l> {
        let work = Work::of([task], projects);
        let mut holding = Holding::default();
        for decision in self.every().into_values() {
            let of_task = match &decision.reach {
                Some(reach) => match work.near(reach.level()) {
                    Nearness::Task => true,
                    Nearness::Elsewhere => false,
                    Nearness::Repository | Nearness::Project | Nearness::Company => {
                        if self.hold(decision, moment) == Hold::Holds {
                            holding.wider.push(Held { decision, reach });
                        }
                        false
                    }
                },
                None => decision.task.as_deref() == Some(task.id.as_str()),
            };
            if of_task {
                holding.take(decision, self.hold(decision, moment));
            }
        }
        holding
    }

    /// The decisions that are not over at `moment`, by each task they were recorded in or hold for alone, in the order
    /// they were recorded. One that nobody has sorted is among them.
    pub fn standing_by_task(
        &self,
        moment: &Moment<'_, impl Tasks + ?Sized>,
    ) -> BTreeMap<&str, Vec<&Decision>> {
        let mut standing: BTreeMap<&str, Vec<&Decision>> = BTreeMap::new();
        for decision in self.current() {
            if matches!(self.hold(decision, moment), Hold::Over(_)) {
                continue;
            }
            let tasks: BTreeSet<&str> =
                [decision.task.as_deref(), decision.reaches_only()]
                    .into_iter()
                    .flatten()
                    .collect();
            for task in tasks {
                standing.entry(task).or_default().push(decision);
            }
        }
        standing
    }

    /// The decisions of `level` alone at `moment`: a repository, a project, the company, or a task's same rows.
    pub fn holding_for<'l>(
        &'l self,
        level: &Level,
        moment: &Moment<'_, impl Tasks + ?Sized>,
    ) -> Holding<'l> {
        let mut holding = Holding::default();
        for decision in self.every().into_values() {
            if decision
                .reach
                .as_ref()
                .is_some_and(|reach| reach.level() == level)
            {
                holding.take(decision, self.hold(decision, moment));
            }
        }
        holding
    }
}

impl<'l> Holding<'l> {
    fn take(&mut self, decision: &'l Decision, hold: Hold) {
        match (hold, &decision.reach) {
            (Hold::Holds, Some(reach)) => self.own.push(Held { decision, reach }),
            (Hold::Over(why), _) => self.over.push((decision, why)),
            (Hold::Holds | Hold::Unsorted, _) => self.unsorted += 1,
        }
    }

    /// Those of its own that a member with `rows` follows: the rows' and the whole task's.
    pub fn for_rows(&self, rows: &[RowName]) -> impl Iterator<Item = &Held<'l>> {
        self.own.iter().filter(move |held| held.is_for(rows))
    }

    /// The decision `id` where it holds for a member with `rows`, a wider one too.
    pub fn holds_for(&self, id: DecisionId, rows: &[RowName]) -> Option<&'l Decision> {
        let mut holding = self
            .for_rows(rows)
            .chain(&self.wider)
            .map(|held| held.decision);
        holding.find(|decision| decision.id == id)
    }

    /// How many of its own hold for other rows alone.
    pub fn beside(&self, rows: &[RowName]) -> usize {
        self.own.iter().filter(|held| !held.is_for(rows)).count()
    }

    /// How many wider ones hold, by level, in the order each level first comes.
    pub fn wider_counts(&self) -> Vec<(&'l Level, usize)> {
        let mut counts: Vec<(&Level, usize)> = Vec::new();
        for held in &self.wider {
            match counts
                .iter_mut()
                .find(|(level, _)| *level == held.reach.level())
            {
                Some((_, count)) => *count += 1,
                None => counts.push((held.reach.level(), 1)),
            }
        }
        counts
    }

    /// The text of [`PAGE`] for `task`: what holds with the owner's words, the wider
    /// ones a line each, and what is over.
    pub fn page(&self, task: &Task) -> String {
        let mut page = vec![
            format!("# {OWNER}'s decisions for {} {}", task.id, task.title),
            String::new(),
            format!(
                "co writes this page. What holds now: `co decision list {}`.",
                task.id
            ),
            String::new(),
            format!("## Holding: {}", self.own.len()),
            String::new(),
        ];
        for held in &self.own {
            page.push(format!("- {}", held.line()));
            page.extend(
                held.decision
                    .words
                    .every_line()
                    .iter()
                    .map(|line| format!("  > {line}")),
            );
        }
        let company = self
            .wider
            .iter()
            .filter(|held| *held.reach.level() == Level::Company)
            .count();
        if !self.wider.is_empty() {
            page.extend([
                String::new(),
                format!("## Wider: {}", self.wider.len()),
                String::new(),
            ]);
            let named = self
                .wider
                .iter()
                .filter(|held| *held.reach.level() != Level::Company);
            page.extend(named.map(|held| format!("- {}", held.line())));
            if company > 0 {
                page.push(format!(
                    "- For the company: {company}, `co decision list --for company` prints them."
                ));
            }
        }
        if !self.over.is_empty() {
            page.extend([
                String::new(),
                format!("## Over: {}", self.over.len()),
                String::new(),
            ]);
            let over = self.over.iter();
            page.extend(
                over.map(|(decision, why)| format!("- {} ({why})", decision.settled())),
            );
        }
        if self.unsorted > 0 {
            page.extend([
                String::new(),
                format!("Not sorted yet: {}. `co recall` finds them.", self.unsorted),
            ]);
        }
        page.push(String::new());
        page.join("\n")
    }
}

impl Held<'_> {
    /// Its line in a list: the id, the day, what it settles, for whom and until when, never the owner's words.
    pub fn line(&self) -> String {
        format!(
            "{} ({}; {})",
            self.decision.settled(),
            self.reach.level(),
            self.reach.ends()
        )
    }

    fn is_for(&self, rows: &[RowName]) -> bool {
        match self.reach.level() {
            Level::Task { rows: own, .. } => {
                own.is_empty() || own.iter().any(|row| rows.contains(row))
            }
            _ => true,
        }
    }
}

impl Decision {
    /// The id, the day and what it settles.
    pub(crate) fn settled(&self) -> String {
        format!("{} {}: {}", self.id, self.said.short(), self.settles)
    }
}
