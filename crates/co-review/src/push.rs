//! A reviewed push: a commit that its author cannot push, such as one that changes a workflow, which a manager pushes
//! from an account that may.

use std::collections::BTreeMap;

use co_core::{Decision, DecisionId, MANAGER, PushRef, Refusal, RoleKey, SECURITY_AUDITOR, Sha, Subject, Verdict};
use co_store::called::called;
use co_store::store::ReadStore;
use co_store::task::Tasks as _;
use sha2::{Digest as _, Sha256};

use crate::company::{Company, CompanyError};

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The member who asked for the push of `sha` onto `push`, where this session is a manager of the task that holds
    /// its verdicts and not that member, and the last verdict of each reviewer at `sha` approves, a security auditor's
    /// among them, and `yes`, where given, is the owner's decision that holds for it; refused with what is missing.
    pub fn pushable(&self, push: &PushRef, sha: &Sha, yes: Option<DecisionId>) -> Result<String, CompanyError> {
        let subject = Subject::Push(push.clone());
        let listing = self.store.as_ref().tasks()?;
        let Some(task) = listing.task_of(&subject) else {
            return Err(Refusal::new(format!(
                "no task holds a verdict on {subject}: its author approves the commit first, co verdict <task> \
                 {subject} approve --sha <commit>."
            ))
            .into());
        };
        self.member(task, &[MANAGER])?;
        let author = task
            .requester(&subject)
            .ok_or_else(|| Refusal::new(format!("{subject} has no author's approve in {}.", task.id)))?;
        if task.member_id(&self.session.id) == author {
            return Err(Refusal::new(format!(
                "{author} asked for {subject}: another {} pushes it.",
                called(MANAGER)
            ))
            .into());
        }
        let mut last: BTreeMap<(&str, &RoleKey), &Verdict> = BTreeMap::new();
        for entry in task.thread(&subject) {
            if let Some(verdict) = entry.verdict() {
                last.insert((task.member_id(&entry.event.session), &verdict.role), verdict);
            }
        }
        let at = last.iter().filter(|(_, verdict)| verdict.sha.as_ref() == Some(sha));
        let changes: Vec<String> = at
            .clone()
            .filter(|(_, verdict)| verdict.decision == Decision::Changes)
            .map(|((member, role), _)| format!("{member} as {}", called(role.as_str())))
            .collect();
        if !changes.is_empty() {
            return Err(Refusal::new(format!(
                "{} asks for changes at {sha}: {}.",
                subject,
                changes.join(", ")
            ))
            .into());
        }
        let audited = at
            .clone()
            .any(|((_, role), verdict)| role.as_str() == SECURITY_AUDITOR && verdict.decision == Decision::Approve);
        if !audited {
            return Err(Refusal::new(format!(
                "a {} approves {sha} of {subject} first.",
                called(SECURITY_AUDITOR)
            ))
            .into());
        }
        if let Some(id) = yes {
            self.yes_to_push(id, &task.id, push, sha)?;
        }
        Ok(author.to_owned())
    }
}

/// Words that, on a line a push adds, let a workflow reach a secret, an environment, a token that writes, or code of
/// another branch or fork: such a push needs the owner's decision too.
const RISKY: [&str; 7] = [
    "secrets.",
    "environment:",
    "id-token: write",
    "contents: write",
    "pull_request_target",
    "workflow_run",
    "inputs:",
];

/// The change a push brings: what lies between the commit its branch holds, or where it leaves the default branch,
/// and the commit it lands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shown {
    /// The commit the change starts from.
    pub base: Sha,
    /// The commit that is pushed.
    pub head: Sha,
    /// `git diff` from `base` to `head`.
    pub diff: String,
}

impl Shown {
    /// The first 16 hex digits of the SHA-256 of the two commits and the diff, which the call that pushes names.
    pub fn digest(&self) -> String {
        let mut hash = Sha256::new();
        for part in [self.base.to_string(), self.head.to_string(), self.diff.clone()] {
            hash.update(part.as_bytes());
            hash.update([0]);
        }
        hash.finalize()
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// Each word of [`RISKY`] that a line the change adds holds, its quotes and runs of spaces left out.
    pub fn risky(&self) -> Vec<&'static str> {
        let added: Vec<String> = self
            .diff
            .lines()
            .filter(|line| line.starts_with('+') && !line.starts_with("+++"))
            .map(|line| {
                line.replace(['"', '\''], "")
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect();
        RISKY
            .into_iter()
            .filter(|word| added.iter().any(|line| line.contains(word)))
            .collect()
    }
}
