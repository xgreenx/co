//! What joining spares: the pieces that went into another's pull request, with the reviews and the runs of CI that each
//! would have had in a request of its own.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::sync::Arc;

use co_core::{At, Body, PrState, PullRequestRef, Repo};
use co_store::task::Task;

/// What joining spared in one repository.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spared {
    /// The requests that took a piece in.
    pub requests: usize,
    /// The pieces they took in: each row of a request beyond its first.
    pub pieces: usize,
    /// The reviews that these did not have: for each piece as many as the request that took it in has, but none for a
    /// piece that others had reviewed in an earlier request.
    pub reviews: usize,
    /// The runs of CI that these did not have, one for each such piece.
    pub runs: usize,
}

/// What joining spared since a moment, by repository. Prints a line for each, and nothing where nobody joined.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Joined(pub BTreeMap<Repo, Spared>);

impl Joined {
    /// By the logs of `tasks`, from `since` on.
    pub fn of(tasks: &[Arc<Task>], since: At) -> Joined {
        let mut joined = Joined::default();
        for task in tasks {
            let carried = Carried::of(task);
            // One that closed unmerged was joined itself, and its rows went along.
            for (pr, rows) in carried
                .0
                .iter()
                .filter(|(pr, _)| !Joined::ended(task, pr, PrState::Closed))
            {
                let pieces: Vec<_> = rows.iter().skip(1).filter(|(_, at)| *at >= since).collect();
                if pieces.is_empty() {
                    continue;
                }
                let alone = pieces
                    .iter()
                    .filter(|(row, at)| !carried.was_reviewed(task, pr, row, *at));
                let alone = alone.count();
                let spared = joined.0.entry(pr.repo.clone()).or_default();
                spared.requests += 1;
                spared.pieces += pieces.len();
                spared.reviews += alone * Joined::reviewers(task, pr).count();
                spared.runs += alone;
            }
        }
        joined
    }

    /// Whether `pr` ended as `state`.
    fn ended(task: &Task, pr: &PullRequestRef, state: PrState) -> bool {
        task.settled.get(pr).is_some_and(|end| end.body.state == state)
    }

    /// When each other member first gave a verdict on `pr` in a seat, by position; a second one there counts no more.
    fn reviewers(task: &Task, pr: &PullRequestRef) -> impl Iterator<Item = At> {
        let mut first = BTreeMap::new();
        for entry in task.thread(&pr.into()) {
            let member = task.member_id(&entry.event.session);
            if let Some(verdict) = entry.verdict().filter(|verdict| verdict.beside.is_none())
                && task.self_reviewer(pr) != Some(member)
            {
                first.entry((member, verdict.role.as_str())).or_insert(entry.event.at);
            }
        }
        first.into_values()
    }
}

/// The rows that each request of a task is for, the first one first, each with when the log named it.
struct Carried<'t>(BTreeMap<&'t PullRequestRef, Vec<(&'t str, At)>>);

impl<'t> Carried<'t> {
    fn of(task: &'t Task) -> Carried<'t> {
        let mut carried = BTreeMap::<_, Vec<(&str, At)>>::new();
        for event in &task.events {
            match &event.body {
                Body::PrRow(named) => {
                    let all: Vec<&str> = named.beside.iter().chain([&named.row]).map(String::as_str).collect();
                    let rows = carried.entry(&named.url).or_default();
                    rows.retain(|(row, _)| all.contains(row));
                    let had: BTreeSet<&str> = rows.iter().map(|(row, _)| *row).collect();
                    rows.extend(
                        all.into_iter()
                            .filter(|row| !had.contains(row))
                            .map(|row| (row, event.at)),
                    );
                }
                Body::PrRowLeft(left) => {
                    let rows = carried.entry(&left.url).or_default();
                    rows.retain(|(row, _)| *row != left.row);
                }
                _ => {}
            }
        }
        Carried(carried)
    }

    /// Whether others had reviewed `row` in another request of its repository than `into`, one that did not merge, before it
    /// went into that `at` this moment.
    fn was_reviewed(&self, task: &Task, into: &PullRequestRef, row: &str, at: At) -> bool {
        let had = |rows: &[(&str, At)]| rows.iter().any(|(one, _)| *one == row);
        let mut own = self.0.iter().filter(|(pr, rows)| {
            **pr != into && pr.repo == into.repo && had(rows) && !Joined::ended(task, pr, PrState::Merged)
        });
        own.any(|(pr, _)| Joined::reviewers(task, pr).any(|given| given <= at))
    }
}

impl fmt::Display for Joined {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let counted = |count: usize, one: &str| match count {
            1 => format!("1 {one}"),
            _ => format!("{count} {one}s"),
        };
        for (repo, spared) in &self.0 {
            writeln!(
                f,
                "{repo}: {} carried {}, which spared {} and {} of ci",
                counted(spared.requests, "request"),
                counted(spared.pieces, "joined piece"),
                counted(spared.reviews, "review"),
                counted(spared.runs, "run"),
            )?;
        }
        Ok(())
    }
}
