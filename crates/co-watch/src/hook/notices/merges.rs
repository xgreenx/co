//! A pull request that merged, closed or opened again, and the items of the owner's list that wait on one.

use crate::{
    hook::{
        linked::Linked,
        logged::Untold,
        notices::{
            Teller,
            rooms::Merging as _,
            told::{
                Freed,
                Told,
            },
        },
    },
    lastmerge::MergedRows,
};
use co_core::{
    At,
    PrState,
    PullRequestRef,
    company::OWNER_LOGIN,
};
use co_github::{
    Answers,
    GitHub,
    Settlement,
};
use co_messages::messages::{
    WATCHER,
    record::{
        Ending,
        RowsAtMerge,
    },
};
use co_store::task::{
    Judge,
    MergedAlready,
    Said,
    Task,
    Tasks as _,
};
use std::collections::{
    BTreeMap,
    BTreeSet,
};

impl<G: GitHub> Teller<G> {
    /// Takes the items that wait on `pr` off the owner's list, as `ending` came at `at`.
    pub(crate) fn unlist(
        &self,
        pr: &PullRequestRef,
        ending: &Ending,
        at: Option<At>,
    ) -> Result<(), Untold> {
        self.settles.unlisted(pr, ending, at).map_err(|e| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: a listed PR ended and its item stays");
            Untold
        })
    }

    /// Reads GitHub's state of `pr` once when an ask is parked until it, an item on the owner's list waits on it or an
    /// open task links or joined it, at no GitHub call when none does: takes the items off once it merged or closed,
    /// logs that for the parked asks, tells of it, then records its state in each such task whose record differs, and
    /// tells the reviewers a push to an open one left behind and its member of a person's commit. Recording a task's
    /// last merge may close the task, so a merge or close left untold stays unrecorded too, for the next event or
    /// start; one recorded here was told, and a later event on the PR tells it to nobody. `linked` names who hears of
    /// `pr`.
    pub(crate) fn moved(
        &mut self,
        pr: &PullRequestRef,
        linked: Option<&Linked>,
    ) -> Result<(), Untold> {
        let parked = self.settles.waits_on(pr);
        let listed = self.settles.listed_since(pr).is_some();
        let (linking, joining) = (self.linking(pr), self.joining(pr));
        if !parked && !listed && linking.is_empty() && joining.is_empty() {
            return Ok(());
        }
        let read = match self.settlement(pr) {
            Ok(read) => read,
            Err(e) => {
                tracing::warn!(url = %pr, error = %e, "co watch.github: a parked or linked PR was not read");
                return Err(Untold);
            }
        };
        let Some(settlement) = read else {
            return Ok(());
        };
        if listed && let Some(ending) = settlement.ending() {
            self.unlist(pr, &ending, settlement.at)?;
        }
        // The task that links it tells of its end; one that joined it does only where none links it.
        let telling = match linking.is_empty() {
            true => &joining,
            false => &linking,
        };
        let news =
            settlement.state != PrState::Open && !recorded(telling, pr, settlement.state);
        let rows = match settlement.state {
            PrState::Merged if news => self.rows(&linking, pr),
            _ => RowsAtMerge::default(),
        };
        let mut answered = Vec::new();
        if parked && let Some(how) = settlement.settling() {
            let settled = self.settles.settled(pr, settlement.at, how, &rows);
            answered = settled.unwrap_or_else(|e| {
                tracing::warn!(url = %pr, error = %e, "co watch.github: a parked ask's PR settled unlogged");
                Vec::new()
            });
        }
        if settlement.state == PrState::Merged {
            answered.extend(self.settles.merge_told(pr));
            answered.extend(rows.ended);
        }
        if news {
            self.settled(pr, &settlement, linked, &answered)?;
        }
        for task in linking.iter().chain(&joining) {
            self.record(task, pr, &settlement);
        }
        if settlement.state == PrState::Open {
            self.await_check(pr, &linking, Some(&settlement.head))?;
            if let Some(linked) = linked {
                self.committed(pr, linked)?;
            }
        }
        Ok(())
    }

    /// Tells that `pr` merged or closed, as `settlement` reads it: each member whose open PRs waited on it, naming
    /// them, and of a merge the member `linked` names, unless it is one of those or its merge line's answer told it, as
    /// `answered` lists. Where the merge was the owner's to make and he made it, the managers hear it first, each once.
    fn settled(
        &mut self,
        pr: &PullRequestRef,
        settlement: &Settlement,
        linked: Option<&Linked>,
        answered: &[String],
    ) -> Result<(), Untold> {
        let url = pr.to_string();
        let merged = |freed| Told::Merged {
            by: settlement.by.clone(),
            freed,
        };
        let freed = self.freed(pr, settlement);
        if settlement.state == PrState::Closed {
            for (waited, freed) in freed? {
                // Each of them is a piece of its own, at which its word lies.
                for one in freed {
                    let (freed, base) = (vec![one], settlement.base.clone());
                    self.say(&waited, &url, &Told::Closed { freed, base })?;
                }
            }
            return Ok(());
        }
        let wakes = |member: &str| {
            freed
                .iter()
                .flat_map(BTreeMap::keys)
                .any(|waited| waited.to == member)
        };
        if let Some(linked) = linked
            && settlement.by == OWNER_LOGIN
            && self.owners(pr, settlement)?
        {
            for to in self.managers()? {
                if !wakes(&to) && !answered.contains(&to) {
                    let linked = Linked {
                        task: linked.task.clone(),
                        to,
                    };
                    let merged = Told::OwnerMerged {
                        by: settlement.by.clone(),
                        at: settlement.at,
                    };
                    self.say(&linked, &url, &merged)?;
                }
            }
        }
        // The linker, and what it is told once: that the PR merged.
        let linker = linked.map(|linked| (linked, merged(Vec::new()).key(linked, &url)));
        if let Some((linked, once)) = &linker {
            if answered.contains(&linked.to) {
                self.told.put(once.clone(), ());
            } else if !wakes(&linked.to) {
                self.say(linked, &url, &merged(Vec::new()))?;
            }
        }
        for (waited, freed) in freed? {
            for one in freed {
                self.say(&waited, &url, &merged(vec![one]))?;
            }
            if let Some((_, once)) =
                linker.as_ref().filter(|(linked, _)| linked.to == waited.to)
            {
                self.told.put(once.clone(), ());
            }
        }
        Ok(())
    }

    /// What the merge of `pr`, once recorded in the tasks `linking` it, does to the rows that it is for. Who has one in a plan
    /// that does not read is left out, and hears of the merge alone.
    fn rows(&self, linking: &[Task], pr: &PullRequestRef) -> RowsAtMerge {
        let read = self.reads.staff.read(|_, roster| {
            let sessions = roster.members().iter();
            let sessions =
                sessions.map(|member| (member.name.clone(), member.session.clone()));
            (roster.hold.clone(), sessions.collect::<BTreeMap<_, _>>())
        });
        let (hold, sessions) = match read {
            Ok(read) => read,
            Err(error) => {
                tracing::warn!(url = %pr, %error, "co watch.github: the staff did not read, so a merge is told apart");
                return RowsAtMerge::default();
            }
        };
        let at = self.reads.clock.now().into();
        let mut rows = RowsAtMerge::default();
        for task in linking {
            let plan = match self.reads.plans.plan(&task.id) {
                Ok(plan) => plan,
                Err(error) => {
                    tracing::warn!(task = %task.id, %error, "co watch.github: a plan did not read, so a merge is told apart");
                    continue;
                }
            };
            let merged = MergedRows::of(task, hold.as_ref());
            let ended = merged.owners(&plan, pr, at).into_iter();
            rows.ended
                .extend(ended.filter_map(|name| sessions.get(&name).cloned()));
            let open = merged.open(&plan, pr, at).into_iter();
            rows.open.extend(
                open.filter_map(|(name, row)| Some((sessions.get(&name)?.clone(), row))),
            );
        }
        rows
    }

    /// The standing managers' sessions, those fired or off aside.
    fn managers(&self) -> Result<Vec<String>, Untold> {
        let read = self.reads.present(|_, present| present.managers());
        read.map_err(|e| {
            tracing::warn!(error = %e, "co watch.github: the managers were not read");
            Untold
        })
    }

    /// The open linked PRs that waited on `pr`, merged or closed as `settlement` reads it, by who hears of each: those
    /// of its repo stacked on its branch. One read of GitHub, none when no open task links such a PR.
    fn freed(
        &self,
        pr: &PullRequestRef,
        settlement: &Settlement,
    ) -> Result<BTreeMap<Linked, Vec<Freed>>, Untold> {
        let read = self.reads.present(|index, present| {
            let mut waiting = Vec::new();
            for task in index.open() {
                for (open, by) in task.unsettled_pr_links() {
                    // A fork's branch is no base of the repo's PRs, whatever its name.
                    let stackable =
                        !settlement.fork && open.repo == pr.repo && open != pr;
                    if stackable && let Some(linked) = Linked::of(task, by, present) {
                        waiting.push((open.clone(), linked));
                    }
                }
            }
            waiting
        });
        let waiting = read.map_err(|e| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: the PRs waiting on a merge were not read");
            Untold
        })?;
        let mut freed: BTreeMap<Linked, Vec<Freed>> = BTreeMap::new();
        if waiting.is_empty() {
            return Ok(freed);
        }
        let prs: Vec<PullRequestRef> =
            waiting.iter().map(|(open, _)| open.clone()).collect();
        let heads = self.github.heads(&prs).and_then(Answers::whole).map_err(|e| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: GitHub did not read the PRs waiting on a merge");
            Untold
        })?;
        for (open, linked) in waiting {
            if heads
                .get(&open)
                .is_some_and(|head| head.stacked_on(&settlement.branch))
            {
                freed.entry(linked).or_default().push(Freed {
                    url: open.to_string(),
                });
            }
        }
        Ok(freed)
    }

    /// Records in `task` that `pr`, which it links or joined, is `state` when that differs from its record: a merge or
    /// close it lacks, one it records otherwise, or a reopening of a PR it holds settled.
    fn record(&self, task: &Task, pr: &PullRequestRef, settlement: &Settlement) {
        let Settlement { state, head, .. } = settlement;
        if task.recorded_state(pr) == *state {
            return;
        }
        if let Err(e) = self.records.settled(task, (pr, head), *state) {
            tracing::warn!(task = %task.id, error = %e, "co watch.github: a linked PR's state was not recorded");
        }
    }

    /// Whether the merge table makes `pr` the owner's to merge, at the head `settlement` names.
    fn owners(
        &self,
        pr: &PullRequestRef,
        settlement: &Settlement,
    ) -> Result<bool, Untold> {
        let mut carry = self.carry();
        let mut said = Said::default();
        if let Some(task) = self.linking(pr).first() {
            let asking = self.reads.staff.read(|index, _| {
                index
                    .tasks()
                    .filter(|task| task.asks_owner(pr))
                    .cloned()
                    .collect::<Vec<_>>()
            });
            let asking = asking.map_err(|e| {
                tracing::warn!(url = %pr, error = %e, "co watch.github: the tasks linking it were not read");
                Untold
            })?;
            let read = task
                .turns(&mut carry)
                .said(pr, Some(&settlement.head), &asking);
            said = read.map_err(|e| {
                tracing::warn!(url = %pr, error = %e, "co watch.github: whose verdicts count at its head was not read");
                Untold
            })?;
        }
        let set = self.reads.settings.now();
        let judge = Judge {
            table: &set.config.approvals.merge,
            github: &*self.github,
        };
        let ruling = judge.ruling(pr, &said, &MergedAlready).map_err(|e| {
            tracing::warn!(url = %pr, error = %e, "co watch.github: the files of a merged PR were not read");
            Untold
        })?;
        Ok(ruling.is_owners())
    }
}

/// Whether the watcher recorded `state` of `pr` in every task of `linking`, which it does once it told of it; false when no
/// open task links the PR. A verdict records a merge too, and tells nobody.
fn recorded(linking: &[Task], pr: &PullRequestRef, state: PrState) -> bool {
    let held = |task: &Task| {
        let settled = task.settled.get(pr);
        settled.is_some_and(|settled| {
            settled.session == WATCHER && settled.body.state == state
        })
    };
    !linking.is_empty() && linking.iter().all(held)
}
