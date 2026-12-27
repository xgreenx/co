//! A reviewed push: a commit that its author cannot push, such as one that changes a workflow, which a manager pushes
//! from an account that may.

use std::collections::BTreeMap;

use co_core::{
    ARCHITECT,
    Body,
    Decision,
    DecisionId,
    GateName,
    PushAsked,
    PushCounts,
    PushLetGo,
    PushRef,
    Refusal,
    RoleKey,
    SECURITY_AUDITOR,
    Sha,
    Subject,
    Verdict,
};
use co_github::{
    GitHub,
    GitHubError,
    PullRequest,
};
use co_store::{
    called::called,
    store::ReadStore,
    task::Tasks as _,
};
use sha2::{
    Digest as _,
    Sha256,
};

use crate::{
    company::{
        Company,
        CompanyError,
    },
    state::LastVerdict,
};

/// Where a push stands: who asked for it, what the owner's decision for it settles where one is named, and what it
/// still lacks before it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushStanding {
    /// The member who asked for the push.
    pub author: String,
    /// What the named decision settles.
    pub settles: Option<String>,
    /// What the push still lacks, each in a line; none where it goes.
    pub missing: Vec<String>,
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// Where the push of `sha`, which changes `files`, onto `push` stands, for any member of the task that holds its
    /// verdicts while no stop of all work stands. It goes once this session holds a position `[gate.push]` names as an
    /// owner and is not its author; the author approves `sha`, nobody asks for changes there, and the approves of others
    /// meet each group the gate and the paths ask for. Each file below `.github/` needs the approve that its row of
    /// `[[gate.push.asked]]` asks for, at `sha` and from a member who neither pushes it nor wrote it: who asked for it or
    /// owns a row its branch is for. Else it needs `decision`, the owner's. One that does not name the push counts once an
    /// architect and a security auditor, such members too, each approve `sha` and name it there; none does in a company
    /// without one of the two.
    pub fn push_standing(
        &self,
        push: &PushRef,
        sha: &Sha,
        files: &[String],
        decision: Option<DecisionId>,
    ) -> Result<PushStanding, CompanyError> {
        let subject = Subject::Push(push.clone());
        let staff = self.staff()?;
        if let Some(hold) = staff.full_hold() {
            return Err(Refusal::new(format!(
                "{subject} is not pushed, all work is {hold}."
            ))
            .into());
        }
        let listing = self.store.as_ref().tasks()?;
        let Some(task) = listing.task_of(&subject) else {
            return Err(Refusal::new(format!(
                "no task holds a verdict on {subject}: its author approves the commit first, co verdict <task> \
                 {subject} approve --sha <commit>."
            ))
            .into());
        };
        let role = self.member_in(task, &staff, &[])?;
        let author = task.requester(&subject).ok_or_else(|| {
            Refusal::new(format!("{subject} has no author's approve in {}.", task.id))
        })?;
        let pusher = task.member_id(&self.session.id);
        let mut missing = Vec::new();
        let owners: Vec<&str> = self
            .config
            .approvals
            .gate(GateName::Push)
            .map(|gate| gate.owners.iter().map(String::as_str).collect())
            .unwrap_or_default();
        if !owners.contains(&role) {
            let called_owners: Vec<String> = owners
                .iter()
                .map(|owner| called(owner).to_string())
                .collect();
            missing.push(format!(
                "an owner of [gate.push] pushes it, {}; this session is {}",
                called_owners.join(" or "),
                called(role)
            ));
        }
        if pusher == author {
            missing.push(format!(
                "another member than {author}, who asked for it, pushes it"
            ));
        }
        let mut last: BTreeMap<(&str, &RoleKey), &Verdict> = BTreeMap::new();
        for entry in task.thread(&subject) {
            if let Some(verdict) = entry.verdict() {
                last.insert(
                    (task.member_id(&entry.event.session), &verdict.role),
                    verdict,
                );
            }
        }
        let at: Vec<(&str, &RoleKey, &Verdict)> = last
            .iter()
            .filter(|(_, verdict)| verdict.sha.as_ref() == Some(sha))
            .map(|((member, role), verdict)| (*member, *role, *verdict))
            .collect();
        let changes: Vec<String> = at
            .iter()
            .filter(|(_, _, verdict)| verdict.decision == Decision::Changes)
            .map(|(member, role, _)| format!("{member} as {}", called(role.as_str())))
            .collect();
        if !changes.is_empty() {
            missing.push(format!(
                "the changes asked at {sha} are mended: {}",
                changes.join(", ")
            ));
        }
        let approves: Vec<(&str, &RoleKey, &Verdict)> = at
            .iter()
            .filter(|(_, _, verdict)| verdict.decision == Decision::Approve)
            .copied()
            .collect();
        if !approves.iter().any(|(member, _, _)| *member == author) {
            missing.push(format!("{author} approves {sha} first"));
        }
        let roles: Vec<&str> = approves
            .iter()
            .filter(|(member, _, _)| *member != author)
            .map(|(_, role, _)| role.as_str())
            .collect();
        let groups = self.config.required(&push.repo, files, GateName::Push, &[]);
        for group in groups
            .iter()
            .filter(|group| !group.iter().any(|role| roles.contains(&role.as_str())))
        {
            let named: Vec<String> =
                group.iter().map(|role| called(role).to_string()).collect();
            missing.push(format!(
                "the approve of another member at {sha}: {}",
                named.join(" or ")
            ));
        }
        // Nobody who wrote it or pushes it vouches for a workflow that runs with the repository's secrets: neither who
        // asked for it, nor a present or past owner of a row its branch is for, nor the pusher.
        let rows = self.store.as_ref().plan(&task.id)?.open_rows();
        let (rows, _) = task.author_rows(&rows, push.repo.as_str(), &push.branch);
        let wrote = |member: &str| {
            member == author || rows.iter().any(|row| task.has_held(row, member))
        };
        let marked = |row: &PushAsked| {
            approves.iter().any(|(member, role, verdict)| {
                role.as_str() == row.role
                    && !wrote(member)
                    && *member != pusher
                    && verdict.checks.contains(&row.check)
            })
        };
        let undecided: Vec<String> = files
            .iter()
            .filter(|file| file.starts_with(GUARDED))
            .filter_map(|file| match self.config.approvals.push_asked(&push.repo, file) {
                Some(row) if marked(row) => None,
                Some(row) => Some(format!(
                    "{}: an approve of {} at {sha} that carries `{}`, from a member who neither wrote nor pushes it, \
                     or --decision",
                    file.escape_default(),
                    called(&row.role),
                    row.check
                )),
                None => Some(format!(
                    "{}: --decision, the owner's decision that names the push or covers it",
                    file.escape_default()
                )),
            })
            .collect();
        let settles = match decision {
            None => {
                missing.extend(undecided);
                None
            }
            Some(id) => {
                let yes = self.yes_to_push(id, &task.id, push, sha)?;
                // A company without one of the two has nobody to say so.
                let both = [ARCHITECT, SECURITY_AUDITOR]
                    .iter()
                    .all(|role| self.config.roles.has(role));
                if !yes.names && both {
                    // Whoever pushes it vouches for it no more than whoever wrote it.
                    let own = |member: &str| wrote(member) || member == pusher;
                    let reviews = LastVerdict::all(task, &subject, own);
                    let lacks = self.uncovered(&reviews, sha, id);
                    missing.extend(
                        lacks.map(|lacks| {
                            format!("{id} does not name the push, so {lacks}")
                        }),
                    );
                } else if !yes.names {
                    missing.push(format!(
                        "{id} does not name the push, and no {} and {} are here to say that it covers it: a decision \
                         that names it",
                        called(ARCHITECT),
                        called(SECURITY_AUDITOR)
                    ));
                }
                Some(yes.settles)
            }
        };
        Ok(PushStanding {
            author: author.to_owned(),
            settles,
            missing,
        })
    }
}

impl Company<'_> {
    /// Writes that `push` of `sha`, whose change was shown from `base`, may go: a request opened from its branch at that
    /// commit counts its verdicts.
    pub fn push_let_go(
        &mut self,
        push: &PushRef,
        sha: &Sha,
        base: &Sha,
    ) -> Result<(), CompanyError> {
        let store = self.store;
        store.write(|write| {
            let subject = Subject::Push(push.clone());
            let listing = write.tasks()?;
            let Some(task) = listing.task_of(&subject).map(|task| task.id.clone()) else {
                return Err(Refusal::new(format!(
                    "no task holds a verdict on {subject}."
                ))
                .into());
            };
            let gone = PushLetGo {
                push: push.clone(),
                sha: sha.clone(),
                base: base.clone(),
            };
            self.append(write, &task, gone.into(), None)?;
            Ok(())
        })
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// The push that brought the head of `pr`, which changes `files`, where the verdicts on it in `task_id` count on
    /// `pr`: its reviewers read the same change, none asks for changes at an earlier commit still, and the base branch
    /// changed none of `files` since.
    pub fn read_on_push(
        &self,
        github: &impl GitHub,
        task_id: &str,
        pr: &PullRequest,
        files: &[String],
    ) -> Result<Option<PushCounts>, CompanyError> {
        if pr.outside() {
            return Ok(None);
        }
        let repo = &pr.reference.repo;
        let sha = &pr.head_sha;
        let task = self.store.as_ref().load(task_id)?;
        let gone = task
            .events
            .iter()
            .rev()
            .find_map(|event| match &event.body {
                Body::PushLetGo(gone)
                    if gone.push.repo == *repo
                        && gone.push.branch == pr.head_branch
                        && gone.sha == *sha =>
                {
                    Some(gone)
                }
                _ => None,
            });
        let Some(gone) = gone else {
            return Ok(None);
        };
        // Its verdicts at this commit alone come along, so a `changes` that still stands at an earlier one would be lost.
        let mut last = BTreeMap::new();
        for entry in task.thread(&Subject::Push(gone.push.clone())) {
            if let Some(verdict) = entry.verdict() {
                let by = task.member_id(&entry.event.session);
                last.insert((by, &verdict.role), (&verdict.decision, &verdict.sha));
            }
        }
        if last.values().any(|(decision, at)| {
            **decision == Decision::Changes && at.as_ref() != Some(sha)
        }) {
            return Ok(None);
        }
        let base = gone.base.to_string();
        if github.merge_base(repo, &pr.base, &sha.to_string())? != gone.base {
            return Ok(None);
        }
        let since = match github.compare(repo, &base, &pr.base) {
            Ok(since) => since,
            // What a list cut short leaves out may be one of them.
            Err(GitHubError::Capped { .. }) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let changed = since.paths();
        if files.iter().any(|file| changed.contains(file.as_str())) {
            return Ok(None);
        }
        Ok(Some(PushCounts {
            url: pr.reference.clone(),
            push: gone.push.clone(),
            sha: sha.clone(),
            base: gone.base.clone(),
        }))
    }
}

/// The folder whose files a push changes only with the approve its row of `[[gate.push.asked]]` asks for, or the
/// owner's decision.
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
    /// The files that a commit between `base` and `head` touches or the whole diff changes, by the names git keeps,
    /// unquoted.
    pub names: Vec<String>,
    /// Each commit between `base` and `head`, its short name and subject.
    pub commits: Vec<String>,
    /// Each commit's own change of each file below `.github/` that more than one commit between touches: the diff
    /// shows its last version alone.
    pub between: String,
}

/// What a call to push a shown change does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Next {
    /// Prints the change, what it lacks and its digest, and pushes nothing: no `--seen` was given.
    Show,
    /// Prints the change and refuses: `--seen` names another change.
    Changed,
    /// Pushes, once nothing is missing.
    Push,
}

impl Shown {
    /// The first 16 hex digits of the SHA-256 of the two commits and the diff, which the call that pushes names.
    pub fn digest(&self) -> String {
        let mut hash = Sha256::new();
        for part in [
            self.base.to_string(),
            self.head.to_string(),
            self.diff.clone(),
        ] {
            hash.update(part.as_bytes());
            hash.update([0]);
        }
        hash.finalize()
            .iter()
            .take(8)
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }

    /// What a call with `seen`, the digest it names, does.
    pub fn next(&self, seen: Option<&str>) -> Next {
        match seen {
            None => Next::Show,
            Some(seen) if seen != self.digest() => Next::Changed,
            Some(_) => Next::Push,
        }
    }

    /// What a call without `--seen` prints: the commits, the change, each commit's own change of a file below
    /// `.github/` that several touch, the pins, what the owner's decision settles, what is still missing, and the digest
    /// to name. Every sign that ends or hides a line within it is written out.
    pub fn told(&self, standing: &PushStanding) -> String {
        let mut told = format!(
            "Commits:\n{}\n{}\nThe change of {} from {} to {}.\n",
            Shown::plainly(&self.commits.join("\n")),
            Shown::plainly(&self.diff),
            standing.author,
            self.base,
            self.head
        );
        if !self.between.is_empty() {
            told += &format!(
                "More than one commit touches these files below .github/, each commit's own change of them:\n{}\n",
                Shown::plainly(&self.between)
            );
        }
        let pins = self.pins();
        if !pins.is_empty() {
            told += &format!(
                "Actions the change uses: see that each names a full commit, and that the commit is on the \
                 action's own repository, since one may stand in a fork alone:\n{}\n",
                pins.join("\n")
            );
        }
        if let Some(settles) = &standing.settles {
            told += &format!("The owner's decision settles: {settles}\n");
        }
        if !standing.missing.is_empty() {
            told += &format!(
                "Missing before it is pushed:\n- {}\n",
                standing.missing.join("\n- ")
            );
        }
        told + &format!("Read it; it is pushed with --seen {}.\n", self.digest())
    }

    /// The files the change touches, each by the names of both its sides.
    pub fn files(&self) -> Vec<String> {
        let mut files = self.names.clone();
        files.sort();
        files.dedup();
        files
    }

    /// `text` with each sign but a printable ASCII one, a line's end and a tab written out: a sign that hides text,
    /// ends a line within a line or turns its order around shows on the screen as what it is.
    fn plainly(text: &str) -> String {
        text.chars()
            .map(|sign| match sign {
                '\n' | '\t' => sign.to_string(),
                sign if sign.is_ascii() && !sign.is_ascii_control() => sign.to_string(),
                sign => sign.escape_unicode().to_string(),
            })
            .collect()
    }

    /// Each `uses:` line that the change adds below `.github/`, written out: the reader sees which names a full commit,
    /// and looks that commit up on the action's own repository, since one may stand in a fork alone.
    pub fn pins(&self) -> Vec<String> {
        let mut guarded = false;
        let mut pins = Vec::new();
        for line in self.diff.lines() {
            if let Some(names) = line.strip_prefix("diff --git ") {
                guarded = names.split(' ').any(|name| {
                    let path =
                        name.strip_prefix("a/").or_else(|| name.strip_prefix("b/"));
                    path.is_some_and(|path| path.starts_with(GUARDED))
                });
                continue;
            }
            if guarded
                && line.starts_with('+')
                && !line.starts_with("+++")
                && line.contains("uses:")
            {
                pins.push(Shown::plainly(line));
            }
        }
        pins
    }
}
