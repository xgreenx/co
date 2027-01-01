//! What a reviewer is handed beside a change, so that a memory that knows nothing of it can judge it: what the change is
//! for, what the owner decided about that, and what others found. None of the request's own title, description or thread:
//! a reviewer judges the change and not its author's account of it. How to see it live is its builder's word too, and is
//! judged with the change.

use std::{
    collections::BTreeSet,
    fmt::{
        self,
        Write as _,
    },
    iter,
};

use co_core::{
    Decision,
    NamesChange,
    Repo,
    RoleKey,
    ShortSha as _,
    Verdict,
    company::OWNER,
};
use co_ledger::decisions::RowName;
use co_store::{
    Row,
    called::called,
    goal::Goal,
    store::ReadStore,
    task::{
        Of,
        Task,
        TaskFile,
        Tasks as _,
        Voice,
    },
    unmarked,
};

use crate::{
    back::Approver,
    company::{
        Company,
        CompanyError,
    },
    diff::{
        Change,
        DiffAsk,
    },
    split::Owned,
    verdict::Reviewer,
};

/// How much a change is.
struct Size {
    added: usize,
    removed: usize,
}

impl Size {
    /// The size of `diff`, a unified diff.
    fn of(diff: &[u8]) -> Size {
        let mut size = Size {
            added: 0,
            removed: 0,
        };
        // A file's header holds lines that start with `+++` and `---`; a hunk's lines come after its `@@`.
        let mut hunk = false;
        for line in diff.split(|byte| *byte == b'\n') {
            match line {
                line if line.starts_with(b"diff --git ") => hunk = false,
                line if line.starts_with(b"@@ ") => hunk = true,
                line if hunk && line.starts_with(b"+") => size.added += 1,
                line if hunk && line.starts_with(b"-") => size.removed += 1,
                _ => {}
            }
        }
        size
    }
}

impl fmt::Display for Size {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "lines added: {}, removed: {}", self.added, self.removed)
    }
}

/// What the other reviewers of a request ask to change, as whoever gave a verdict on it reads it: before that it would
/// lead their look. One who approved since asks nothing any more, nor does one whose place another of
/// the role took.
#[derive(Clone, Debug)]
pub struct Others<'t> {
    asking: Vec<(&'t str, &'t Verdict)>,
}

impl<'t> Others<'t> {
    /// Those of `pr` beside `voice`, who gave a verdict in `role`; none for its author's word on it, whose they are to mend.
    pub fn on(
        task: &'t Task,
        pr: &impl NamesChange,
        voice: Voice<'_>,
        role: &RoleKey,
    ) -> Others<'t> {
        let mut asking: Vec<(&str, &Verdict)> = Vec::new();
        if voice.is_authors(task.self_reviewer(pr)) {
            return Others { asking };
        }
        for entry in task.thread(&pr.subject()) {
            let by = task.member_id(&entry.event.session);
            let Some(verdict) = entry
                .verdict()
                .filter(|_| entry.successor().is_none())
                .filter(|given| by != voice.member || given.role != *role)
            else {
                continue;
            };
            asking.retain(|(who, last)| *who != by || last.role != verdict.role);
            if verdict.decision == Decision::Changes {
                asking.push((by, verdict));
            }
        }
        Others { asking }
    }

    /// Whether nobody asks for a change.
    pub fn is_empty(&self) -> bool {
        self.asking.is_empty()
    }
}

/// Empty where nobody asks for a change.
impl fmt::Display for Others<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.asking.is_empty() {
            return Ok(());
        }
        writeln!(
            f,
            "others ask to change this. Does your verdict stand? A changed mind is another verdict at the same commit."
        )?;
        for (_, verdict) in &self.asking {
            let sha = verdict
                .sha
                .as_ref()
                .map_or("no commit", |sha| sha.short_sha());
            writeln!(f, "{} at {sha}:", called(verdict.role.as_str()))?;
            for (place, finding) in (1..).zip(&verdict.findings) {
                writeln!(f, "{}", finding.listed(place))?;
            }
            if verdict.findings.is_empty() {
                writeln!(f, "{}", verdict.note.trim())?;
            }
        }
        Ok(())
    }
}

/// What a reader has of the owner's words, and how much more of them fits.
#[derive(Clone, Copy, Debug)]
pub struct HasWords<'a> {
    /// The marks of the messages that stand in its conversation.
    pub marks: &'a BTreeSet<String>,
    /// The most characters of them that are printed.
    pub room: usize,
}

impl HasWords<'static> {
    /// One who has none of them, and as much room as they take.
    pub const NOTHING: HasWords<'static> = HasWords {
        marks: &BTreeSet::new(),
        room: usize::MAX,
    };
}

/// What a reviewer reads before a change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Handed {
    /// The text.
    pub text: String,
    /// The marks of the owner's messages that stand in it.
    pub words: BTreeSet<String>,
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// What the reviewer that asks for a change reads before it; none for its author, and for who has no role in its task.
    pub fn handed(
        &self,
        asked: &DiffAsk<'_>,
        to: HasWords<'_>,
    ) -> Result<Option<Handed>, CompanyError> {
        let DiffAsk { change, whole, .. } = *asked;
        let name = &change.name;
        let reviewer = match self.reviewer(name, asked.on_behalf) {
            Ok(reviewer) => reviewer,
            Err(CompanyError::Refused(_)) => return Ok(None),
            Err(other) => return Err(other),
        };
        if reviewer.is_author(name) {
            return Ok(None);
        }
        let voice = reviewer.voice();
        let Reviewer {
            task, role, others, ..
        } = &reviewer;
        let files: Vec<&str> = whole.paths().collect();
        let size = Size::of(&whole.diff);
        let seat = self.seat(&change.repo, role, &files);
        let Handed {
            text: purpose,
            words,
        } = self.purpose((task, others), change, &files, to)?;
        let approver = Approver {
            config: self.config,
            task,
            pr: name,
            repo: &change.repo,
            voice,
            role,
            files: &whole.files,
            now: self.store.as_ref().now(),
        };
        let back = match approver.asked()
            && self.seated(self.store.as_ref(), task, name, role.as_str())?
        {
            true => format!("{}\n", approver.offer()),
            false => String::new(),
        };
        let word = match name.pull_request() {
            Some(pr) => self.word_asked(task, pr, role.as_str())?,
            None => None,
        };
        let word = word.map(|word| format!("{word}\n")).unwrap_or_default();
        let text = format!(
            "{seat}; files: {}, {size}\n{purpose}{word}{back}",
            files.len()
        );
        Ok(Some(Handed { text, words }))
    }

    /// As what a reader in `role` reads a change of `files`, and for which of them where not for each.
    fn seat(&self, repo: &Repo, role: &RoleKey, files: &[&str]) -> String {
        let holds = |files: &[String]| {
            let groups = self.config.routing.review_groups(repo.as_str(), files);
            groups
                .iter()
                .flatten()
                .any(|position| position == role.as_str())
        };
        let whom = called(role.as_str());
        if holds(&[]) {
            return format!("you read the whole of it as {whom}");
        }
        let own: Vec<&str> = files
            .iter()
            .copied()
            .filter(|file| holds(&[(*file).to_owned()]))
            .collect();
        match own.is_empty() {
            true => format!("you read it as {whom}"),
            false => format!("you read it as {whom}, for {}", own.join(", ")),
        }
    }

    /// The task and the rows of its plan that the request is for, which of its `files` none of them owns, and the owner's
    /// decisions that hold for them.
    fn purpose(
        &self,
        (task, others): (&Task, &[Task]),
        change: &Change,
        files: &[&str],
        to: HasWords<'_>,
    ) -> Result<Handed, CompanyError> {
        let store = self.store.as_ref();
        let goal = Goal::of(&store.text(&task.id, TaskFile::Intake)?);
        let aim = goal.map(|goal| format!(": {}", unmarked(goal.whole.trim())));
        let mut lines = format!(
            "it is for {} \"{}\"{}\n",
            task.id,
            task.title,
            aim.unwrap_or_default()
        );
        let named = task.rows_of(&change.name, Of::Any);
        let mut owned = Vec::new();
        for one in iter::once(task).chain(others) {
            let plan = store.plan(&one.id)?;
            let of = match one.id == task.id {
                true => String::new(),
                false => format!(" of {} \"{}\"", one.id, one.title),
            };
            for id in one.rows_of(&change.name, Of::Any) {
                let row = plan.one_row(id);
                owned.extend(row.iter().flat_map(|row| Owned::of(row, one)));
                let _ = match row {
                    Ok(Row { label, files, .. }) => {
                        let files = Some(files).filter(|files| !files.trim().is_empty());
                        let files =
                            files.map(|files| format!(" Files: {}.", files.trim()));
                        writeln!(
                            lines,
                            "row {}{of}{}",
                            unmarked(&label),
                            files.unwrap_or_default()
                        )
                    }
                    Err(why) => writeln!(lines, "row {id}{of}: {why}"),
                };
                if let Some(look) = one.look_of(id) {
                    let _ = writeln!(
                        lines,
                        "how to see {id} live, in its builder's words: `{}`, which has to show: {}",
                        look.how, look.shows
                    );
                }
            }
        }
        let beside: Vec<&str> = files
            .iter()
            .copied()
            .filter(|file| !owned.iter().any(|owned| owned.owns(&change.repo, file)))
            .collect();
        if !owned.is_empty() && !beside.is_empty() {
            let _ = writeln!(
                lines,
                "files outside those of the row:\n  {}",
                beside.join("\n  ")
            );
        }
        let rows: Vec<RowName> = named.iter().filter_map(|id| id.parse().ok()).collect();
        let mut words = BTreeSet::new();
        match self.decided_in((task, &rows), &change.repo, to)? {
            None => {
                lines += &format!(
                    "{OWNER}'s decisions do not read now: `co decision list {}`\n",
                    task.id
                )
            }
            Some(decided) => {
                lines += &decided.text;
                words = decided.words;
            }
        }
        Ok(Handed { text: lines, words })
    }
}
