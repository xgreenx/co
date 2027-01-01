//! What of the log decides a merge: the merge lines that stand, what keeps pull requests from merging, and the merges the
//! daemon started by itself.

use co_core::{
    PullRequestRef,
    Repo,
    Sha,
};
use jiff::civil::Date;

use super::{
    FirstAsk,
    Index,
    Mailroom,
    OpenAsk,
};
use crate::messages::{
    inbox::Mail,
    record::{
        MergeLine,
        Merged,
        MessageId,
        Sent,
        Until,
    },
    self_merges::StartedMerge,
    stops::Stops,
};
use co_core::At;

impl Mailroom {
    /// Whether an open merge line for `pr` is parked until `pr` itself merges: whoever was asked for the merge hears of
    /// it no more before it happened.
    pub fn is_merge_parked(&self, pr: &PullRequestRef) -> bool {
        let until = Until::Settled(pr.clone());
        let Some(parked) = self.index.waiting.get(&until) else {
            return false;
        };
        self.merge_lines(pr).any(|line| {
            let ask = self.index.latest(line.id);
            parked.iter().any(|address| {
                let inbox = self.index.inboxes.get(address);
                Mail(inbox.into_iter().collect()).parked(ask) == Some(&until)
            })
        })
    }

    /// Whether an answer to `id` is logged, or to the ask a hand passed it on as: a park until one would wait for
    /// nothing.
    pub fn answered(&self, id: MessageId) -> bool {
        self.index.answered.contains(&self.index.latest(id))
    }

    /// The ask whose answer settles `id`: `id` itself, or the last ask a chain of hands passed it on as.
    pub fn awaited(&self, id: MessageId) -> MessageId {
        self.index.latest(id)
    }

    /// The open merge lines naming `pr`, in the order sent.
    pub fn merge_lines(&self, pr: &PullRequestRef) -> impl Iterator<Item = &MergeLine> {
        let lines = self
            .index
            .merging
            .get(pr)
            .map(Vec::as_slice)
            .unwrap_or_default();
        lines.iter().filter(|line| !self.answered(line.id))
    }

    /// The last merge line of each member naming `pr`, in the order sent, but for an answered one, by a notice too: its
    /// author's line before it does not count again.
    pub fn last_merge_lines(
        &self,
        pr: &PullRequestRef,
    ) -> impl Iterator<Item = &MergeLine> {
        let lines = self
            .index
            .merging
            .get(pr)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let last = |at: usize, line: &MergeLine| {
            lines.iter().skip(at + 1).all(|later| later.by != line.by)
        };
        let lasts = lines
            .iter()
            .enumerate()
            .filter(move |&(at, line)| last(at, line));
        let stands =
            |id| !self.answered(id) && !self.index.noted.contains(&self.index.latest(id));
        lasts
            .map(|(_, line)| line)
            .filter(move |line| stands(line.id))
    }

    /// Whether `line` is its sender's last one on its pull request, and unanswered.
    pub fn line_stands(&self, line: &MergeLine) -> bool {
        self.last_merge_lines(&line.pr)
            .any(|last| last.id == line.id)
    }

    /// The last merge line of each member naming each pull request, but for an answered one.
    pub fn last_lines(&self) -> impl Iterator<Item = &MergeLine> {
        self.index
            .merging
            .keys()
            .flat_map(|pr| self.last_merge_lines(pr))
    }

    /// [`Mailroom::last_lines`] but for those whose merge by itself was started at their heads.
    pub fn unstarted_lines(&self) -> impl Iterator<Item = &MergeLine> {
        let started = |line: &MergeLine| {
            line.sha
                .parse()
                .is_ok_and(|head| self.was_self_merged(&line.pr, &head))
        };
        self.last_lines().filter(move |line| !started(line))
    }

    /// What keeps pull requests from merging.
    pub(crate) fn stops(&self) -> &Stops {
        &self.index.stops
    }

    /// The merges the daemon started by itself from the UTC day `since` on, in that order.
    pub fn self_merges_since(
        &self,
        since: Date,
    ) -> impl DoubleEndedIterator<Item = &StartedMerge> {
        self.index.self_merges.since(since)
    }

    /// The merges the daemon started by itself whose end nobody knows yet.
    pub fn open_self_merges(&self) -> impl Iterator<Item = &StartedMerge> {
        self.index.self_merges.open()
    }

    /// Whether the daemon started the merge of `pr` at `head` by itself and starts it there no more.
    pub fn was_self_merged(&self, pr: &PullRequestRef, head: &Sha) -> bool {
        self.index.self_merges.was_started(pr, head)
    }

    /// When GitHub refused the first one of `pr` at `head`, so that the next is the last; none before.
    pub fn self_merge_refused_at(&self, pr: &PullRequestRef, head: &Sha) -> Option<At> {
        self.index.self_merges.refused_at(pr, head)
    }

    /// Whether one of those in `repo` has not ended.
    pub fn self_merges_in(&self, repo: &Repo) -> bool {
        self.index.self_merges.runs_in(repo)
    }

    /// The merge line `id`, answered or not, until its pull request's merge is logged.
    pub fn merge_line(&self, id: MessageId) -> Option<&MergeLine> {
        self.index
            .merging
            .values()
            .flatten()
            .find(|line| line.id == id)
    }

    /// Whether an answer to `id` ends a merge line: it is one, or the last ask a chain of hands passed one on as.
    pub(crate) fn ends_merge_line(&self, id: MessageId) -> bool {
        let mut lines = self.index.merging.values().flatten();
        lines.any(|line| self.awaited(line.id) == id)
    }
}

impl Index {
    /// Adds the merge line `line` to those of its pull request.
    pub(crate) fn asks_to_merge(&mut self, line: &MergeLine) {
        self.merging
            .entry(line.pr.clone())
            .or_default()
            .push(line.clone());
    }

    /// Ends what waited for `merged`: its merge by itself, its buttons and its merge lines.
    pub(crate) fn merged(&mut self, merged: &Merged) {
        let pr = &merged.pr;
        self.self_merges.merged(merged);
        self.offered.remove(pr);
        self.unmerged(pr);
    }

    /// Keeps the ask that a chain of hands began with, where `sent` passes `reply` on; forgets it at the answer. It is read
    /// before `reply` leaves the inbox of who passes it on.
    pub(crate) fn keeps_first(&mut self, sent: &Sent, reply: MessageId) {
        let first = self.firsts.remove(&reply);
        if sent.answer {
            return;
        }
        let handed = || {
            let inbox = self.inboxes.get(self.address_of(reply, &sent.sender));
            let ask = inbox.filter(|_| sent.moved_from.is_none())?.ask(reply)?;
            Some(FirstAsk {
                asker: ask.sender.clone(),
                ask: OpenAsk::of(ask),
            })
        };
        if let Some(first) = first.or_else(handed) {
            self.firsts.insert(sent.id, first);
        }
    }

    /// Folds in what `sent` answers, and which ask it hands on.
    pub(crate) fn answers(&mut self, sent: &Sent) {
        if sent.notice {
            self.noted.extend(sent.follows);
        }
        match sent.reply {
            Some(reply) if sent.answer => {
                self.answered.insert(reply);
            }
            // A hand: the handed ask is answered when the ask it logged is, so a park waits for that one.
            Some(reply) if self.asking => {
                self.handed.insert(reply, sent.id);
                if self.noted.contains(&reply) {
                    self.noted.insert(sent.id);
                }
                self.passed(&Until::Answer(reply), Until::Answer(sent.id));
            }
            Some(_) | None => {}
        }
    }

    /// Answers the ask `id` by what it asked for, a merge or a question's end: it leaves the queue of whoever holds it,
    /// the last member it was handed to.
    pub(crate) fn closed(&mut self, id: MessageId) {
        let held = self.latest(id);
        if !self.answered.insert(held) {
            return;
        }
        self.firsts.remove(&held);
        for inbox in self.inboxes.values_mut() {
            inbox.resolved(held);
        }
    }

    /// Ends each merge line naming `pr`, which merged or closed.
    pub(crate) fn unmerged(&mut self, pr: &PullRequestRef) {
        for line in self.merging.remove(pr).unwrap_or_default() {
            self.closed(line.id);
        }
    }

    /// The ask whose answer settles `id`: the last of the chain of hands from it. Each hand logs a newer id than the
    /// ask it hands, so the chain ends; the bound keeps a log written otherwise from looping.
    pub(crate) fn latest(&self, id: MessageId) -> MessageId {
        let mut latest = id;
        for _ in 0..=self.handed.len() {
            match self.handed.get(&latest) {
                Some(next) => latest = *next,
                None => break,
            }
        }
        latest
    }

    /// Passes over a line of `kind`, which this co does not know: nothing merges by itself after it.
    pub(crate) fn skips(&mut self, kind: String) {
        self.unknown.count(kind);
        self.stops.skipped();
    }
}
