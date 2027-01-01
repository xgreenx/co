//! A verdict reads GitHub's carry for the PR it judges before it takes the store lock, and reuses those answers under
//! the lock however long it waited for it, so no co command waiting on the
//! lock waits on GitHub too.

use std::{
    cell::Cell,
    time::Duration,
};

use co_core::{
    Decision,
    PullRequestRef,
    Sha,
    Verdict,
};
use co_fixtures::{
    github::FakeGitHub,
    tasks::{
        HEAD,
        URL,
        commit_id,
        verdict_of,
    },
};
use co_github::{
    Carry,
    CarryError,
    Compare,
    Known,
    Tips,
    carry::FRESH,
};
use co_review::verdict::Judgment;
use co_store::{
    store::{
        Store,
        StoreError,
    },
    task::Carries,
};

use super::{
    Bench,
    OLD,
};
use crate::fixture::{
    Outcome,
    member,
};

/// The tip of the PR's base branch.
const TIP: &str = "cccccccccccccccccccccccccccccccccccccccc";

/// Whether this thread writes the store: the store refuses it a second write. The lock itself tells nothing, for a
/// child another test starts holds the lock's file too until it runs its program.
trait Written {
    fn is_written(&self) -> bool;
}

impl Written for Store {
    fn is_written(&self) -> bool {
        matches!(self.write(|_| Ok(())), Err(StoreError::Nested))
    }
}

/// GitHub's carry as `co` builds it, counting the reads GitHub answered while the verdict's write held the store lock:
/// commits, compares and PRs.
struct Watched<'g> {
    carry: Carry<'g>,
    github: &'g FakeGitHub,
    store: &'g Store,
    under_lock: &'g Cell<usize>,
}

impl<'g> Watched<'g> {
    /// `ask`'s answer, the GitHub reads it took counted when the store is written.
    fn read<T>(&mut self, ask: impl FnOnce(&mut Carry<'g>) -> T) -> T {
        let read = |github: &FakeGitHub| github.reads() + github.pulls();
        let before = read(self.github);
        let answer = ask(&mut self.carry);
        if self.store.is_written() {
            self.under_lock
                .set(self.under_lock.get() + read(self.github) - before);
        }
        answer
    }
}

impl Carries for Watched<'_> {
    type Error = CarryError;

    fn heads(&mut self, url: &PullRequestRef, sha: &Sha) -> Result<Vec<Sha>, CarryError> {
        self.read(|carry| carry.heads(url, sha))
    }

    fn kept(
        &mut self,
        url: &PullRequestRef,
        sha: &Sha,
        verdict: &Verdict,
    ) -> Result<bool, CarryError> {
        self.read(|carry| carry.kept(url, sha, verdict))
    }

    fn on_base(
        &mut self,
        _url: &PullRequestRef,
        _verdict: &Verdict,
    ) -> Result<bool, CarryError> {
        Ok(true)
    }

    fn reads_on(
        &mut self,
        _url: &PullRequestRef,
        _before: &Verdict,
        _after: &Verdict,
    ) -> Result<bool, CarryError> {
        Ok(true)
    }

    fn hold(&mut self, held: bool) {
        self.carry.hold(held);
    }

    fn expect(&mut self, urls: &[&PullRequestRef]) {
        self.carry.expect(urls);
    }

    fn told(&mut self, pr: &PullRequestRef, tips: &Tips, age: Duration) {
        self.carry.told(pr, tips, age);
    }
}

/// The GitHub reads the carry took under the store lock for `key`'s `decision` at `sha`, after the peer gave
/// this verdict before. PR 9 is at [`HEAD`] on the base tip [`TIP`], with [`OLD`] one of its commits. Every parents read fails, so
/// no answer is kept on disk, and the write waits longer than `FRESH` for the lock.
trait Carried {
    fn read_under_lock(self, key: &str, decision: Decision, sha: &str) -> Outcome<usize>;
}

impl Carried for Verdict {
    fn read_under_lock(self, key: &str, decision: Decision, sha: &str) -> Outcome<usize> {
        let mut bench = Bench::shipped()?;
        bench
            .github
            .prs
            .get_mut(URL)
            .ok_or("PR 9 on GitHub")?
            .base_sha = Some(commit_id(TIP));
        bench.github.older.insert(URL.into(), vec![commit_id(OLD)]);
        bench.github.parents_fail = true;
        bench.hire(&format!("local_{key}"), "dev-x", "developer", "codex")?;
        bench.github.compare_any = Some(Compare {
            files: Vec::new(),
            merge_base: String::new(),
        });
        bench
            .folder
            .append(&bench.task, &member("peer"), self.into(), None)?;
        let store = bench.folder.store();
        let carry = Carry::new(
            &bench.github,
            Known::new(bench.folder.suite().root().join("known")),
            Box::new(move || {
                if store.is_written() {
                    FRESH * 2
                } else {
                    Duration::ZERO
                }
            }),
        );
        let under_lock = Cell::new(0);
        let watched = Watched {
            carry,
            github: &bench.github,
            store,
            under_lock: &under_lock,
        };
        let live = bench.live(&commit_id(sha));
        bench.carried(key, Box::new(watched)).verdict(&Judgment {
            decision: Some(decision),
            sha: Some(&commit_id(sha)),
            note: "read",
            live: live.as_ref(),
            ..bench.ask()
        })?;
        assert!(bench.github.reads() > 0, "the verdict read GitHub's carry");
        Ok(under_lock.get())
    }
}

/// The developer's approve at the live head moves the thread's head to it: the heads carried there, and whether the
/// peer's verdict at [`OLD`] kept its lines, are read before the lock. Break: no warm before the write, the warm
/// reading no ballots at the judged commit, or the carry not held through the write.
#[test]
fn a_verdict_at_the_live_head_reads_github_before_the_store_lock_and_none_under_it()
-> Outcome {
    let earlier = Verdict {
        sha: Some(commit_id(OLD)),
        base_sha: Some(commit_id(TIP)),
        ..verdict_of("developer", Decision::Approve)
    };
    assert_eq!(
        earlier.read_under_lock("developer", Decision::Approve, HEAD)?,
        0
    );
    Ok(())
}

/// The peer's verdict named [`HEAD`] the thread's head, and the developer's changes at [`OLD`] leaves it there: the
/// turn at [`HEAD`], which `status.md` shows, is read before the lock. Break: the warm reading no turn.
#[test]
fn a_verdict_leaving_the_head_where_it_was_reads_its_turn_before_the_store_lock()
-> Outcome {
    let earlier = Verdict {
        required: vec![vec!["developer".to_owned()]].into(),
        ..verdict_of("developer", Decision::Approve)
    };
    assert_eq!(
        earlier.read_under_lock("developer", Decision::Changes, OLD)?,
        0
    );
    Ok(())
}
