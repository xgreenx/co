//! `co pr diff`: a change as a seat reviews it, from a clone: its base, head, merge base, files and tree
//! diff, and none of its title, description or thread.

use std::{
    collections::BTreeSet,
    fmt,
};

use co_core::{
    Beginning as _,
    ChangeName,
    ChangeOpened,
    Decision,
    MANAGER,
    NotASha,
    Refusal,
    Repo,
    SECURITY_AUDITOR,
    Severity,
    Sha,
};
use co_github::PullRequest;
use co_lints::LintRules;
use co_store::{
    called::called,
    store::ReadStore,
    task::{
        Earlier,
        Task,
    },
};

use crate::{
    answered::ToAnswer,
    change::{
        ChangeError,
        Checkout,
        Generated,
        Patch,
    },
    company::{
        Company,
        CompanyError,
    },
    lifts::Lifter,
    verdict::{
        Reviewer,
        Since,
    },
};

/// A change as its reader finds it: by its name, from the commit it goes from to its newest one.
#[derive(Clone, Debug)]
pub struct Change {
    /// Its name.
    pub name: ChangeName,
    /// Its repository.
    pub repo: Repo,
    /// The branch it goes to.
    onto: String,
    /// The commit of that branch that it is read from: the one GitHub names, else the one its author opened it from.
    pub base: Sha,
    /// Its newest commit.
    pub head: Sha,
}

impl TryFrom<&PullRequest> for Change {
    type Error = Refusal;

    fn try_from(pr: &PullRequest) -> Result<Change, Refusal> {
        let Some(base) = &pr.base_sha else {
            return Err(Refusal::new(format!(
                "GitHub named no base commit of {}: ask again",
                pr.reference
            )));
        };
        Ok(Change {
            name: pr.reference.clone().into(),
            repo: pr.reference.repo.clone(),
            onto: pr.base.clone(),
            base: base.clone(),
            head: pr.head_sha.clone(),
        })
    }
}

impl From<&ChangeOpened> for Change {
    fn from(opened: &ChangeOpened) -> Change {
        Change {
            name: opened.change.into(),
            repo: opened.repo.clone(),
            onto: "the main branch".to_owned(),
            base: opened.base.clone(),
            head: opened.head.clone(),
        }
    }
}

/// A change as a member asks `co pr diff` for it.
#[derive(Clone, Copy, Debug)]
pub struct DiffAsk<'a> {
    /// The change.
    pub change: &'a Change,
    /// A clone of its repository holding its head.
    pub clone: &'a Checkout,
    /// Its whole change, read from that clone.
    pub whole: &'a Whole,
    /// Only what changed since the head of the member's own last typed verdict on it.
    pub since: bool,
    /// The manager's subagent's position, whose verdicts `since` and the printed findings follow.
    pub on_behalf: Option<&'a str>,
}

/// The whole of a change, read once for all that is said of it.
#[derive(Clone, Debug)]
pub struct Whole {
    /// Its head, in full.
    pub(crate) head: String,
    /// Where the head left the base's branch.
    pub(crate) start: String,
    /// The paths it changes.
    pub(crate) files: Vec<String>,
    /// Those of them whose text the diff leaves out.
    pub(crate) generated: Vec<Generated>,
    /// Its tree diff.
    pub(crate) diff: Vec<u8>,
}

impl Whole {
    /// The paths it changes; a renamed file counts as a deletion and an addition.
    pub(crate) fn paths(&self) -> impl Iterator<Item = &str> {
        self.files.iter().map(String::as_str)
    }

    /// The last commits of the first files that it changes, from before it, as its reader is told them, and how many others
    /// stood there before it; empty where none did.
    pub fn history(&self, clone: &Checkout) -> String {
        /// The most files that are told of.
        const FILES: usize = 40;
        /// The most commits of a file.
        const COMMITS: usize = 2;
        /// The most characters of a commit.
        const LINE: usize = 100;
        let paths: Vec<&str> = self.paths().take(FILES).collect();
        if paths.is_empty() {
            return String::new();
        }
        let read = clone.changed_by(&self.start, &paths).and_then(|commits| {
            Ok((commits, clone.files_before(&self.start, &self.head)?))
        });
        let (commits, before) = match read {
            Ok(read) => read,
            Err(why) => {
                return format!("the last commits of its files did not read: {why}\n");
            }
        };
        let of = |path: &str| {
            let its = commits
                .iter()
                .filter(|(_, changed)| changed.iter().any(|one| one == path));
            let its = its
                .take(COMMITS)
                .map(|(commit, _)| commit.first_words(LINE));
            let its: Vec<String> = its.collect();
            (!its.is_empty()).then(|| format!("- {path}: {}\n", its.join("; ")))
        };
        let told = paths.into_iter().filter_map(|path| Some((path, of(path)?)));
        let (told, lines): (BTreeSet<&str>, String) = told.unzip();
        let untold = before.iter().filter(|path| !told.contains(path.as_str()));
        let untold = match untold.count() {
            0 => String::new(),
            count => format!(
                "files that stood there before it and are not told of here: {count}\n"
            ),
        };
        if lines.is_empty() && untold.is_empty() {
            return String::new();
        }
        format!("the last commits of its files before it:\n{lines}{untold}")
    }

    /// The commit where it begins, on the branch that it is to go into.
    pub fn start(&self) -> Result<Sha, NotASha> {
        self.start.parse()
    }

    /// That of `change`, from `clone`; refused where the clone lacks a commit, with the fetch that brings it.
    pub fn of(change: &Change, clone: &Checkout) -> Result<Whole, Refusal> {
        let unfetched = |why: ChangeError| match why {
            ChangeError::Missing { .. } | ChangeError::NoMergeBase { .. } => {
                Refusal::new(format!(
                    "{why}: {}",
                    clone.fetch(
                        &change.repo,
                        [change.base.as_str(), change.head.as_str()]
                    )
                ))
            }
            other => Refusal::of(other),
        };
        let head = clone.resolve(change.head.as_str()).map_err(unfetched)?;
        let tip = clone.resolve(change.base.as_str()).map_err(unfetched)?;
        let start = clone.merge_base(&tip, &head).map_err(unfetched)?;
        let Patch { generated, diff } =
            clone.patch(&[start.clone(), head.clone()]).map_err(|why| {
                Refusal::new(format!(
                    "{} cannot give the change {start}..{head}: {why}",
                    clone.path().display()
                ))
            })?;
        let files = clone.files(&start, &head).map_err(Refusal::from)?;
        Ok(Whole {
            head,
            start,
            files,
            generated,
            diff,
        })
    }
}

/// A change as its reader has it.
#[derive(Clone, Debug)]
pub struct Shown {
    /// Its commits, its files and the findings that the reader judges.
    pub about: String,
    /// Its tree diff.
    pub diff: String,
    /// The commit of the reader's last verdict, where it shows only what came since.
    pub since: Option<Sha>,
}

impl fmt::Display for Shown {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}\n{}", self.about, self.diff)
    }
}

impl<S: AsRef<ReadStore>> Company<'_, S> {
    /// A change from a clone, as `co pr diff` prints it: its base, head, merge base, files and the tree diff,
    /// or with `since` only what changed since the head of this member's own last typed verdict in its position there
    /// (with `on_behalf`, the manager's subagent's), or the whole change under a line that says why where
    /// [`Since::measure`] gives none; then the findings of
    /// that position's last verdict that are still open, which `prior` judges.
    pub fn diff(&self, asked: &DiffAsk<'_>) -> Result<Shown, CompanyError> {
        let DiffAsk {
            change,
            clone,
            whole:
                Whole {
                    head,
                    start,
                    files,
                    generated,
                    diff,
                },
            since,
            on_behalf,
        } = *asked;
        let mut lines = vec![
            format!("base: {} {}", change.onto, change.base),
            format!("head: {head}"),
            format!("merge base: {start}"),
        ];
        let reviewer = match self.reviewer(&change.name, on_behalf) {
            Ok(reviewer) => Some(reviewer),
            Err(CompanyError::Refused(_)) if !since && on_behalf.is_none() => None,
            Err(other) => return Err(other),
        };
        let (mut step, mut since_head) = (None, None);
        if since && let Some(reviewer) = &reviewer {
            let Reviewer { task, role, .. } = reviewer;
            let read = Since {
                pr: &change.name,
                voice: reviewer.voice(),
                role,
                head: &change.head,
                base_sha: &change.base,
            };
            match read.measure(task, clone) {
                Ok(base) => {
                    lines.push(format!(
                        "since: {}, the head of your last {} verdict",
                        base.sha,
                        called(role.as_str())
                    ));
                    lines.extend(base.step.left_out(&change.onto));
                    step = Some(base.step);
                    since_head = Some(base.sha);
                }
                Err(why) if why.leaves_the_whole() => {
                    lines.insert(
                        0,
                        format!(
                            "the whole change, not the one since your last verdict: {why}"
                        ),
                    );
                }
                Err(failed) => return Err(Refusal::from(failed).into()),
            }
        }
        let whole = step.is_none();
        let (files, generated, diff) = match &step {
            Some(step) => (&step.files, &step.generated, &step.diff),
            None => (files, generated, diff),
        };
        lines.extend([
            "files:".to_owned(),
            Checkout::listed(files).trim_end_matches('\n').to_owned(),
        ]);
        lines.extend(Generated::told(generated));
        // Settings that don't read keep nobody from the change.
        if let Ok(rules) = LintRules::of(self.build) {
            lines.extend(rules.unread_code(files.iter().map(String::as_str)));
        }
        if let Some(reviewer) = &reviewer {
            lines.extend(Self::own(reviewer, change));
            lines.extend(Self::to_answer(reviewer, change)?);
        }
        if let Some(reviewer) = reviewer.as_ref().filter(|_| whole) {
            lines.extend(Self::others(reviewer, change));
        }
        lines.push(String::new());
        Ok(Shown {
            about: lines.join("\n"),
            diff: String::from_utf8_lossy(diff).into_owned(),
            since: since_head,
        })
    }

    /// The findings of the reviewer's own verdicts that are open, which it judges; nothing where none is.
    fn own(reviewer: &Reviewer, change: &Change) -> Vec<String> {
        let Reviewer {
            task, member, role, ..
        } = reviewer;
        let prior = task.prior(&change.name, reviewer.voice(), role);
        let Some(last) = prior.last() else {
            return Vec::new();
        };
        let mut lines = vec![
            String::new(),
            format!(
                "these findings of your {} verdicts are open; `prior` judges each:",
                called(role.as_str())
            ),
        ];
        for one in &prior {
            if one.at != last.at {
                lines.push(format!("with \"given\": \"{}\":", one.at));
            }
            lines.extend(Self::held(task, &change.name, (member, one)));
        }
        lines
    }

    /// The findings of other members of the reviewer's role that are open, which it may judge in their place: those of
    /// a commit before its head, which a read of the whole change ends. None for the author, and for the manager, whose `changes` its giver alone ends.
    fn others(reviewer: &Reviewer, change: &Change) -> Vec<String> {
        let Reviewer {
            task, member, role, ..
        } = reviewer;
        let mut lines = Vec::new();
        if reviewer.is_author(&change.name) || *role == *MANAGER {
            return lines;
        }
        for one in Lifter::judged(task, &change.name, member, role) {
            if one.verdict.findings.is_empty() || !Lifter::before(&one, &change.head) {
                continue;
            }
            let (by, whom) = (
                task.reviewer(one.member, one.verdict),
                called(role.as_str()),
            );
            lines.push(String::new());
            let says = match one.verdict.decision {
                Decision::Changes => "asks for changes",
                Decision::Approve => "left small findings open",
            };
            lines.push(format!(
                "{by} {says} as {whom}; a review that judges each of these ends that: \
                 \"lifts\": [{{\"by\": \"{by}\", \"given\": \"{}\", \"prior\": […]}}]",
                one.at
            ));
            if *role == *SECURITY_AUDITOR {
                lines.push(format!(
                    "a detail may stand in a message alone: ask {by} or the author for it before you judge"
                ));
            }
            let left = task.left_by(&change.name, &one);
            lines.extend(Self::held(task, &change.name, (one.member, &left)));
        }
        lines
    }

    /// The findings that the author of the change has to answer, where that is who reads it, each as `answered` takes it;
    /// nothing for a reviewer.
    fn to_answer(reviewer: &Reviewer, change: &Change) -> Result<Vec<String>, Refusal> {
        let task = &reviewer.task;
        let open = task.faults_to_answer(&change.name);
        if open.is_empty() || !reviewer.is_author(&change.name) {
            return Ok(Vec::new());
        }
        let mut lines = vec![
            String::new(),
            "your own review answers each of these under `answered`, with the `commit` that mends it, and a `test` where \
             one shows it, or `stays`, why it is left as it is:"
                .to_owned(),
        ];
        for one in &open {
            lines.push(ToAnswer::of(task, &change.name, one).line()?);
            lines.push(one.tags.listed(one.raised.finding));
        }
        Ok(lines)
    }

    /// Each open finding of the verdict `earlier` of `member` as `co pr diff` lists it, with what the author of `change`
    /// says of it.
    fn held(
        task: &Task,
        change: &ChangeName,
        (member, earlier): (&str, &Earlier<'_>),
    ) -> Vec<String> {
        let known = task.open_findings(change);
        let numbered = (1..).zip(&earlier.verdict.findings);
        let open = numbered.filter(|(number, _)| earlier.open.contains(number));
        open.map(|(number, found)| {
            let mut line = found.listed(number);
            let one = known.iter().find(|one| {
                one.raised.by == member
                    && one.raised.at == earlier.at
                    && one.raised.finding == number
            });
            let Some(one) = one else {
                return line;
            };
            match task.answer_to(change, one) {
                Some(answer) => line += &format!("\n   its author says: {answer}"),
                None if one.severity == Severity::Low => {
                    line += "\n   its author says nothing: open at the merge, it becomes a row of the task";
                }
                None => {}
            }
            line
        })
        .collect()
    }
}
