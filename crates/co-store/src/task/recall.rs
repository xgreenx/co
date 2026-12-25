//! Who reads a request again after a push, by the files that each approve names.

use std::collections::BTreeSet;
use std::fmt;

use co_core::{DEVELOPER, Decision, Globs, PullRequestRef, Sha, Subject, TEAM_LEAD, Verdict};
use co_github::Step;

use super::turn::Tally;
use super::{Carries, Entry, Turns};

/// Why a reviewer whose approve was given at an earlier commit reads the request again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recall {
    /// Its approve names no file: it was not asked.
    Unasked,
    /// This file changed, which every reviewer reads.
    AllRead(String),
    /// This file is new.
    New(String),
    /// This file changed, and its approve names it.
    Named(String),
    /// This file changed, no approve names it, and one reviewer reads it for all.
    Unnamed(String),
    /// Another member asks for a change in the same position.
    Refused,
}

impl fmt::Display for Recall {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Recall::Unasked => f.write_str("named no file"),
            Recall::AllRead(file) => write!(f, "all read {file}"),
            Recall::New(file) => write!(f, "new {file}"),
            Recall::Named(file) => write!(f, "named {file}"),
            Recall::Unnamed(file) => write!(f, "nobody named {file}"),
            Recall::Refused => f.write_str("its position asks for a change"),
        }
    }
}

/// An approve given at an earlier commit, over what changed since.
#[derive(Clone, Debug)]
pub struct Look<'t> {
    /// Its member.
    pub member: &'t str,
    /// The approve.
    pub verdict: &'t Verdict,
    /// What the request changes otherwise since.
    pub step: Step,
    /// Why its reviewer reads the request again; none where the approve stands.
    pub recall: Option<Recall>,
}

/// A member in a position.
type Seat<'t> = (&'t str, &'t str);

/// What decides who reads a request again: the verdicts that count at its head and those given before it.
pub(crate) struct Recalls<'a, 't> {
    pub(crate) tally: &'a Tally<'t>,
    /// The thread's entries, oldest first, without the author's own.
    pub(crate) thread: Vec<(Seat<'t>, &'t Verdict)>,
}

impl<'t> Recalls<'_, 't> {
    fn names(verdict: &Verdict, file: &str) -> bool {
        // A list that co took holds patterns alone; one that no longer reads names every file.
        Globs::new(verdict.back.clone()).map_or(true, |back| back.holds(file))
    }

    /// Who reads for all what no approve names: whoever last asked for a change, else a team lead, else a developer, of
    /// those that approved; none where nobody did.
    fn one(&self) -> Option<Seat<'t>> {
        let approves = |seat: &Seat<'t>| {
            let whole = self.tally.whole.get(seat);
            self.tally.stepped.contains_key(seat) || whole.is_some_and(|verdict| verdict.decision == Decision::Approve)
        };
        let mut asked = self.thread.iter().rev();
        let asked = asked.find(|(seat, verdict)| verdict.decision == Decision::Changes && approves(seat));
        let seats = || {
            self.thread
                .iter()
                .rev()
                .map(|(seat, _)| *seat)
                .filter(|seat| approves(seat))
        };
        let of = |role: &str| seats().find(|(_, position)| *position == role);
        asked
            .map(|(seat, _)| *seat)
            .or_else(|| of(TEAM_LEAD))
            .or_else(|| of(DEVELOPER))
            .or_else(|| seats().next())
    }

    /// The positions in which a member's last verdict asks for a change.
    fn refusing(&self) -> BTreeSet<&'t str> {
        let last: indexmap::IndexMap<Seat<'t>, &Verdict> = self.thread.iter().copied().collect();
        let refusing = last
            .into_iter()
            .filter(|(_, verdict)| verdict.decision == Decision::Changes);
        refusing.map(|((_, role), _)| role).collect()
    }

    /// Each approve that was given at an earlier commit, with why its reviewer reads the request again.
    pub(crate) fn looks(self) -> Vec<Look<'t>> {
        let (one, refusing) = (self.one(), self.refusing());
        let approves = self.tally.whole.values().filter(|v| v.decision == Decision::Approve);
        let given: Vec<&Verdict> = approves
            .copied()
            .chain(self.tally.stepped.values().map(|(verdict, _)| *verdict))
            .collect();
        let named = |file: &str| given.iter().any(|verdict| Self::names(verdict, file));
        let stepped = self.tally.stepped.iter();
        stepped
            .map(|(&(member, role), (verdict, step))| {
                let recall = || {
                    if refusing.contains(role) {
                        return Some(Recall::Refused);
                    }
                    if verdict.back.is_empty() {
                        return Some(Recall::Unasked);
                    }
                    if let Some(file) = &step.all_read {
                        return Some(Recall::AllRead(file.clone()));
                    }
                    if let Some(file) = step.new.first() {
                        return Some(Recall::New(file.clone()));
                    }
                    if let Some(file) = step.changed.iter().find(|file| Self::names(verdict, file)) {
                        return Some(Recall::Named(file.clone()));
                    }
                    let unnamed = step.changed.iter().find(|file| !named(file))?;
                    (one == Some((member, role))).then(|| Recall::Unnamed(unnamed.clone()))
                };
                Look {
                    member,
                    verdict,
                    step: step.clone(),
                    recall: recall(),
                }
            })
            .collect()
    }
}

impl<'t, C: Carries + ?Sized> Turns<'t, '_, C> {
    /// Each approve of `pr` that was given before `sha` and that the changes since may leave standing, with why its
    /// reviewer reads the request again. `until` as in [`Turns::ballots`].
    pub fn looks(&mut self, pr: &PullRequestRef, sha: &Sha, until: Option<usize>) -> Result<Vec<Look<'t>>, C::Error> {
        let subject = Subject::from(pr);
        let tally = self.tally(&subject, Some(sha), until)?;
        Ok(self.recalls(&tally, &subject, until).looks())
    }

    pub(crate) fn recalls<'a>(&self, tally: &'a Tally<'t>, subject: &Subject, until: Option<usize>) -> Recalls<'a, 't> {
        let task = self.task;
        let author = subject.pull_request().and_then(|pr| task.self_reviewer(pr));
        let thread = task.thread(subject);
        let entries = thread.iter().take(until.unwrap_or(usize::MAX));
        let given = entries.filter_map(|entry: &Entry<'t>| {
            let seat = (task.member_id(&entry.event.session), entry.role().as_str());
            Some((seat, entry.counted()?))
        });
        Recalls {
            tally,
            thread: given.filter(|((member, _), _)| Some(*member) != author).collect(),
        }
    }
}
