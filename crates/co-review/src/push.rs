//! A reviewed push: a commit that its author cannot push, such as one that changes a workflow, which a manager pushes
//! from an account that may.

use std::collections::BTreeMap;

use co_core::{Decision, DecisionId, GateName, PushRef, Refusal, RoleKey, SECURITY_AUDITOR, Sha, Subject, Verdict};
use co_store::called::called;
use co_store::store::ReadStore;
use co_store::task::Tasks as _;
use sha2::{Digest as _, Sha256};

use crate::company::{Company, CompanyError};

/// What lets a push go: who asked for it, and what the owner's decision for it settles, where one is named.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pushable {
    /// The member who asked for the push.
    pub author: String,
    /// What the named decision settles.
    pub settles: Option<String>,
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// What lets the push of `sha`, which changes `files`, go onto `push`: while no stop of all work stands, this
    /// session holds a position `[gate.push]` names as an owner in the task that holds its verdicts, and is not its
    /// author; the author approves `sha`, nobody asks for changes there, and the approves of others meet each group the
    /// gate and the paths ask for, a security auditor's among them where a file lies below `.github/`. `decision`, where
    /// named, is the owner's and names the push. Refused with what is missing.
    pub fn pushable(
        &self,
        push: &PushRef,
        sha: &Sha,
        files: &[String],
        decision: Option<DecisionId>,
    ) -> Result<Pushable, CompanyError> {
        let subject = Subject::Push(push.clone());
        let staff = self.staff()?;
        if let Some(hold) = staff.full_hold() {
            return Err(Refusal::new(format!("{subject} is not pushed, all work is {hold}.")).into());
        }
        let listing = self.store.as_ref().tasks()?;
        let Some(task) = listing.task_of(&subject) else {
            return Err(Refusal::new(format!(
                "no task holds a verdict on {subject}: its author approves the commit first, co verdict <task> \
                 {subject} approve --sha <commit>."
            ))
            .into());
        };
        let gate = self.config.approvals.gate(GateName::Push);
        let owners: Vec<&str> = gate
            .map(|gate| gate.owners.iter().map(String::as_str).collect())
            .unwrap_or_default();
        self.member_in(task, &staff, &owners)?;
        let author = task
            .requester(&subject)
            .ok_or_else(|| Refusal::new(format!("{subject} has no author's approve in {}.", task.id)))?;
        if task.member_id(&self.session.id) == author {
            return Err(Refusal::new(format!("{author} asked for {subject}: another member pushes it.")).into());
        }
        let mut last: BTreeMap<(&str, &RoleKey), &Verdict> = BTreeMap::new();
        for entry in task.thread(&subject) {
            if let Some(verdict) = entry.verdict() {
                last.insert((task.member_id(&entry.event.session), &verdict.role), verdict);
            }
        }
        let at: Vec<(&str, &RoleKey, Decision)> = last
            .iter()
            .filter(|(_, verdict)| verdict.sha.as_ref() == Some(sha))
            .map(|((member, role), verdict)| (*member, *role, verdict.decision))
            .collect();
        let changes: Vec<String> = at
            .iter()
            .filter(|(_, _, decision)| *decision == Decision::Changes)
            .map(|(member, role, _)| format!("{member} as {}", called(role.as_str())))
            .collect();
        if !changes.is_empty() {
            return Err(Refusal::new(format!("{subject} asks for changes at {sha}: {}.", changes.join(", "))).into());
        }
        let by_author = |member: &str| *member == *author;
        if !at
            .iter()
            .any(|(member, _, decision)| by_author(member) && *decision == Decision::Approve)
        {
            return Err(Refusal::new(format!("{author} approves {sha} of {subject} first.")).into());
        }
        let roles: Vec<&str> = at
            .iter()
            .filter(|(member, _, decision)| !by_author(member) && *decision == Decision::Approve)
            .map(|(_, role, _)| role.as_str())
            .collect();
        let mut groups = self.config.required(&push.repo, files, GateName::Push, &[]);
        if files.iter().any(|file| file.starts_with(GUARDED)) {
            groups.push(vec![SECURITY_AUDITOR.to_owned()]);
        }
        let lacking: Vec<String> = groups
            .iter()
            .filter(|group| !group.iter().any(|role| roles.contains(&role.as_str())))
            .map(|group| {
                group
                    .iter()
                    .map(|role| called(role).to_string())
                    .collect::<Vec<_>>()
                    .join(" or ")
            })
            .collect();
        if !lacking.is_empty() {
            return Err(Refusal::new(format!(
                "{subject} at {sha} lacks the approve of another member: {}.",
                lacking.join("; ")
            ))
            .into());
        }
        let settles = decision
            .map(|id| self.yes_to_push(id, &task.id, push, sha))
            .transpose()?;
        Ok(Pushable {
            author: author.to_owned(),
            settles,
        })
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
    /// The files that each commit between `base` and `head` touches, by the names git keeps, unquoted.
    pub names: Vec<String>,
    /// Each commit between `base` and `head`, its short name and subject.
    pub commits: Vec<String>,
}

/// What a call to push a shown change does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// Prints the change and its digest, and pushes nothing: no `--seen` was given.
    Show,
    /// Prints the change and refuses: `--seen` names another change.
    Changed,
    /// Refuses: lines of the change need the owner's decision, and none is named.
    Undecided(Vec<String>),
    /// Pushes.
    Push,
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

    /// What a call with `seen`, the digest it names, does; `decided` where it names the owner's decision.
    pub fn next(&self, seen: Option<&str>, decided: bool) -> Next {
        let unsure = self.unsure();
        match seen {
            None => Next::Show,
            Some(seen) if seen != self.digest() => Next::Changed,
            Some(_) if !unsure.is_empty() && !decided => Next::Undecided(unsure),
            Some(_) => Next::Push,
        }
    }

    /// What the first call prints: the commits, the change, the pins, the lines that need the owner's decision where
    /// none is `decided`, and the digest to name.
    pub fn told(&self, author: &str, settles: Option<&str>, decided: bool) -> String {
        let mut told = format!(
            "Commits:\n{}\n{}\nThe change of {author} from {} to {}.\n",
            Shown::plainly(&self.commits.join("\n")),
            Shown::plainly(&self.diff),
            self.base,
            self.head
        );
        let pins = self.pins();
        if !pins.is_empty() {
            told += &format!(
                "Pins to a full commit, which may stand in a fork alone: see that each is on the action's own \
                 repository:\n{}\n",
                pins.join("\n")
            );
        }
        if let Some(settles) = settles {
            told += &format!("The owner's decision settles: {settles}\n");
        }
        let unsure = self.unsure();
        if !unsure.is_empty() && !decided {
            told += &format!(
                "These lines also need --decision, the owner's decision that names the push:\n{}\n",
                unsure.join("\n")
            );
        }
        told + &format!("Read it, then push it with --seen {}.\n", self.digest())
    }

    /// The files the change touches, each by the names of both its sides.
    pub fn files(&self) -> Vec<String> {
        let mut files = self.names.clone();
        files.sort();
        files.dedup();
        files
    }

    /// `text` as a terminal shows it to whoever reads it: a sign that ends or hides a line within it, a carriage return
    /// or a line separator, written out.
    fn plainly(text: &str) -> String {
        text.chars()
            .map(|sign| match sign {
                '\n' | '\t' => sign.to_string(),
                sign if Shown::breaks(sign) => sign.escape_unicode().to_string(),
                sign => sign.to_string(),
            })
            .collect()
    }

    /// The pins to a full commit that the change adds under [`GUARDED`]: such a commit may stand in a fork alone.
    pub fn pins(&self) -> Vec<String> {
        self.judged().1
    }

    /// Whether `sign` ends a line for YAML or a terminal, or is another control sign, a tab aside.
    fn breaks(sign: char) -> bool {
        (sign.is_control() && sign != '\t') || matches!(sign, '\u{2028}' | '\u{2029}')
    }

    /// Each line the change adds or takes away under [`GUARDED`] that is not of a kind known to be harmless, with its
    /// file and written as [`Shown::told`] shows it; a changed mode, a link, a binary file, or a file that a commit in
    /// between touches there counts as one. A change is judged by all its lines and commits.
    pub fn unsure(&self) -> Vec<String> {
        self.judged().0
    }

    /// The lines that are not harmless, and the pins that are.
    fn judged(&self) -> (Vec<String>, Vec<String>) {
        let headed: Vec<&str> = self
            .diff
            .lines()
            .filter_map(|line| line.strip_prefix("diff --git "))
            .flat_map(|names| names.split(' '))
            .filter_map(|name| name.strip_prefix("a/").or_else(|| name.strip_prefix("b/")))
            .collect();
        // A name that git quotes or no header names alone hides its lines from the reading below, and a file that only a
        // commit in between touches is in no line of the diff.
        let mut unsure: Vec<String> = self
            .names
            .iter()
            .filter(|name| name.starts_with(GUARDED) && !headed.contains(&name.as_str()))
            .map(|name| {
                format!(
                    "{}: touched by a commit in between, or named so the diff does not show it",
                    name.escape_default()
                )
            })
            .collect();
        let mut file = String::new();
        let mut header = true;
        let mut pins: Vec<Pin> = Vec::new();
        // The line before, of either side; none at a hunk's start, where it is unknown.
        let mut before: Option<&str> = None;
        for line in self.diff.lines() {
            let continued = before.is_none_or(|before| before.ends_with('\\'));
            before = line.get(1..);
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
            if line.starts_with("@@") {
                before = None;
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
                // In a script a comment may be its `#!` line: only YAML's blank and comment lines pass.
                // A shell line ended by `\\` goes on in the next, which a comment or a blank line would cut.
                None if !continued
                    && [".yml", ".yaml"].iter().any(|end| file.ends_with(end))
                    && Shown::harmless(content) => {}
                None => unsure.push(format!("{file}: {line}")),
            }
        }
        let pinned: Vec<String> = pins
            .iter()
            .filter(|pin| pin.added && pin.pinned)
            .map(|pin| format!("{}: {}", pin.file, pin.line))
            .collect();
        unsure.extend(Pin::unpaired(pins).map(|pin| format!("{}: {}", pin.file, pin.line)));
        let plainly = |lines: Vec<String>| lines.iter().map(|line| Shown::plainly(line)).collect();
        (plainly(unsure), plainly(pinned))
    }

    /// Whether a workflow's line is blank or a comment, with no sign that would end it within.
    fn harmless(line: &str) -> bool {
        let line = line.trim();
        !line.chars().any(Shown::breaks) && (line.is_empty() || line.starts_with('#'))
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
        if content.chars().any(Shown::breaks) {
            return None;
        }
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
