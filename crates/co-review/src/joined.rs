//! What joining spares: the pieces that went into a pull request after its link, with the reviews and the runs of CI that each
//! would have had in a request of its own.

use std::{
    collections::{
        BTreeMap,
        HashMap,
    },
    fmt,
    sync::Arc,
};

use co_core::{
    At,
    Body,
    PrState,
    PullRequestRef,
    Repo,
};
use co_store::task::Task;

use crate::last_row::count;

/// What joining spared in one repository.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Spared {
    /// The requests that took a piece in.
    pub requests: usize,
    /// The pieces they took in: each row of a request but its first and those that its link brought with that one.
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
                let pieces: Vec<_> =
                    rows.joined().filter(|(_, at)| *at >= since).collect();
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

    /// The requests of `task` that a change of somebody else than their author went into after their link, by the rows' last
    /// takes, each with when. `tasks` are all, of which one may have joined its row to another's request.
    pub(crate) fn from_others<'t>(
        task: &'t Task,
        tasks: &'t [Arc<Task>],
    ) -> Vec<(&'t PullRequestRef, At)> {
        let mut pieces = Vec::new();
        for (pr, rows) in Carried::of(task).0 {
            let own = rows.joined().map(|(row, at)| (task, row, at));
            pieces.extend(own.map(|piece| (pr, piece)));
        }
        for other in tasks
            .iter()
            .map(Arc::as_ref)
            .filter(|one| one.id != task.id)
        {
            for (name, rows) in &other.joins {
                let Some(pr) = other.shown_by(name) else {
                    continue;
                };
                let rows = rows.iter().map(|(row, mark)| (other, &**row, mark.at));
                pieces.extend(rows.map(|piece| (pr, piece)));
            }
        }
        let by_another =
            |(pr, (of, row, at)): (&'t PullRequestRef, (&Task, &str, At))| {
                let author = task.prs.get(pr)?;
                let author = task.names.get(author).unwrap_or(author);
                let taker = &of.row_takes.get(row)?.name;
                (taker != author).then_some((pr, at))
            };
        pieces.into_iter().filter_map(by_another).collect()
    }

    /// Whether `pr` ended as `state`.
    fn ended(task: &Task, pr: &PullRequestRef, state: PrState) -> bool {
        task.settled
            .get(pr)
            .is_some_and(|end| end.body.state == state)
    }

    /// When each other member first gave a verdict on `pr` in a seat, by position; a second one there counts no more.
    fn reviewers(task: &Task, pr: &PullRequestRef) -> impl Iterator<Item = At> {
        let mut first = BTreeMap::new();
        for entry in task.thread(&pr.into()) {
            let member = task.member_id(&entry.event.session);
            if let Some(verdict) = entry.counted()
                && task.self_reviewer(pr) != Some(member)
            {
                first
                    .entry((member, verdict.role.as_str()))
                    .or_insert(entry.event.at);
            }
        }
        first.into_values()
    }
}

/// The rows of a request.
#[derive(Default)]
struct Rows<'t> {
    /// Those that it is for.
    now: Vec<&'t str>,
    /// Each that it ever was for, by when the log first named it, where it was joined to it; none where the request began
    /// with it.
    since: BTreeMap<&'t str, Option<At>>,
}

impl<'t> Rows<'t> {
    /// Those that were joined to it, and when.
    fn joined(&self) -> impl Iterator<Item = (&'t str, At)> {
        self.now
            .iter()
            .filter_map(|row| Some((*row, (*self.since.get(row)?)?)))
    }
}

/// The rows of each request of a task.
struct Carried<'t>(BTreeMap<&'t PullRequestRef, Rows<'t>>);

impl<'t> Carried<'t> {
    fn of(task: &'t Task) -> Carried<'t> {
        let mut carried = BTreeMap::<_, Rows<'_>>::new();
        // The request that a member links, until they record anything but its rows and what taking those writes.
        let mut links = HashMap::new();
        for event in &task.events {
            let by = event.session.as_str();
            let link = links.remove(by);
            match &event.body {
                body @ (Body::PrLinked(_) | Body::ChangeShown(_)) => {
                    links.extend(task.links(body).map(|pr| (by, pr)));
                }
                Body::PrRow(named) => {
                    let Some(pr) = named.url.of(task).link() else {
                        continue;
                    };
                    let rows = carried.entry(pr).or_default();
                    let links_it = link == Some(pr);
                    if links_it {
                        links.insert(by, pr);
                    }
                    let begins = links_it || rows.since.is_empty();
                    rows.now = named
                        .beside
                        .iter()
                        .chain([&named.row])
                        .map(String::as_str)
                        .collect();
                    for row in &rows.now {
                        rows.since
                            .entry(row)
                            .or_insert((!begins).then_some(event.at));
                    }
                }
                Body::Taken(_) | Body::StepTaken(_) => {
                    links.extend(link.map(|link| (by, link)))
                }
                Body::PrRowLeft(left) => {
                    let Some(pr) = left.url.of(task).link() else {
                        continue;
                    };
                    let rows = carried.entry(pr).or_default();
                    rows.now.retain(|row| *row != left.row);
                }
                _ => {}
            }
        }
        Carried(carried)
    }

    /// Whether others had reviewed `row` in another request of its repository than `into`, one that did not merge, before it
    /// went into that `at` this moment.
    fn was_reviewed(
        &self,
        task: &Task,
        into: &PullRequestRef,
        row: &str,
        at: At,
    ) -> bool {
        let mut own = self.0.iter().filter(|(pr, rows)| {
            **pr != into
                && pr.repo == into.repo
                && rows.now.contains(&row)
                && !Joined::ended(task, pr, PrState::Merged)
        });
        own.any(|(pr, _)| Joined::reviewers(task, pr).any(|given| given <= at))
    }
}

impl fmt::Display for Joined {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (repo, spared) in &self.0 {
            writeln!(
                f,
                "{repo}: {} carried {}, which spared {} and {} of ci",
                count(spared.requests, "request"),
                count(spared.pieces, "joined piece"),
                count(spared.reviews, "review"),
                count(spared.runs, "run"),
            )?;
        }
        Ok(())
    }
}
