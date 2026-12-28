//! The merged pull requests that nobody has read since, for a member with no row to work on.

use std::{
    cmp::Reverse,
    collections::{
        BTreeMap,
        BTreeSet,
    },
    fmt,
};

use co_core::{
    At,
    PrState,
    PullRequestRef,
    Sha,
    Work,
};
use co_store::{
    roster::Member,
    store::ReadStore,
    task::Tasks as _,
};
use jiff::{
    SignedDuration,
    Timestamp,
};

use crate::company::{
    Company,
    CompanyError,
};

/// How long after its merge a pull request is offered to a reader.
const OFFERED: SignedDuration = SignedDuration::from_hours(7 * 24);
/// How many of them a member sees.
const SHOWN: usize = 3;

/// A merged pull request that no new reader has judged.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadMerge {
    /// The id of a task that links it.
    pub task: String,
    /// The pull request.
    pub pr: PullRequestRef,
    /// The head its last verdict before the merge judged; none where it had none.
    pub sha: Option<Sha>,
}

/// The first of those a member can read, the one to read first at the top.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UnreadMerges(pub Vec<UnreadMerge>);

impl fmt::Display for UnreadMerges {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            return Ok(());
        }
        f.write_str("Or read one of these merged pull requests, which nobody has read since the merge:")?;
        self.0.iter().try_for_each(|UnreadMerge { task, pr, sha }| {
            write!(
                f,
                "\n- `co pr diff {pr}`, then `co verdict {task} {pr} --findings <file> --sha "
            )?;
            match sha {
                Some(sha) => write!(f, "{sha}`"),
                None => f.write_str("<its head>`"),
            }
        })
    }
}

/// What the tasks' logs hold of one merged pull request.
struct Merged<'t> {
    task: &'t str,
    at: At,
    /// Who linked it, or judged it before the merge: each member's id and, where a verdict has it, its staff name,
    /// which outlives the session.
    knew: BTreeSet<&'t str>,
    /// Who judged it since: the member's id and its staff name, empty where the verdict has none.
    since: Vec<(&'t str, &'t str)>,
    /// The last verdict before the merge: when, the head, and how many review groups that head needed.
    last: Option<(At, Option<&'t Sha>, usize)>,
}

impl Merged<'_> {
    /// How many review groups its head needed: the more, the sooner it is read.
    fn weight(&self) -> usize {
        self.last.map_or(0, |(_, _, groups)| groups)
    }

    /// Whether the member `id`, called `name`, linked it or judged it before the merge.
    fn known_to(&self, id: &str, name: &str) -> bool {
        self.knew.contains(id) || (!name.is_empty() && self.knew.contains(name))
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The merged pull requests to offer `member`: merged within [`OFFERED`], with no verdict since from a member who
    /// neither linked nor judged it before, `member` being such a one. Those whose head needed the most review groups
    /// come first, then the oldest.
    pub fn unread_merges(&self, member: &Member) -> Result<UnreadMerges, CompanyError> {
        let limits = self.build.limits_by(&self.config.routing)?;
        let store = self.store.as_ref();
        let from = store.now() - OFFERED;
        let tasks = store.tasks()?.tasks;
        let mut merged: BTreeMap<&PullRequestRef, Merged<'_>> = BTreeMap::new();
        for task in &tasks {
            for (name, settled) in &task.settled {
                let Some(pr) = name.pull_request() else {
                    continue;
                };
                if settled.body.state != PrState::Merged
                    || !task.prs.contains_key(pr)
                    || Timestamp::from(settled.at) < from
                {
                    continue;
                }
                let one = merged.entry(pr).or_insert_with(|| Merged {
                    task: &task.id,
                    at: settled.at,
                    knew: BTreeSet::new(),
                    since: Vec::new(),
                    last: None,
                });
                one.at = one.at.min(settled.at);
                one.knew.extend(task.prs.get(pr).map(String::as_str));
            }
        }
        for task in &tasks {
            for given in task.verdicts() {
                let Some(one) = given
                    .body
                    .subject
                    .pull_request()
                    .and_then(|pr| merged.get_mut(pr))
                else {
                    continue;
                };
                let (reader, name) =
                    (task.member_id(given.session), given.body.name.as_str());
                if given.at > one.at {
                    one.since.push((reader, name));
                    continue;
                }
                one.knew.extend(
                    [reader, name]
                        .into_iter()
                        .filter(|called| !called.is_empty()),
                );
                if one.last.is_none_or(|(at, ..)| at <= given.at) {
                    one.last = Some((
                        given.at,
                        given.body.sha.as_ref(),
                        given.body.required.len(),
                    ));
                }
            }
        }
        merged.retain(|pr, one| {
            one.since.iter().all(|(id, name)| one.known_to(id, name))
                && !one.known_to(&member.session, &member.name)
                && limits.over(&member.name, Work::Seat(pr)).is_none()
        });
        let mut unread: Vec<(&PullRequestRef, Merged<'_>)> = merged.into_iter().collect();
        unread.sort_by_key(|(_, one)| (Reverse(one.weight()), one.at));
        let shown = unread.into_iter().take(SHOWN).map(|(pr, one)| UnreadMerge {
            task: one.task.to_owned(),
            pr: pr.clone(),
            sha: one.last.and_then(|(_, sha, _)| sha.cloned()),
        });
        Ok(UnreadMerges(shown.collect()))
    }
}
