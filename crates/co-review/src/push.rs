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

/// The folder whose files a push changes only by lines of a kind known to be harmless, unless the owner decides.
const GUARDED: &str = ".github/";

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

    /// Each line the change adds or takes away under [`GUARDED`] that is not of a kind known to be harmless, with its
    /// file; a changed mode, a link or a binary file there counts as one. A change is judged by all its lines.
    pub fn unsure(&self) -> Vec<String> {
        let mut file = String::new();
        let mut header = true;
        let mut unsure = Vec::new();
        let mut pins: Vec<Pin> = Vec::new();
        for line in self.diff.lines() {
            if let Some(names) = line.strip_prefix("diff --git ") {
                file = names.to_owned();
                header = true;
                continue;
            }
            let guarded = file.split(' ').any(|name| {
                let path = name
                    .strip_prefix("a/")
                    .or_else(|| name.strip_prefix("b/"))
                    .unwrap_or(name);
                path.starts_with(GUARDED)
            });
            if !guarded {
                continue;
            }
            if header {
                header = !line.starts_with("@@");
                let changed = ["old mode", "new mode", "Binary files", "GIT binary patch"];
                if changed.iter().any(|head| line.starts_with(head)) || line.ends_with(" 120000") {
                    unsure.push(format!("{file}: {line}"));
                }
                continue;
            }
            let (added, content) = match (line.strip_prefix('+'), line.strip_prefix('-')) {
                (Some(content), _) => (true, content),
                (None, Some(content)) => (false, content),
                (None, None) => continue,
            };
            match Pin::of(&file, added, content) {
                Some(pin) => pins.push(pin),
                None if Shown::harmless(content) => {}
                None => unsure.push(format!("{file}: {line}")),
            }
        }
        unsure.extend(Pin::unpaired(pins).map(|pin| format!("{}: {}", pin.file, pin.line)));
        unsure
    }

    /// Whether a workflow's line is blank, a comment, or a name that holds no expression.
    fn harmless(line: &str) -> bool {
        let line = line.trim();
        let item = line.strip_prefix("- ").unwrap_or(line).trim_start();
        line.is_empty() || line.starts_with('#') || (!line.contains("${{") && item.starts_with("name:"))
    }
}

/// A step's `uses:` line that a change adds or takes away. It passes only beside its twin on the other side: the same
/// action at the same indent, the added one pinned to a full commit, so that only the commit moves.
#[derive(Debug)]
struct Pin {
    file: String,
    added: bool,
    /// What stands before `uses:`, the indent and a list's `- `.
    indent: String,
    /// `<owner>/<repo>[/path]`.
    action: String,
    /// Whether it names a full commit.
    pinned: bool,
    line: String,
}

impl Pin {
    /// The pin `content` holds, a line `added` or taken away in `file`; none for a line of another kind.
    fn of(file: &str, added: bool, content: &str) -> Option<Pin> {
        let at = content.find("uses:")?;
        let indent = &content[..at];
        if !indent
            .trim_start_matches(' ')
            .trim_start_matches("- ")
            .trim()
            .is_empty()
        {
            return None;
        }
        let used = content[at + "uses:".len()..]
            .split(" #")
            .next()
            .unwrap_or_default()
            .trim();
        let (action, version) = used.split_once('@').unwrap_or((used, ""));
        Some(Pin {
            file: file.to_owned(),
            added,
            indent: indent.to_owned(),
            action: action.to_owned(),
            pinned: version.len() == 40 && version.bytes().all(|byte| byte.is_ascii_hexdigit()),
            line: format!("{}{content}", if added { '+' } else { '-' }),
        })
    }

    /// The pins without a twin, each pair taken once.
    fn unpaired(pins: Vec<Pin>) -> impl Iterator<Item = Pin> {
        let (mut added, mut removed): (Vec<Pin>, Vec<Pin>) = pins.into_iter().partition(|pin| pin.added);
        added.retain(|new| {
            let twin = removed.iter().position(|old| {
                new.pinned
                    && !new.action.is_empty()
                    && !new.action.contains(char::is_whitespace)
                    && (&old.file, &old.indent, &old.action) == (&new.file, &new.indent, &new.action)
            });
            twin.map(|twin| removed.remove(twin)).is_none()
        });
        added.into_iter().chain(removed)
    }
}
