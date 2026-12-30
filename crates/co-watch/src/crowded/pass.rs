//! The pass over the open requests and over the line for a place: who hears of a place, and which open requests are to be
//! joined.

use std::{
    collections::{
        BTreeMap,
        BTreeSet,
    },
    io,
    sync::Arc,
    time::Duration,
};

use co_core::{
    At,
    PullRequestRef,
    Repo,
    Sha,
    ShortSha as _,
};
use co_github::{
    GitHubError,
    MainRow,
    OpenPull,
    Untold,
    crowd::{
        Few,
        JoinLimits,
    },
    github::GitHub,
};
use co_messages::messages::record::Wake;
use co_store::order::Subtask;
use jiff::{
    SignedDuration,
    Timestamp,
};
use serde::{
    Deserialize,
    Serialize,
};

use super::{
    Crowd,
    HoldsUp,
    Look,
    RowPlans,
    Stands,
};
use crate::{
    duty::{
        Duty,
        News,
        PassError,
        Tell,
        To,
    },
    placeline::{
        Finished,
        KEPT,
        Places,
        Tip,
    },
};

/// How often the duty looks.
const PACE: Duration = Duration::from_secs(10 * 60);

/// How long after it was added a run keeps the place of its draft at most: one may stand as going on though it is over.
const RUN_KEEPS: SignedDuration = SignedDuration::from_hours(1);

impl<G: GitHub> Crowd<G> {
    /// Takes out of the line what needs no place of `repo` any more, by its `open` requests and the cancelled rows. A
    /// request that its author made a draft again gives its place back at `now`, and stands in line for another.
    pub(crate) fn let_go(
        &self,
        repo: &Repo,
        open: &[OpenPull],
        now: Timestamp,
    ) -> Result<(), PassError> {
        let drafts = self.pulls.made_drafts(open);
        if !drafts.is_empty() {
            let back = self.staff.read(|index, roster| {
                let back = drafts.into_iter().filter_map(|one| {
                    let author = roster.goes_on(index.open(), &one.pr)?;
                    let tip = Tip {
                        branch: one.branch.clone(),
                        head: one.commits.last()?.clone(),
                    };
                    let of = (&one.change(), Some(one.lines));
                    Some(Finished {
                        own: Some(one.pr.clone()),
                        ..Finished::of(author, repo, tip, of, now.into())
                    })
                });
                back.collect::<Vec<Finished>>()
            })?;
            for finished in back {
                self.line.gives_back(finished);
            }
        }
        Ok(self.staff.read(|index, _| {
            let cancelled = |row: &Subtask| {
                let task = index.task(&row.task);
                task.is_some_and(|task| task.cancelled.contains_key(&row.row))
            };
            self.line.let_go(repo, open, cancelled);
        })?)
    }

    /// Settles each push to a draft in the line of `repo`, by its `open` requests: one that only took the base in leaves it
    /// where it stands. One that GitHub does not tell of yet waits for the next look.
    pub(crate) fn settle_pushes(&self, repo: &Repo, open: &[OpenPull]) {
        for (one, before) in self.line.pushed(repo) {
            let draft = open
                .iter()
                .find(|draft| Some(&draft.pr) == one.own.as_ref());
            let Some(draft) =
                draft.filter(|draft| draft.commits.last() == Some(&one.tip.head))
            else {
                continue;
            };
            match self.only_took_base(draft, &before) {
                Ok(only_took) => self.line.settle(&one, only_took),
                Err(error) => {
                    tracing::warn!(pr = %draft.pr, %error, "crowded: what a push to a draft in line brought did not read");
                }
            }
        }
    }

    /// Whether all that `draft` holds since `before` are merges of what it goes into, whose own commits it does not list.
    fn only_took_base(
        &self,
        draft: &OpenPull,
        before: &Sha,
    ) -> Result<bool, GitHubError> {
        let held = &draft.commits;
        let Some(at) = held.iter().position(|commit| commit == before) else {
            return Ok(false);
        };
        for commit in &held[at + 1..] {
            let parents = self.pulls.github.parents(&draft.pr.repo, commit)?;
            if !matches!(parents.as_slice(), [_, theirs] if !held.contains(theirs)) {
                return Ok(false);
            }
        }
        Ok(true)
    }

    /// Until when the runs at `head` of `repo` that were added at `since` or later moved it: to their end, or to `now` for one
    /// that waits or goes on, and none keeps a place for longer than [`RUN_KEEPS`]. None where there is none.
    fn last_run(&self, repo: &Repo, head: &Sha, since: At, now: Timestamp) -> Option<At> {
        let runs = self.runs.as_ref()?;
        let added = runs.added_since(since).inspect_err(|error| {
            tracing::warn!(%error, "crowded: which runs keep a place did not read");
        });
        let own = added.ok()?.into_iter().filter(|run| {
            run.what.repo.as_ref() == Some(repo) && run.what.commit.as_ref() == Some(head)
        });
        own.filter_map(|run| {
            let goes = || runs.one(run.id).is_ok_and(|seen| seen.state.open());
            let moved = run.ended.or_else(|| goes().then(|| now.into()))?;
            let most = Timestamp::from(run.added) + RUN_KEEPS - KEPT;
            Some(moved.min(most.into()))
        })
        .max()
    }

    /// Looks at `now` whether the changes in the line of `repo` that waited for their build have it, by its `open` requests. The
    /// author of one that something else keeps a draft, or that did not read, hears why. A merge of the base may have changed
    /// more than its two sides did, so its author reviews that first.
    fn build(
        &self,
        repo: &Repo,
        open: &[OpenPull],
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let mut tells = Vec::new();
        for one in self.line.unbuilt(repo) {
            let Some(own) = &one.own else {
                self.line.built(&one);
                continue;
            };
            match self.marks.stands(own, &one.tip.head) {
                Ok(Stands::Unbuilt) => {}
                Ok(Stands::Free) => {
                    let told = self.standings.told();
                    let finished = self.staff.read(|index, roster| {
                        let look = Look::of((index, roster), &self.board, open);
                        look.finished_since(own, &one.tip, told.carried())
                    })?;
                    match finished {
                        Ok(true) => self.line.built(&one),
                        Ok(false) => {
                            self.line.holds_back(&one, now);
                            tells.push(one.is_held(&format!(
                                "your own review does not approve its last commit, {}.",
                                one.tip.head.short_sha()
                            )));
                        }
                        // The next look at the open requests tells it.
                        Err(Untold) => {}
                    }
                }
                Ok(Stands::Held(why)) => {
                    self.line.holds_back(&one, now);
                    tells.push(one.is_held(&why));
                }
                Err(error) => {
                    tracing::warn!(pr = %own, %error, "crowded: whether a draft in line is built did not read");
                    if self.line.unread(&one) {
                        tells.push(one.is_unread(&error.to_string()));
                    }
                }
            }
        }
        Ok(tells)
    }

    /// Marks the draft of `one`, which has one of the `most` places, ready at `now`, and says what its author hears: how to do
    /// it themself where that failed or its branch moved on meanwhile, and nothing where it waits for its build again.
    fn mark(&self, one: &Finished, most: usize, now: Timestamp) -> Option<Tell> {
        let own = one.own.as_ref()?;
        let marked = match self.marks.stands(own, &one.tip.head) {
            Ok(Stands::Held(why)) => {
                self.line.holds_back(one, now);
                return Some(one.is_held(&why));
            }
            Ok(Stands::Free) => self.marks.ready(own),
            // It goes on with the look that finds it built.
            Ok(Stands::Unbuilt) => {
                let keeps_place = self.line.waits_for_build(one);
                return keeps_place.then(|| one.call(most));
            }
            Err(error) => Err(error),
        };
        Some(match marked {
            Ok(()) => one.is_ready(),
            Err(error) => {
                tracing::warn!(pr = %own, %error, "crowded: a draft in line was not marked ready");
                one.call(most)
            }
        })
    }

    /// Whom of those in line a place is free for at `now`.
    pub(crate) fn call(&self, now: Timestamp) -> Result<Vec<Tell>, PassError> {
        let rows = MainRow::all(&self.build)?;
        let mut tells = Vec::new();
        for repo in self.line.repositories() {
            let open = match self.changes(&repo, now) {
                Ok(open) => open,
                Err(error) => {
                    tracing::warn!(%repo, %error, "crowded: whether a place is free did not read");
                    continue;
                }
            };
            if self.line.mends(&repo)
                && let Some(red) = self.red_run(&rows, &repo)
            {
                self.line.still_mends(&repo, red.as_deref());
            }
            self.let_go(&repo, &open, now)?;
            self.settle_pushes(&repo, &open);
            self.line
                .runs_move(&repo, |head, since| self.last_run(&repo, head, since, now));
            tells.extend(self.build(&repo, &open, now)?);
            let few = Few::of(&rows, &repo);
            let called = self.staff.read(|index, roster| {
                let look = Look::of((index, roster), &self.board, &open);
                let places = Places {
                    repo: &repo,
                    most: few.most,
                    limits: few.limits,
                    done: &look.done,
                    now,
                };
                self.line
                    .call(&places, &open, &RowPlans { crowd: self, index })
            })?;
            tells.extend(called.tells);
            // GitHub is asked with no lock held.
            let marked = called.ready.iter();
            tells.extend(marked.filter_map(|one| self.mark(one, few.most, now)));
        }
        Ok(tells)
    }
}

/// The duty: a pass over the open requests of each repository whose main branch is watched, and over the line for a place.
pub struct Crowded<G>(pub Arc<Crowd<G>>);

/// The requests whose authors heard, while they are open.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct CrowdedTold(BTreeSet<PullRequestRef>);

impl Look<'_> {
    /// What the authors of all but the oldest `most` hear, each beside its request, of those `told` does not hold: which
    /// older one theirs goes into. Nothing while none takes another in.
    fn tells(&self, most: usize, told: &CrowdedTold) -> Vec<(PullRequestRef, Tell)> {
        let mut done = self.done.clone();
        done.sort_by_key(|one| one.opened);
        let tell = |(at, one): (usize, &&OpenPull)| {
            let pieces = self.pieces.get(&one.pr)?;
            let change = (&one.change(), pieces.as_slice());
            let nearest = self.nearest(change, done.iter().take(at).copied())?;
            let (member, _) = self.author(&one.pr)?;
            let (pr, repo, link, all) =
                (&one.pr, &one.pr.repo, &nearest.into.pr, done.len());
            let text = format!(
                "**{pr} goes into another request:** {repo} has {all} that are ready, and at most {most} may \
                 be.\n- **Nearest:** {nearest}.\n- **Join it:** `co pr join {link}`, from the folder of your branch, puts \
                 your commits there, tells its author and closes yours.\n- Does yours merge within minutes, or that one? \
                 Then leave it. This comes once."
            );
            let to = To::piece(member, [pr.clone()]);
            Some((pr.clone(), Tell::act(to, text, Wake::Now)))
        };
        let young = done.iter().enumerate().skip(most);
        young
            .filter(|(_, one)| {
                !one.change().closed()
                    && !told.0.contains(&one.pr)
                    && !matches!(self.holds_up(one), HoldsUp::Readers(_))
            })
            .filter_map(tell)
            .collect()
    }
}

impl<G: GitHub + Send + Sync + 'static> Duty for Crowded<G> {
    const NAME: &'static str = "crowded";
    const EVERY: Duration = PACE;
    /// The line keeps whom it called.
    const NOTES_ITSELF: bool = true;
    type Told = CrowdedTold;
    type Error = PassError;

    /// A place runs out, and its author hears of that before.
    fn next(&self, now: Timestamp) -> Option<Timestamp> {
        self.0.line.next(now)
    }

    fn news(&self) -> io::Result<Option<Box<dyn News>>> {
        Ok(self.0.line.news())
    }

    fn pass(
        &mut self,
        told: &mut CrowdedTold,
        now: Timestamp,
    ) -> Result<Vec<Tell>, PassError> {
        let Crowded(crowd) = self;
        let mut tells = Vec::new();
        let mut unread = None;
        let mut read = false;
        for row in MainRow::all(&crowd.build)? {
            // One that GitHub does not show the App keeps nobody of the others from hearing.
            let open = match crowd.changes(&row.repo, now) {
                Ok(open) => open,
                Err(error) => {
                    tracing::warn!(repo = %row.repo, %error, "crowded: the open requests did not read");
                    unread.get_or_insert(error);
                    continue;
                }
            };
            read = true;
            told.0
                .retain(|pr| pr.repo != row.repo || open.iter().any(|one| one.pr == *pr));
            // Its author hears of a place, and goes on with other work until then.
            // How far the tests are and how large each is is asked only where somebody is to hear which one to join.
            let done = open.iter().filter(|one| one.takes_place());
            let is_full = done.count() > row.most_ready;
            let tested = match is_full {
                true => crowd.tested(&open, now),
                false => BTreeMap::new(),
            };
            let in_line = crowd.line.drafts();
            let heard = crowd.staff.read(|index, roster| {
                let mut look =
                    Look::of((index, roster), &crowd.board, &open).with_tested(tested);
                if is_full {
                    look = look.with_pieces(
                        &RowPlans { crowd, index },
                        JoinLimits::from(&row),
                        None,
                    );
                }
                look.done.retain(|one| !in_line.contains(&one.pr));
                look.tells(row.most_ready, told)
            })?;
            for (pr, tell) in heard {
                told.0.insert(pr);
                tells.push(tell);
            }
        }
        tells.extend(crowd.call(now)?);
        match unread.filter(|_| !read) {
            Some(error) => Err(error),
            None => Ok(tells),
        }
    }
}
