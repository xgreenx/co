//! Who reads a request again after a push, by the files that each approve names.

use std::{
    collections::BTreeSet,
    fmt,
};

use co_core::{
    DEVELOPER,
    Decision,
    NamesChange,
    Sha,
    Subject,
    TEAM_LEAD,
    Verdict,
};
use co_github::Step;
use indexmap::IndexMap;

use super::{
    BackFiles,
    Carries,
    Turns,
    turn::Tally,
};

/// Why a reviewer whose approve was given at an earlier commit reads the request again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Recall {
    /// A file changed, and its approve names none: it was not asked, or co had none to offer.
    Unasked,
    /// This file changed, which it reads whatever its approve names.
    AllRead(String),
    /// The request touches this file for the first time since the approve.
    New(String),
    /// This file changed, and its approve names it.
    Named(String),
    /// This file changed, no approve names it, and one reviewer reads it for all.
    Unnamed(String),
    /// Another member asks for a change in the same position.
    Refused,
    /// It asked for a change itself.
    Asked,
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
            Recall::Asked => f.write_str("asked for a change"),
        }
    }
}

/// A reviewer's last verdict given at an earlier commit, over what changed since.
#[derive(Clone, Debug)]
pub struct Look<'t> {
    /// Its member.
    pub member: &'t str,
    /// The verdict.
    pub verdict: &'t Verdict,
    /// What the request changes otherwise since; nothing where it was read as it is, or for one that asks for a change.
    pub step: Step,
    /// Why its reviewer reads the request again; none where the approve stands.
    pub recall: Option<Recall>,
}

/// A member in a position.
type Seat<'t> = (&'t str, &'t str);

/// What decides who reads a request again: the verdicts that count at its head and those given before it.
pub(crate) struct Recalls<'a, 't> {
    pub(crate) tally: &'a Tally<'t>,
    /// The thread's entries, oldest first, without the author's own and those of a member up to a `changes` that another
    /// review lifted.
    pub(crate) thread: Vec<(Seat<'t>, &'t Verdict)>,
    /// The head.
    pub(crate) sha: Option<&'a Sha>,
}

impl<'t> Recalls<'_, 't> {
    /// Who reads `file` for all, which no approve names: whoever last asked for a change, else a team lead, else a
    /// developer, of those that approved and whose position reads it; none where nobody did.
    fn one(&self, file: &str) -> Option<Seat<'t>> {
        let approves = |seat: &Seat<'t>| match self.tally.stepped.get(seat) {
            Some((_, step)) => !step.others.contains(file),
            None => {
                let whole = self.tally.whole.get(seat);
                whole.is_some_and(|verdict| verdict.decision == Decision::Approve)
            }
        };
        let mut asked = self.thread.iter().rev();
        let asked = asked.find(|(seat, verdict)| {
            verdict.decision == Decision::Changes && approves(seat)
        });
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

    /// Each reviewer whose last verdict was given at an earlier commit, with why it reads the request again.
    pub(crate) fn looks(self) -> Vec<Look<'t>> {
        let last: IndexMap<Seat<'t>, &'t Verdict> = self.thread.iter().copied().collect();
        let asking = last
            .iter()
            .filter(|(_, verdict)| verdict.decision == Decision::Changes);
        let refusing: BTreeSet<&str> = asking.map(|((_, role), _)| *role).collect();
        // Those that need no list: what they read stands, or they asked for a change.
        let plain = last.iter().filter(|(seat, verdict)| {
            verdict.sha.as_ref() != self.sha && !self.tally.stepped.contains_key(*seat)
        });
        let plain = plain.filter_map(|(&(member, role), &verdict)| {
            let recall = match verdict.decision {
                Decision::Changes => Some(Recall::Asked),
                // GitHub does not show what changed since, or the task counts it no more.
                Decision::Approve if !self.tally.whole.contains_key(&(member, role)) => {
                    return None
                }
                Decision::Approve => None,
            };
            Some(Look {
                member,
                verdict,
                step: Step::default(),
                recall,
            })
        });
        // The author's list would name a file that no reviewer reads.
        let approves = self.tally.whole.iter().filter(|(seat, verdict)| {
            verdict.decision == Decision::Approve && last.contains_key(*seat)
        });
        let given: Vec<&Verdict> = approves
            .map(|(_, verdict)| *verdict)
            .chain(self.tally.stepped.values().map(|(verdict, _)| *verdict))
            .collect();
        let given: Vec<BackFiles<'_>> = given
            .iter()
            .map(|verdict| BackFiles::of(&verdict.back))
            .collect();
        let named = |file: &str| given.iter().any(|back| back.hold(file));
        let stepped = self.tally.stepped.iter();
        stepped
            .map(|(&(member, role), (verdict, step))| {
                let back = BackFiles::of(&verdict.back);
                let recall = || {
                    if refusing.contains(role) {
                        return Some(Recall::Refused);
                    }
                    if verdict.back.is_empty() {
                        return step.files().next().map(|_| Recall::Unasked);
                    }
                    if let Some(file) = &step.all_read {
                        return Some(Recall::AllRead(file.clone()));
                    }
                    if let Some(file) = step.new.first() {
                        return Some(Recall::New(file.clone()));
                    }
                    let mut files = step.changed.iter().chain(&step.others);
                    if let Some(file) = files.find(|file| back.hold(file)) {
                        return Some(Recall::Named(file.clone()));
                    }
                    let unnamed = step.changed.iter().find(|file| {
                        !named(file) && self.one(file) == Some((member, role))
                    })?;
                    Some(Recall::Unnamed(unnamed.clone()))
                };
                Look {
                    member,
                    verdict,
                    step: step.clone(),
                    recall: recall(),
                }
            })
            .chain(plain)
            .collect()
    }
}

impl<'t, C: Carries + ?Sized> Turns<'t, '_, C> {
    /// Each reviewer of `pr` whose last verdict was given before `sha`, with why it reads the request again; without one
    /// of whom GitHub does not show what changed since. `until` as in [`Turns::ballots`].
    pub fn looks(
        &mut self,
        pr: &impl NamesChange,
        sha: &Sha,
        until: Option<usize>,
    ) -> Result<Vec<Look<'t>>, C::Error> {
        let subject = pr.subject();
        let tally = self.tally(&subject, Some(sha), until)?;
        Ok(self.recalls(&tally, (&subject, Some(sha)), until).looks())
    }

    pub(crate) fn recalls<'a>(
        &self,
        tally: &'a Tally<'t>,
        (subject, sha): (&Subject, Option<&'a Sha>),
        until: Option<usize>,
    ) -> Recalls<'a, 't> {
        let task = self.task;
        let author = subject
            .change()
            .and_then(|change| task.self_reviewer(&change));
        let thread = task.thread(subject);
        let entries = thread.iter().take(until.unwrap_or(usize::MAX));
        let mut given: Vec<(Seat<'t>, &'t Verdict)> = Vec::new();
        for entry in entries {
            let Some(verdict) = entry.counted() else {
                continue
            };
            let role = verdict.role.as_str();
            given.retain(|((member, position), _)| {
                *position != role || !verdict.lifts.contains_key(*member)
            });
            let member = task.member_id(&entry.event.session);
            if Some(member) != author {
                given.push(((member, role), verdict));
            }
        }
        Recalls {
            tally,
            thread: given,
            sha,
        }
    }
}
